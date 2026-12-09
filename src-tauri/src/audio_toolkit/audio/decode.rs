//! Decode an audio file of any supported format (mp3, m4a/mp4, aac, wav,
//! flac, ogg/vorbis) into the 16 kHz mono WAV the rest of Handy uses.

use super::FrameResampler;
use anyhow::{anyhow, Result};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::fs::File;
use std::io::{BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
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
/// Samples kept back from the WAV until the end, so the resampler's zero
/// padding (well under this) can be dropped instead of written.
const HOLD_BACK: usize = 16_384;

/// Decode `src`, mix it down to mono, resample it to 16 kHz and write it to
/// `dst` as a 16-bit WAV. Returns the number of samples written.
///
/// Fails with [`UNSUPPORTED_FORMAT`] when the file can't be read as audio and
/// with [`EMPTY_AUDIO`] when it holds no samples; on any failure `dst` is
/// removed. Audio streams straight to disk, so memory stays flat even for
/// recordings of several hours.
pub fn decode_to_16k_wav(src: &Path, dst: &Path) -> Result<usize> {
    let result = decode_into(src, dst);
    if result.is_err() {
        let _ = std::fs::remove_file(dst);
    }
    result
}

fn decode_into(src: &Path, dst: &Path) -> Result<usize> {
    let file = File::open(src)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = src.extension().and_then(|e| e.to_str()) {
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

    let mut sink = WavSink::new(dst);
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
        r.push(&mono, |frame| sink.push(frame));
    }

    let Some(mut r) = resampler else {
        return Err(anyhow!(EMPTY_AUDIO));
    };
    r.finish(|frame| sink.push(frame));

    // The resampler pads its last frame with zeros; keep only real audio.
    let expected = ((source_len as f64) * TARGET_HZ as f64 / source_hz as f64).round() as usize;
    sink.finish(expected)
}

/// Writes 16 kHz mono samples to a WAV, holding the last [`HOLD_BACK`] back
/// until the real length is known. The file is created on the first write.
struct WavSink {
    path: PathBuf,
    writer: Option<WavWriter<BufWriter<File>>>,
    tail: Vec<f32>,
    written: usize,
    error: Option<anyhow::Error>,
}

impl WavSink {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            writer: None,
            tail: Vec::new(),
            written: 0,
            error: None,
        }
    }

    fn push(&mut self, frame: &[f32]) {
        if self.error.is_some() {
            return;
        }
        self.tail.extend_from_slice(frame);
        if self.tail.len() > 2 * HOLD_BACK {
            let n = self.tail.len() - HOLD_BACK;
            if let Err(e) = self.write(n) {
                self.error = Some(e);
            }
        }
    }

    /// Write the first `n` held samples.
    fn write(&mut self, n: usize) -> Result<()> {
        if self.writer.is_none() {
            let spec = WavSpec {
                channels: 1,
                sample_rate: TARGET_HZ as u32,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            };
            self.writer = Some(WavWriter::create(&self.path, spec)?);
        }
        if let Some(writer) = self.writer.as_mut() {
            for &s in &self.tail[..n] {
                writer.write_sample((s * i16::MAX as f32) as i16)?;
            }
        }
        self.tail.drain(..n);
        self.written += n;
        Ok(())
    }

    /// Write what is left of the first `total` samples and close the file.
    fn finish(mut self, total: usize) -> Result<usize> {
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        let n = total.saturating_sub(self.written).min(self.tail.len());
        if n > 0 {
            self.write(n)?;
        }
        match self.writer.take() {
            Some(writer) => {
                writer.finalize()?;
                Ok(self.written)
            }
            None => Err(anyhow!(EMPTY_AUDIO)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_toolkit::read_wav_samples;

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
        let src = dir.path().join("stereo.wav");
        let dst = dir.path().join("out.wav");
        write_sine_wav(&src, 44_100, 2, 2.0);

        let n = decode_to_16k_wav(&src, &dst).unwrap();

        assert!(within_1pct(n, 32_000), "n = {n}");
        let out = read_wav_samples(&dst).unwrap();
        assert_eq!(out.len(), n);
        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.3, "peak = {peak}");
    }

    #[test]
    fn mono_16k_wav_passthrough_length() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("mono.wav");
        let dst = dir.path().join("out.wav");
        write_sine_wav(&src, 16_000, 1, 1.0);

        let n = decode_to_16k_wav(&src, &dst).unwrap();

        assert_eq!(n, 16_000);
        assert_eq!(read_wav_samples(&dst).unwrap().len(), 16_000);
    }

    #[test]
    fn long_file_streams_to_exact_length() {
        // Longer than the hold-back, so samples are written before the end.
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("long.wav");
        let dst = dir.path().join("out.wav");
        write_sine_wav(&src, 48_000, 2, 10.0);

        let n = decode_to_16k_wav(&src, &dst).unwrap();

        assert_eq!(n, 160_000);
        assert_eq!(read_wav_samples(&dst).unwrap().len(), 160_000);
    }

    #[test]
    fn garbage_is_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("x.webm");
        let dst = dir.path().join("out.wav");
        std::fs::write(&src, [0u8; 512]).unwrap();

        let err = decode_to_16k_wav(&src, &dst).unwrap_err();

        assert_eq!(err.to_string(), UNSUPPORTED_FORMAT);
        assert!(!dst.exists());
    }

    #[test]
    fn empty_wav_is_empty_audio() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("empty.wav");
        let dst = dir.path().join("out.wav");
        write_sine_wav(&src, 16_000, 1, 0.0);

        let err = decode_to_16k_wav(&src, &dst).unwrap_err();

        assert_eq!(err.to_string(), EMPTY_AUDIO);
        assert!(!dst.exists());
    }
}
