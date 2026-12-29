use crate::actions::process_transcription_output;
use crate::managers::{
    history::{user_title, HistoryEntry, HistoryManager, PaginatedHistory},
    job_queue::JobKind,
    meeting::{JobOptions, MeetingManager},
    transcription::TranscriptionManager,
};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

/// Sent as `history-retranscribe-progress` after each window of a
/// re-transcription is done (and once with `done: 0` when it starts).
#[derive(Clone, Serialize)]
struct RetranscribeProgress {
    id: i64,
    done: usize,
    total: usize,
    elapsed_ms: u64,
    /// Everything transcribed so far, shown live while the rest runs.
    text: String,
}

#[tauri::command]
#[specta::specta]
pub async fn get_history_entries(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    cursor: Option<i64>,
    limit: Option<usize>,
) -> Result<PaginatedHistory, String> {
    history_manager
        .get_history_entries(cursor, limit)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn toggle_history_entry_saved(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    history_manager
        .toggle_saved_status(id)
        .await
        .map_err(|e| e.to_string())
}

/// Title an entry; empty goes back to its date. If it is being processed as a
/// meeting right now, the meeting takes the new title.
#[tauri::command]
#[specta::specta]
pub fn rename_history_entry(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
    title: String,
) -> Result<(), String> {
    let entry = history_manager
        .rename_entry(id, &title)
        .map_err(|e| e.to_string())?;
    if let Some(meetings) = app.try_state::<Arc<MeetingManager>>() {
        meetings.job_entry_renamed(id, user_title(&entry.title).unwrap_or_default());
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn get_audio_file_path(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    file_name: String,
) -> Result<String, String> {
    let path = history_manager.get_audio_file_path(&file_name);
    path.to_str()
        .ok_or_else(|| "Invalid file path".to_string())
        .map(|s| s.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn delete_history_entry(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    // A meeting being made from it goes on: it has its own copy of the audio.
    if let Some(meetings) = app.try_state::<Arc<MeetingManager>>() {
        meetings.remove_waiting(|j| {
            j.spec.kind == JobKind::Text && j.spec.history_id == Some(id)
        });
    }
    history_manager
        .delete_entry(id)
        .await
        .map_err(|e| e.to_string())
}

/// Queue transcribing a history entry's recording again. Returns once it is
/// queued; see [`MeetingManager::retranscribe_entry`] for the events.
#[tauri::command]
#[specta::specta]
pub async fn retry_history_entry_transcription(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
    model: Option<String>,
    enhance: Option<bool>,
) -> Result<(), String> {
    let entry = history_manager
        .get_entry_by_id(id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("History entry {} not found", id))?;
    let options = JobOptions {
        model,
        enhance: enhance.unwrap_or(false),
    };
    app.try_state::<Arc<MeetingManager>>()
        .ok_or_else(|| "The transcription queue is not available".to_string())?
        .retranscribe_entry(&entry, options)
        .map_err(|e| e.to_string())
}

/// Transcribe a history entry's recording again and save the new text. Blocks
/// until done; run by the transcription queue, which makes sure nothing else
/// changes the model meanwhile.
pub(crate) fn transcribe_entry(
    app: &AppHandle,
    id: i64,
    model: Option<String>,
    enhance: bool,
    cancelled: &dyn Fn() -> bool,
) -> anyhow::Result<()> {
    let history_manager = app.state::<Arc<HistoryManager>>();
    let tm = app.state::<Arc<TranscriptionManager>>();
    let entry = history_manager
        .find_entry(id)?
        .ok_or_else(|| anyhow::anyhow!("History entry {id} not found"))?;

    let audio_path = history_manager.get_audio_file_path(&entry.file_name);
    let mut samples = crate::audio_toolkit::read_wav_samples(&audio_path)
        .map_err(|e| anyhow::anyhow!("Failed to load audio: {e}"))?;

    if samples.is_empty() {
        anyhow::bail!("Recording has no audio samples");
    }

    // Optional: high-pass + volume normalization for distant voices. Only the
    // copy fed to the model is changed; the recording on disk is untouched.
    if enhance {
        samples = crate::audio_toolkit::enhance::enhance_speech(&samples);
    }

    // `model` overrides the selected model for this re-transcription only.
    // With one, a pending reload of the selected model waits until the end, or
    // a dictation meanwhile would swap the model halfway through.
    let reload_after = match &model {
        None => {
            tm.initiate_model_load();
            false
        }
        Some(m) => {
            let pending = tm.take_pending_reload();
            let swap = tm.get_current_model().as_deref() != Some(m.as_str());
            if swap {
                if let Err(e) = tm.load_model(m) {
                    tm.reload_model_on_next_use();
                    return Err(e);
                }
            }
            pending || swap
        }
    };

    // Long recordings (meetings) must not be fed to the model in one go: its
    // compute graph grows with the audio length (a 47 min meeting asked for a
    // 127 GB buffer and failed). Transcribe in short windows and join them.
    let transcription = (|| -> anyhow::Result<String> {
        let mut parts: Vec<String> = Vec::new();
        let chunks = split_at_quiet_points(&samples);
        let total = chunks.len();
        let started = std::time::Instant::now();
        let emit = |done: usize, parts: &[String]| {
            let _ = app.emit(
                "history-retranscribe-progress",
                RetranscribeProgress {
                    id,
                    done,
                    total,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    text: parts.join(" "),
                },
            );
        };
        emit(0, &parts);
        for (i, chunk) in chunks.into_iter().enumerate() {
            if cancelled() {
                anyhow::bail!("cancelled");
            }
            let text = tm.transcribe(chunk.to_vec())?;
            let text = text.trim();
            if !text.is_empty() {
                parts.push(text.to_string());
            }
            emit(i + 1, &parts);
        }
        Ok(parts.join(" "))
    })();

    // Go back to the selected model the next time one is needed.
    if reload_after {
        tm.reload_model_on_next_use();
    }
    let transcription = transcription?;
    if cancelled() {
        anyhow::bail!("cancelled");
    }
    if transcription.is_empty() {
        anyhow::bail!("Recording contains no speech");
    }

    let processed = tauri::async_runtime::block_on(process_transcription_output(
        app,
        &transcription,
        entry.post_process_requested,
    ));
    history_manager.update_transcription(
        id,
        transcription,
        processed.post_processed_text,
        processed.post_process_prompt,
    )?;
    Ok(())
}

/// Title for an imported file: its name without the extension.
pub(crate) fn import_title(path: &std::path::Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Audio".to_string())
}

/// A recordings-folder name for an imported file that no file uses yet.
/// Its own prefix keeps it apart from live recordings (`handy-{ts}.wav`),
/// which may finish in the same second.
pub(crate) fn import_wav_name(dir: &std::path::Path, timestamp: i64) -> String {
    let base = format!("handy-import-{timestamp}");
    let mut name = format!("{base}.wav");
    let mut n = 1;
    while dir.join(&name).exists() {
        name = format!("{base}-{n}.wav");
        n += 1;
    }
    name
}

/// Convert an audio file (mp3, m4a/mp4, aac, wav, flac, ogg) into a
/// recording and add it to History with no text yet. The caller then
/// transcribes it (`retry_history_entry_transcription`) or processes it as a
/// meeting. Errors `unsupported-format` and `empty-audio` are matched by the
/// frontend.
#[tauri::command]
#[specta::specta]
pub async fn import_audio_file(
    history_manager: State<'_, Arc<HistoryManager>>,
    path: String,
) -> Result<HistoryEntry, String> {
    let hm = Arc::clone(&history_manager);
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<HistoryEntry> {
        let source = std::path::PathBuf::from(&path);
        let file_name = import_wav_name(hm.recordings_dir(), chrono::Utc::now().timestamp());
        let wav_path = hm.recordings_dir().join(&file_name);
        let samples = crate::audio_toolkit::decode_to_16k_wav(&source, &wav_path)?;

        let saved = crate::audio_toolkit::verify_wav_file(&wav_path, samples)
            .and_then(|_| hm.save_imported_entry(file_name, import_title(&source)));
        if saved.is_err() {
            let _ = std::fs::remove_file(&wav_path);
        }
        saved
    })
    .await
    .map_err(|e| format!("Import task panicked: {}", e))?
    .map_err(|e| e.to_string())
}

/// Sample rate of the audio returned by `read_wav_samples`.
const SAMPLE_RATE: usize = 16_000;
/// Target window length fed to the model per call.
const CHUNK_SECS: usize = 60;
/// How far before the target boundary we look for a quiet spot to cut at.
const SEARCH_SECS: usize = 5;

/// Split `samples` into windows of about `CHUNK_SECS`, cutting each one at the
/// quietest 50 ms frame in the last `SEARCH_SECS` so words aren't split.
pub(crate) fn split_at_quiet_points(samples: &[f32]) -> Vec<&[f32]> {
    let chunk = CHUNK_SECS * SAMPLE_RATE;
    let search = SEARCH_SECS * SAMPLE_RATE;
    let frame = SAMPLE_RATE / 20;
    let mut out = Vec::new();
    let mut start = 0;
    while start < samples.len() {
        let target = start + chunk;
        if target >= samples.len() {
            out.push(&samples[start..]);
            break;
        }
        let from = target - search;
        let mut best = target;
        let mut best_energy = f32::MAX;
        let mut pos = from;
        while pos + frame <= target {
            let energy: f32 = samples[pos..pos + frame].iter().map(|s| s * s).sum();
            if energy < best_energy {
                best_energy = energy;
                best = pos + frame / 2;
            }
            pos += frame;
        }
        out.push(&samples[start..best]);
        start = best;
    }
    out
}

#[tauri::command]
#[specta::specta]
pub async fn update_history_limit(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    limit: usize,
) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    settings.history_limit = limit;
    crate::settings::write_settings(&app, settings);

    history_manager
        .cleanup_old_entries()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn update_recording_retention_period(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    period: String,
) -> Result<(), String> {
    use crate::settings::RecordingRetentionPeriod;

    let retention_period = match period.as_str() {
        "never" => RecordingRetentionPeriod::Never,
        "preserve_limit" => RecordingRetentionPeriod::PreserveLimit,
        "days3" => RecordingRetentionPeriod::Days3,
        "weeks2" => RecordingRetentionPeriod::Weeks2,
        "months3" => RecordingRetentionPeriod::Months3,
        _ => return Err(format!("Invalid retention period: {}", period)),
    };

    let mut settings = crate::settings::get_settings(&app);
    settings.recording_retention_period = retention_period;
    crate::settings::write_settings(&app, settings);

    history_manager
        .cleanup_old_entries()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_wav_name_never_reuses_a_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(import_wav_name(dir.path(), 5), "handy-import-5.wav");
        std::fs::write(dir.path().join("handy-import-5.wav"), b"x").unwrap();
        std::fs::write(dir.path().join("handy-import-5-1.wav"), b"x").unwrap();
        assert_eq!(import_wav_name(dir.path(), 5), "handy-import-5-2.wav");
    }

    #[test]
    fn import_title_uses_file_stem() {
        let path = std::path::Path::new("dir").join("Reunión Q4.m4a");
        assert_eq!(import_title(&path), "Reunión Q4");
        assert_eq!(import_title(std::path::Path::new("")), "Audio");
    }

    #[test]
    fn short_audio_is_one_chunk() {
        let samples = vec![0.1f32; 10 * SAMPLE_RATE];
        let chunks = split_at_quiet_points(&samples);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), samples.len());
    }

    #[test]
    fn long_audio_is_split_without_losing_samples() {
        let samples = vec![0.1f32; 47 * 60 * SAMPLE_RATE];
        let chunks = split_at_quiet_points(&samples);
        assert!(chunks.len() > 40);
        assert_eq!(chunks.iter().map(|c| c.len()).sum::<usize>(), samples.len());
        let max = (CHUNK_SECS + 1) * SAMPLE_RATE;
        assert!(chunks.iter().all(|c| !c.is_empty() && c.len() <= max));
    }

    #[test]
    fn cuts_at_the_quiet_spot() {
        // Loud everywhere except a silent 50 ms frame ~2 s before the target.
        let mut samples = vec![0.5f32; 130 * SAMPLE_RATE];
        let quiet = CHUNK_SECS * SAMPLE_RATE - 2 * SAMPLE_RATE;
        samples[quiet..quiet + SAMPLE_RATE / 20].fill(0.0);
        let chunks = split_at_quiet_points(&samples);
        let first = chunks[0].len();
        assert!(first >= quiet && first <= quiet + SAMPLE_RATE / 20);
    }
}
