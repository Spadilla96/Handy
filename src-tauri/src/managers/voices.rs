//! Recognising who is speaking in a meeting.
//!
//! A pretrained speaker model (WeSpeaker ResNet34-LM, CC-BY-4.0) turns a
//! stretch of speech into a vector; the vectors of one person lie close
//! together across meetings. Every speaker the user names becomes a sample,
//! and later meetings are compared against those samples. Names Handy filled
//! in by itself never become samples, so a mistake cannot reinforce itself.
//!
//! The thresholds were set on real meetings of the user's (24 speakers with
//! samples in another meeting): the lowest score between recordings of one
//! person was 0.64, the highest between two people 0.65, reached only by a
//! speaker the diarizer had mixed from two people (see `MIN_COHESION`).
//!
//! Voice vectors are biometric data: they stay in `meetings.db`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;
use rustfft::{num_complex::Complex, Fft, FftPlanner};

/// Stored with every vector: vectors of different models don't compare.
pub const MODEL_ID: &str = "wespeaker-voxceleb-resnet34-LM";

/// At least this similar to name a speaker without asking.
const SURE_SCORE: f32 = 0.72;
/// At least this similar to suggest a name.
const MAYBE_SCORE: f32 = 0.50;
/// How much better than the next person the best one must be.
const SURE_MARGIN: f32 = 0.10;
const MAYBE_MARGIN: f32 = 0.05;
/// Less speech than this never names anyone by itself.
const MIN_SURE_SECS: f32 = 8.0;
/// Mean similarity of a speaker's pieces to their average. Below it the
/// diarizer probably mixed two people: no automatic name, and no learning.
const MIN_COHESION: f32 = 0.57;

/// Turns shorter than this carry too little voice.
const MIN_TURN_SECS: f64 = 1.5;
/// Long turns are cut here, to hear more of the meeting.
const MAX_PIECE_SECS: f64 = 6.0;
/// Speech used per speaker; more doesn't improve the vector.
const MAX_SPEECH_SECS: f64 = 45.0;
/// Quieter pieces are silence.
const MIN_PEAK: f32 = 0.003;

const SAMPLE_RATE: usize = 16_000;
const FRAME: usize = 400;
const HOP: usize = 160;
const FFT_SIZE: usize = 512;
const MELS: usize = 80;

/// The voice of one speaker in one meeting.
#[derive(Clone, Debug, PartialEq)]
pub struct VoicePrint {
    /// Unit length.
    pub embedding: Vec<f32>,
    pub seconds: f32,
    pub cohesion: f32,
}

impl VoicePrint {
    /// Clean enough to learn from.
    pub fn teaches(&self) -> bool {
        self.cohesion >= MIN_COHESION
    }
}

/// A voice the user put a name to.
#[derive(Clone, Debug)]
pub struct KnownVoice {
    pub person: String,
    pub embedding: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Recognition {
    /// Name the speaker.
    Sure(String),
    /// Ask the user.
    Maybe(String),
    Unknown,
}

// ---- Matching -----------------------------------------------------------------

/// Lowercase and without accents, to compare names.
pub fn fold_name(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether two names can be the same person: equal, or one is the other with
/// words left out ("Oscar Marino" and "Oscar Marino Acevedo").
fn compatible_names(a: &str, b: &str) -> bool {
    let (a, b) = (fold_name(a), fold_name(b));
    let (a, b): (Vec<&str>, Vec<&str>) = (a.split(' ').collect(), b.split(' ').collect());
    a.iter().all(|w| b.contains(w)) || b.iter().all(|w| a.contains(w))
}

/// Whether a speaker name stands for one person. "Otros" or "Hablante 3"
/// must not teach a voice.
pub fn is_person_name(name: &str) -> bool {
    const NOT_PEOPLE: [&str; 14] = [
        "otro",
        "otros",
        "otra",
        "otras",
        "varios",
        "varias",
        "desconocido",
        "desconocida",
        "nadie",
        "ruido",
        "hablante",
        "speaker",
        "unknown",
        "others",
    ];
    let folded = fold_name(name);
    let first = folded.split(' ').next().unwrap_or_default();
    folded.chars().any(char::is_alphabetic) && !NOT_PEOPLE.contains(&first)
}

pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Who a voice belongs to, by its most similar sample.
pub fn recognize(print: &VoicePrint, known: &[KnownVoice]) -> Recognition {
    // Folded name -> best score and the name as written.
    let mut best: HashMap<String, (f32, &str)> = HashMap::new();
    for voice in known {
        let score = similarity(&print.embedding, &voice.embedding);
        let entry = best
            .entry(fold_name(&voice.person))
            .or_insert((score, voice.person.as_str()));
        if score > entry.0 {
            *entry = (score, voice.person.as_str());
        }
    }
    let Some(&(score, person)) = best.values().max_by(|a, b| a.0.total_cmp(&b.0)) else {
        return Recognition::Unknown;
    };
    let runner_up = best
        .values()
        .filter(|(_, other)| !compatible_names(person, other))
        .map(|(s, _)| *s)
        .fold(f32::MIN, f32::max);
    let margin = score - runner_up;
    if score >= SURE_SCORE
        && margin >= SURE_MARGIN
        && print.seconds >= MIN_SURE_SECS
        && print.teaches()
    {
        Recognition::Sure(person.to_string())
    } else if score >= MAYBE_SCORE && margin >= MAYBE_MARGIN {
        Recognition::Maybe(person.to_string())
    } else {
        Recognition::Unknown
    }
}

// ---- Vectors --------------------------------------------------------------------

pub fn to_blob(embedding: &[f32]) -> Vec<u8> {
    embedding.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn from_blob(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

/// Scale to unit length; `None` for a vector without direction.
pub fn normalized(mut v: Vec<f32>) -> Option<Vec<f32>> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !norm.is_finite() || norm <= f32::EPSILON {
        return None;
    }
    v.iter_mut().for_each(|x| *x /= norm);
    Some(v)
}

/// Summarise a speaker's pieces (unit vectors) into one print.
fn combine(pieces: &[Vec<f32>], seconds: f32) -> Option<VoicePrint> {
    let first = pieces.first()?;
    let mut sum = vec![0.0f32; first.len()];
    for piece in pieces {
        for (s, v) in sum.iter_mut().zip(piece) {
            *s += v;
        }
    }
    let embedding = normalized(sum)?;
    let cohesion = pieces
        .iter()
        .map(|p| similarity(p, &embedding))
        .sum::<f32>()
        / pieces.len() as f32;
    Some(VoicePrint {
        embedding,
        seconds,
        cohesion,
    })
}

/// The stretches of a speaker's turns to listen to: longest turns first.
fn pick_pieces(turns: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut turns: Vec<(f64, f64)> = turns
        .iter()
        .copied()
        .filter(|(start, end)| end - start >= MIN_TURN_SECS)
        .collect();
    turns.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
    let mut picked = Vec::new();
    let mut total = 0.0;
    for (start, end) in turns {
        if total >= MAX_SPEECH_SECS {
            break;
        }
        let end = end.min(start + MAX_PIECE_SECS);
        total += end - start;
        picked.push((start, end));
    }
    picked
}

/// Kaldi-compatible log-mel features, as the model was trained on.
struct MelFeatures {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    /// Per mel band: first FFT bin and the weights from there on.
    bands: Vec<(usize, Vec<f32>)>,
}

impl MelFeatures {
    fn new() -> Self {
        let window = (0..FRAME)
            .map(|i| {
                let phase = 2.0 * std::f64::consts::PI * i as f64 / (FRAME - 1) as f64;
                (0.54 - 0.46 * phase.cos()) as f32
            })
            .collect();
        let mel = |hz: f64| 1127.0 * (1.0 + hz / 700.0).ln();
        let (low, high) = (mel(20.0), mel(SAMPLE_RATE as f64 / 2.0));
        let step = (high - low) / (MELS + 1) as f64;
        let bin_hz = SAMPLE_RATE as f64 / FFT_SIZE as f64;
        let bands = (0..MELS)
            .map(|band| {
                let left = low + band as f64 * step;
                let (center, right) = (left + step, left + 2.0 * step);
                let mut first = 0;
                let mut weights = Vec::new();
                for bin in 0..FFT_SIZE / 2 {
                    let m = mel(bin_hz * bin as f64);
                    if m <= left || m >= right {
                        continue;
                    }
                    if weights.is_empty() {
                        first = bin;
                    }
                    let weight = if m <= center {
                        (m - left) / (center - left)
                    } else {
                        (right - m) / (right - center)
                    };
                    weights.push(weight as f32);
                }
                (first, weights)
            })
            .collect();
        Self {
            fft: FftPlanner::new().plan_fft_forward(FFT_SIZE),
            window,
            bands,
        }
    }

    /// One row of `MELS` values per 10 ms frame, row after row.
    fn compute(&self, samples: &[f32]) -> Vec<f32> {
        if samples.len() < FRAME {
            return Vec::new();
        }
        let frames = 1 + (samples.len() - FRAME) / HOP;
        let mut out = Vec::with_capacity(frames * MELS);
        let mut buffer = vec![Complex::new(0.0f32, 0.0); FFT_SIZE];
        for frame in samples.windows(FRAME).step_by(HOP) {
            let mean = frame.iter().sum::<f32>() / FRAME as f32;
            // The model expects 16-bit sample values.
            let value = |i: usize| (frame[i] - mean) * 32_768.0;
            for (i, slot) in buffer.iter_mut().enumerate() {
                let re = if i < FRAME {
                    (value(i) - 0.97 * value(i.saturating_sub(1))) * self.window[i]
                } else {
                    0.0
                };
                *slot = Complex::new(re, 0.0);
            }
            self.fft.process(&mut buffer);
            for (first, weights) in &self.bands {
                let energy: f32 = weights
                    .iter()
                    .zip(&buffer[*first..])
                    .map(|(w, c)| w * c.norm_sqr())
                    .sum();
                out.push(energy.max(f32::EPSILON).ln());
            }
        }
        out
    }
}

/// Remove each band's average, which holds the microphone more than the voice.
fn subtract_mean(features: &mut [f32]) {
    let frames = features.len() / MELS;
    if frames == 0 {
        return;
    }
    for band in 0..MELS {
        let mean = features.iter().skip(band).step_by(MELS).sum::<f32>() / frames as f32;
        features
            .iter_mut()
            .skip(band)
            .step_by(MELS)
            .for_each(|v| *v -= mean);
    }
}

/// The loaded speaker model.
pub struct VoiceModel {
    session: Session,
    features: MelFeatures,
}

impl VoiceModel {
    pub fn load(path: &Path) -> Result<Self> {
        // Errors are flattened to text: ort's are not all Send + Sync.
        let session = Session::builder()
            .map_err(|e| anyhow!("{e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| anyhow!("{e}"))?
            .with_intra_threads(4)
            .map_err(|e| anyhow!("{e}"))?
            .commit_from_file(path)
            .map_err(|e| anyhow!("{e}"))
            .with_context(|| format!("loading {}", path.display()))?;
        Ok(Self {
            session,
            features: MelFeatures::new(),
        })
    }

    /// Unit vector of one stretch of speech.
    fn embed(&mut self, samples: &[f32]) -> Result<Option<Vec<f32>>> {
        let mut features = self.features.compute(samples);
        let frames = features.len() / MELS;
        if frames == 0 {
            return Ok(None);
        }
        subtract_mean(&mut features);
        let input = Tensor::from_array(([1usize, frames, MELS], features))
            .map_err(|e| anyhow!("voice features: {e}"))?;
        let outputs = self
            .session
            .run(ort::inputs!["feats" => input])
            .map_err(|e| anyhow!("voice model: {e}"))?;
        let (_, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| anyhow!("voice vector: {e}"))?;
        Ok(normalized(data.to_vec()))
    }

    /// The voice of a speaker from their turns (seconds) in a 16 kHz mono
    /// recording. `None` when they barely speak.
    pub fn print(&mut self, samples: &[f32], turns: &[(f64, f64)]) -> Result<Option<VoicePrint>> {
        let at = |secs: f64| ((secs.max(0.0) * SAMPLE_RATE as f64) as usize).min(samples.len());
        let mut pieces = Vec::new();
        let mut seconds = 0.0f32;
        for (start, end) in pick_pieces(turns) {
            let piece = &samples[at(start)..at(end)];
            let peak = piece.iter().fold(0.0f32, |p, s| p.max(s.abs()));
            if piece.len() < SAMPLE_RATE || peak < MIN_PEAK {
                continue;
            }
            if let Some(vector) = self.embed(piece)? {
                pieces.push(vector);
                seconds += piece.len() as f32 / SAMPLE_RATE as f32;
            }
        }
        Ok(combine(&pieces, seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(x: f32, y: f32, z: f32) -> Vec<f32> {
        normalized(vec![x, y, z]).unwrap()
    }

    fn print(embedding: Vec<f32>) -> VoicePrint {
        VoicePrint {
            embedding,
            seconds: 40.0,
            cohesion: 0.85,
        }
    }

    fn known(person: &str, embedding: Vec<f32>) -> KnownVoice {
        KnownVoice {
            person: person.into(),
            embedding,
        }
    }

    #[test]
    fn names_only_clear_voices() {
        let voices = [
            known("Miguel Burgos", unit(1.0, 0.0, 0.0)),
            known("Diana Arango", unit(0.0, 1.0, 0.0)),
        ];
        assert_eq!(
            recognize(&print(unit(1.0, 0.1, 0.0)), &voices),
            Recognition::Sure("Miguel Burgos".into())
        );
        // Similar (0.6), but not enough to be sure.
        assert_eq!(
            recognize(&print(unit(0.6, 0.0, 0.8)), &voices),
            Recognition::Maybe("Miguel Burgos".into())
        );
        // Halfway between two people.
        assert_eq!(
            recognize(&print(unit(1.0, 1.0, 0.0)), &voices),
            Recognition::Unknown
        );
        assert_eq!(
            recognize(&print(unit(0.0, 0.0, 1.0)), &voices),
            Recognition::Unknown
        );
        assert_eq!(
            recognize(&print(unit(1.0, 0.0, 0.0)), &[]),
            Recognition::Unknown
        );
    }

    #[test]
    fn little_or_mixed_speech_is_only_suggested() {
        let voices = [known("Miguel Burgos", unit(1.0, 0.0, 0.0))];
        let brief = VoicePrint {
            seconds: 4.0,
            ..print(unit(1.0, 0.0, 0.0))
        };
        let mixed = VoicePrint {
            cohesion: 0.5,
            ..print(unit(1.0, 0.0, 0.0))
        };
        for p in [brief, mixed] {
            assert_eq!(
                recognize(&p, &voices),
                Recognition::Maybe("Miguel Burgos".into())
            );
        }
    }

    #[test]
    fn spellings_of_one_name_do_not_compete() {
        let voices = [
            known("Fernando Vizcaíno", unit(1.0, 0.0, 0.0)),
            known("Fernando Vizcaino", unit(1.0, 0.05, 0.0)),
            known("Vizcaino", unit(1.0, 0.0, 0.05)),
        ];
        assert!(matches!(
            recognize(&print(unit(1.0, 0.0, 0.0)), &voices),
            Recognition::Sure(_)
        ));
        assert!(compatible_names("Oscar Marino", "Oscar Marino Acevedo"));
        assert!(!compatible_names("Sebastián Paez", "Sebastián Padilla"));
    }

    #[test]
    fn placeholders_are_not_people() {
        assert!(is_person_name("Shintaro Honda"));
        for name in ["Otros", "Hablante 3", "varios", "?", ""] {
            assert!(!is_person_name(name), "{name}");
        }
    }

    #[test]
    fn picks_the_longest_turns_within_the_limit() {
        let turns: Vec<(f64, f64)> = (0..20)
            .map(|i| {
                (
                    i as f64 * 20.0,
                    i as f64 * 20.0 + if i == 7 { 15.0 } else { 5.0 },
                )
            })
            .chain([(500.0, 501.0)])
            .collect();
        let picked = pick_pieces(&turns);
        assert_eq!(picked[0], (140.0, 146.0));
        assert!(picked.iter().all(|(s, _)| *s < 500.0));
        let total: f64 = picked.iter().map(|(s, e)| e - s).sum();
        assert!((MAX_SPEECH_SECS..MAX_SPEECH_SECS + MAX_PIECE_SECS).contains(&total));
    }

    #[test]
    fn combining_pieces_measures_their_agreement() {
        let same = combine(&[unit(1.0, 0.0, 0.0), unit(1.0, 0.0, 0.0)], 12.0).unwrap();
        assert!((same.cohesion - 1.0).abs() < 1e-5);
        assert!(same.teaches());
        let mixed = combine(
            &[
                unit(1.0, 0.0, 0.0),
                unit(0.0, 1.0, 0.0),
                unit(0.0, 0.0, 1.0),
                unit(-1.0, 0.0, 0.0),
            ],
            12.0,
        )
        .unwrap();
        assert!(!mixed.teaches());
        assert!(combine(&[], 0.0).is_none());
    }

    #[test]
    fn blobs_round_trip() {
        let v = vec![0.25, -1.5, 3.0];
        assert_eq!(from_blob(&to_blob(&v)), v);
    }

    /// Reference values from kaldi-native-fbank (hamming, 80 bands, no dither).
    #[test]
    fn features_match_kaldi() {
        let samples: Vec<f32> = (0..SAMPLE_RATE)
            .map(|i| {
                let n = i as f64;
                let tau = 2.0 * std::f64::consts::PI;
                let x = 0.3 * (tau * 220.0 * n / 16_000.0).sin()
                    + 0.1 * (tau * 1730.0 * n / 16_000.0 + 0.5).sin()
                    + 0.05 * (tau * (300.0 + 0.2 * n) * n / 16_000.0).sin()
                    + 0.01;
                x as f32
            })
            .collect();
        let features = MelFeatures::new().compute(&samples);
        assert_eq!(features.len(), 98 * MELS);
        for (frame, band, expected) in [
            (0, 0, 15.3717),
            (0, 10, 17.7673),
            (5, 79, 10.8085),
            (50, 40, 20.2473),
            (97, 3, 11.6670),
            (97, 60, 12.5272),
        ] {
            let got = features[frame * MELS + band];
            assert!(
                (got - expected).abs() < 0.05,
                "frame {frame} band {band}: {got} vs {expected}"
            );
        }
    }
}
