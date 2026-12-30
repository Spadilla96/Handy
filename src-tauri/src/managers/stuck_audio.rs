//! Get text out of audio on which the speech model gets stuck.
//!
//! On some stretches of audio a model never emits its end-of-text mark: it
//! usually starts repeating itself until its output is full, and the run fails.
//! The same audio always fails the same way, so trying again doesn't help, but
//! cutting it elsewhere does. Kept free of the engine so it can be unit tested.

use anyhow::Result;
use log::warn;

use crate::commands::history::quietest_point;

const SAMPLE_RATE: usize = 16_000;
/// Audio shorter than this isn't cut any further: what the model wrote before
/// getting stuck is used instead.
const MIN_SPLIT_SECS: usize = 10;

/// How a run of the model ended, when it didn't fail outright.
pub enum Outcome<T> {
    Done(T),
    /// The model got stuck; carries what it had written, if anything.
    Stuck(Option<T>),
}

/// The result for one stretch of the audio.
#[derive(Debug, PartialEq)]
pub struct Part<T> {
    /// Where it starts, in samples.
    pub offset: usize,
    /// Its length, in samples.
    pub len: usize,
    pub result: T,
    /// The model got stuck here, so the text may be cut short and its end
    /// repeated (see [`drop_repeated_end`]).
    pub stuck: bool,
}

/// Run the model on `audio`, cutting it in two at a quiet point (as often as
/// needed) where the model gets stuck. Other errors are returned as they are.
pub fn run_in_parts<T>(
    audio: &[f32],
    run: &mut impl FnMut(&[f32]) -> Result<Outcome<T>>,
) -> Result<Vec<Part<T>>> {
    let mut parts = Vec::new();
    // Stretches left to do, the next one last.
    let mut pending = vec![(0, audio.len())];
    while let Some((start, end)) = pending.pop() {
        let len = end - start;
        let secs = len as f64 / SAMPLE_RATE as f64;
        match run(&audio[start..end])? {
            Outcome::Done(result) => parts.push(Part {
                offset: start,
                len,
                result,
                stuck: false,
            }),
            Outcome::Stuck(_) if len >= MIN_SPLIT_SECS * SAMPLE_RATE => {
                let middle = start + len / 2;
                let cut = quietest_point(audio, middle - len / 6, middle + len / 6);
                warn!("The model got stuck on {secs:.1}s of audio; trying it in two parts");
                pending.push((cut, end));
                pending.push((start, cut));
            }
            Outcome::Stuck(partial) => {
                warn!("The model got stuck on {secs:.1}s of audio; keeping what it wrote");
                parts.extend(partial.map(|result| Part {
                    offset: start,
                    len,
                    result,
                    stuck: true,
                }));
            }
        }
    }
    Ok(parts)
}

/// Cut a text that ends repeating the same words three times or more, leaving
/// them once.
pub fn drop_repeated_end(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    for unit in 1..=words.len() / 3 {
        // Words at the end equal to the ones `unit` places before. The last
        // repetition may be incomplete.
        let repeated = (unit..words.len())
            .rev()
            .take_while(|&i| words[i] == words[i - unit])
            .count();
        if repeated >= 2 * unit {
            return words[..words.len() - repeated].join(" ");
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: usize = SAMPLE_RATE;

    /// A model that gets stuck on audio longer than `limit` samples.
    fn run(audio: &[f32], limit: usize) -> Vec<Part<usize>> {
        run_in_parts(audio, &mut |part: &[f32]| {
            Ok(if part.len() > limit {
                Outcome::Stuck(Some(part.len()))
            } else {
                Outcome::Done(part.len())
            })
        })
        .unwrap()
    }

    fn assert_covers(parts: &[Part<usize>], total: usize) {
        let mut at = 0;
        for p in parts {
            assert_eq!(p.offset, at, "parts are in order, without gaps");
            assert_eq!(p.len, p.result);
            at += p.len;
        }
        assert_eq!(at, total);
    }

    #[test]
    fn audio_without_trouble_runs_once() {
        let audio = vec![0.1; 57 * SEC];
        let parts = run(&audio, 60 * SEC);
        assert_eq!(parts.len(), 1);
        assert!(!parts[0].stuck);
        assert_covers(&parts, audio.len());
    }

    #[test]
    fn stuck_audio_is_cut_at_a_quiet_point() {
        let mut audio = vec![0.5; 57 * SEC];
        audio[30 * SEC..30 * SEC + SEC / 10].fill(0.0);
        let parts = run(&audio, 40 * SEC);
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| !p.stuck));
        assert!((30 * SEC..=30 * SEC + SEC / 10).contains(&parts[1].offset));
        assert_covers(&parts, audio.len());
    }

    #[test]
    fn audio_that_is_always_stuck_keeps_the_partial_text() {
        let audio = vec![0.1; 57 * SEC];
        let parts = run(&audio, 0);
        assert!(parts.len() > 2);
        assert!(parts.iter().all(|p| p.stuck));
        assert!(parts.iter().all(|p| p.len < MIN_SPLIT_SECS * SEC));
        assert_covers(&parts, audio.len());
    }

    #[test]
    fn other_errors_are_not_hidden() {
        let result = run_in_parts(&[0.1; 100], &mut |_: &[f32]| -> Result<Outcome<()>> {
            anyhow::bail!("out of memory")
        });
        assert_eq!(result.unwrap_err().to_string(), "out of memory");
    }

    #[test]
    fn repeated_end_is_left_once() {
        assert_eq!(drop_repeated_end("Hola. no no no no no"), "Hola. no");
        assert_eq!(
            drop_repeated_end("Ya voy, no sé qué, no sé qué, no sé qué, no sé"),
            "Ya voy, no sé qué,"
        );
    }

    #[test]
    fn normal_text_is_untouched() {
        for text in ["", "sí", "no, no, tampoco", "que sí que sí dijo él"] {
            assert_eq!(drop_repeated_end(text), text);
        }
    }
}
