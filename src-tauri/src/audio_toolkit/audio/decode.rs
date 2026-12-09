//! Decode an audio file of any supported format (mp3, m4a/mp4, aac, wav,
//! flac, ogg/vorbis) into the 16 kHz mono samples the rest of Handy uses.

use super::FrameResampler;
use anyhow::{anyhow, Result};
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Error message for a file whose container or codec can't be read.
/// The frontend matches on this exact string.
pub const UNSUPPORTED_FORMAT: &str = "unsupported-format";
/// Error message for a file that decodes to no audio at all.
pub const EMPTY_AUDIO: &str = "empty-audio";

const TARGET_HZ: usize = 16_000;

/// Decode `path`, mix it down to mono and resample it to 16 kHz.
///
/// Fails with [`UNSUPPORTED_FORMAT`] when the file can't be read as audio and
/// with [`EMPTY_AUDIO`] when it holds no samples. Decoding streams through
/// the resampler, so a long recording never sits in memory at its source rate.
pub fn decode_to_16k_mono(path: &Path) -> Result<Vec<f32>> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|_| anyhow!(UNSUPPORTED_FORMAT))?;
    let mut format = probed.format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!(UNSUPPORTED_FORMAT))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| anyhow!(UNSUPPORTED_FORMAT))?;

    let mut out: Vec<f32> = Vec::new();
    let mut resampler: Option<FrameResampler> = None;
    let mut source_hz = 0usize;
    let mut source_len = 0usize;
    let mut mono: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A corrupt packet: skip it, like a media player would.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };

        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);

        mono.clear();
        for frame in buf.samples().chunks(channels) {
            mono.push(frame.iter().sum::<f32>() / channels as f32);
        }
        if mono.is_empty() {
            continue;
        }

        let r = resampler.get_or_insert_with(|| {
            source_hz = spec.rate as usize;
            FrameResampler::new(source_hz, TARGET_HZ, Duration::from_millis(30))
        });
        source_len += mono.len();
        r.push(&mono, |frame| out.extend_from_slice(frame));
    }

    let Some(mut r) = resampler else {
        return Err(anyhow!(EMPTY_AUDIO));
    };
    r.finish(|frame| out.extend_from_slice(frame));

    // The resampler pads its last frame with zeros; keep only real audio.
    let expected = ((source_len as f64) * TARGET_HZ as f64 / source_hz as f64).round() as usize;
    out.truncate(expected);
    if out.is_empty() {
        return Err(anyhow!(EMPTY_AUDIO));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};

    fn write_sine_wav(path: &Path, rate: u32, channels: u16, secs: f64) {
        let spec = WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut w = WavWriter::create(path, spec).unwrap();
        let n = (rate as f64 * secs) as usize;
        for i in 0..n {
            let v = (2.0 * std::f64::consts::PI * 440.0 * i as f64 / rate as f64).sin() * 0.5;
            for _ in 0..channels {
                w.write_sample((v * i16::MAX as f64) as i16).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    fn within_1pct(actual: usize, expected: usize) -> bool {
        (actual as f64 - expected as f64).abs() / expected as f64 <= 0.01
    }

    #[test]
    fn stereo_44k_wav_becomes_16k_mono() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stereo.wav");
        write_sine_wav(&path, 44_100, 2, 2.0);

        let out = decode_to_16k_mono(&path).unwrap();

        assert!(within_1pct(out.len(), 32_000), "len = {}", out.len());
        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.3, "peak = {peak}");
    }

    #[test]
    fn mono_16k_wav_passthrough_length() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mono.wav");
        write_sine_wav(&path, 16_000, 1, 1.0);

        let out = decode_to_16k_mono(&path).unwrap();

        assert!(within_1pct(out.len(), 16_000), "len = {}", out.len());
    }

    #[test]
    fn garbage_is_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.webm");
        std::fs::write(&path, [0u8; 512]).unwrap();

        let err = decode_to_16k_mono(&path).unwrap_err();

        assert_eq!(err.to_string(), UNSUPPORTED_FORMAT);
    }

    #[test]
    fn empty_wav_is_empty_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.wav");
        write_sine_wav(&path, 16_000, 1, 0.0);

        let err = decode_to_16k_mono(&path).unwrap_err();

        assert_eq!(err.to_string(), EMPTY_AUDIO);
    }
}
