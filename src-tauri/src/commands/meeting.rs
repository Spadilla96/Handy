use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Emitter, Manager};

use crate::managers::history::HistoryManager;
use crate::managers::job_queue::QueueItem;
use crate::managers::meeting::{
    err_string, DiarizationJob, JobOptions, KnownPerson, Meeting, MeetingManager,
    MeetingModelsStatus, MeetingSummary,
};

fn manager(app: &AppHandle) -> Arc<MeetingManager> {
    app.state::<Arc<MeetingManager>>().inner().clone()
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting_models_status(app: AppHandle) -> MeetingModelsStatus {
    manager(&app).models_status()
}

#[tauri::command]
#[specta::specta]
pub async fn download_meeting_models(app: AppHandle) -> Result<(), String> {
    manager(&app).download_models().await.map_err(err_string)
}

#[tauri::command]
#[specta::specta]
pub fn list_meetings(app: AppHandle) -> Result<Vec<MeetingSummary>, String> {
    manager(&app).list().map_err(err_string)
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting(app: AppHandle, id: i64) -> Result<Meeting, String> {
    manager(&app).get(id).map_err(err_string)
}

#[tauri::command]
#[specta::specta]
pub fn rename_meeting_speaker(
    app: AppHandle,
    id: i64,
    speaker: i32,
    name: String,
) -> Result<(), String> {
    manager(&app)
        .rename_speaker(id, speaker, &name)
        .map_err(err_string)
}

/// Discard the name suggested for a speaker from their voice.
#[tauri::command]
#[specta::specta]
pub fn dismiss_speaker_voice(app: AppHandle, id: i64, speaker: i32) -> Result<(), String> {
    manager(&app).dismiss_voice(id, speaker).map_err(err_string)
}

/// People Handy can recognise by voice.
#[tauri::command]
#[specta::specta]
pub fn list_known_people(app: AppHandle) -> Result<Vec<KnownPerson>, String> {
    manager(&app).known_people().map_err(err_string)
}

/// Rename a known person; using another person's name merges both.
#[tauri::command]
#[specta::specta]
pub fn rename_known_person(app: AppHandle, from: String, to: String) -> Result<(), String> {
    manager(&app).rename_person(&from, &to).map_err(err_string)
}

/// Delete a person's voice samples.
#[tauri::command]
#[specta::specta]
pub fn forget_known_person(app: AppHandle, name: String) -> Result<(), String> {
    manager(&app).forget_person(&name).map_err(err_string)
}

#[tauri::command]
#[specta::specta]
pub fn rename_meeting(app: AppHandle, id: i64, name: String) -> Result<(), String> {
    manager(&app).rename(id, &name).map_err(err_string)
}

#[tauri::command]
#[specta::specta]
pub fn delete_meeting(app: AppHandle, id: i64) -> Result<(), String> {
    manager(&app).delete(id).map_err(err_string)
}

/// Delete only the recording, keeping the transcript.
#[tauri::command]
#[specta::specta]
pub fn delete_meeting_audio(app: AppHandle, id: i64) -> Result<(), String> {
    manager(&app).delete_audio(id).map_err(err_string)
}

/// Exempt (or not) the recording from the 7-day automatic deletion.
#[tauri::command]
#[specta::specta]
pub fn set_meeting_keep_audio(app: AppHandle, id: i64, keep: bool) -> Result<(), String> {
    manager(&app).set_keep_audio(id, keep).map_err(err_string)
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting_audio_path(app: AppHandle, id: i64) -> Result<String, String> {
    manager(&app)
        .audio_path(id)
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(err_string)
}

#[tauri::command]
#[specta::specta]
pub fn export_meeting_markdown(app: AppHandle, id: i64) -> Result<String, String> {
    manager(&app).markdown(id).map_err(err_string)
}

/// Saves the Markdown export under Documents and returns its path.
#[tauri::command]
#[specta::specta]
pub fn save_meeting_markdown(app: AppHandle, id: i64) -> Result<String, String> {
    manager(&app)
        .save_markdown(id)
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(err_string)
}

/// The original (non-diarized) transcription of a meeting.
#[tauri::command]
#[specta::specta]
pub async fn get_meeting_raw_transcript(app: AppHandle, id: i64) -> Result<String, String> {
    let m = manager(&app);
    tokio::task::spawn_blocking(move || m.raw_transcript(id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err_string)?
        .ok_or_else(|| "no-source".to_string())
}

/// A message to paste into Claude: ingest this meeting, with both the
/// speaker-labeled and the original transcription.
#[tauri::command]
#[specta::specta]
pub async fn export_meeting_prompt(app: AppHandle, id: i64) -> Result<String, String> {
    let m = manager(&app);
    tokio::task::spawn_blocking(move || m.claude_prompt(id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err_string)
}

/// Leave a meeting out of (or back into) the daily ingestion by Claude.
#[tauri::command]
#[specta::specta]
pub fn set_meeting_claude_excluded(app: AppHandle, id: i64, excluded: bool) -> Result<(), String> {
    manager(&app)
        .set_claude_excluded(id, excluded)
        .map_err(err_string)
}

/// Queue a history entry's recording to become a meeting. Returns once it is
/// queued; the outcome arrives as `meeting-saved` or
/// `meeting-diarize-failed`.
#[tauri::command]
#[specta::specta]
pub async fn diarize_history_entry(app: AppHandle, id: i64) -> Result<(), String> {
    let history = app.state::<Arc<HistoryManager>>().inner().clone();
    let entry = history
        .get_entry_by_id(id)
        .await
        .map_err(err_string)?
        .ok_or_else(|| format!("History entry {id} not found"))?;
    let m = manager(&app);
    tokio::task::spawn_blocking(move || m.start_diarization(entry, None))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err_string)
}

/// Like `diarize_history_entry`, with a meeting name, text model and audio
/// enhancement (default on). Empty `name`/`model` mean none / the default.
#[tauri::command]
#[specta::specta]
pub async fn diarize_history_entry_with_options(
    app: AppHandle,
    id: i64,
    name: Option<String>,
    model: Option<String>,
    enhance: Option<bool>,
) -> Result<(), String> {
    let history = app.state::<Arc<HistoryManager>>().inner().clone();
    let entry = history
        .get_entry_by_id(id)
        .await
        .map_err(err_string)?
        .ok_or_else(|| format!("History entry {id} not found"))?;
    let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    let options = JobOptions {
        model: model.filter(|m| !m.is_empty()),
        enhance: enhance.unwrap_or(true),
    };
    let m = manager(&app);
    tokio::task::spawn_blocking(move || m.start_diarization_with_options(entry, name, options))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err_string)
}

/// Redo a saved meeting (speakers and text) from its own recording, with an
/// optional text model and audio enhancement. Returns once it is queued; the
/// outcome arrives as `meeting-updated` or
/// `meeting-diarize-failed`.
#[tauri::command]
#[specta::specta]
pub async fn retranscribe_meeting(
    app: AppHandle,
    id: i64,
    model: Option<String>,
    enhance: Option<bool>,
) -> Result<(), String> {
    let options = JobOptions {
        model,
        enhance: enhance.unwrap_or(false),
    };
    let m = manager(&app);
    tokio::task::spawn_blocking(move || m.retranscribe_meeting(id, options))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err_string)
}

/// A recording flagged mid-session as a meeting: once its direct transcription
/// is saved, it is processed as a meeting (speaker separation) automatically.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
pub struct PendingMeeting {
    pub enabled: bool,
    pub name: String,
}

#[derive(Default)]
pub struct PendingMeetingState(pub Mutex<PendingMeeting>);

/// Replace the pending state and tell every window.
pub fn write_pending_meeting(app: &AppHandle, value: PendingMeeting) {
    *app.state::<PendingMeetingState>().0.lock().unwrap() = value.clone();
    let _ = app.emit("pending-meeting-changed", value);
}

pub fn current_pending_meeting(app: &AppHandle) -> PendingMeeting {
    app.state::<PendingMeetingState>().0.lock().unwrap().clone()
}

/// Read and clear the flag (used when a recording ends).
pub fn take_pending_meeting(app: &AppHandle) -> PendingMeeting {
    let taken = std::mem::take(&mut *app.state::<PendingMeetingState>().0.lock().unwrap());
    if taken.enabled || !taken.name.is_empty() {
        let _ = app.emit("pending-meeting-changed", PendingMeeting::default());
    }
    taken
}

pub fn clear_pending_meeting(app: &AppHandle) {
    let _ = take_pending_meeting(app);
}

#[tauri::command]
#[specta::specta]
pub fn set_pending_meeting(app: AppHandle, enabled: bool, name: String) {
    write_pending_meeting(
        &app,
        PendingMeeting {
            enabled,
            name: if enabled { name } else { String::new() },
        },
    );
}

#[tauri::command]
#[specta::specta]
pub fn get_pending_meeting(app: AppHandle) -> PendingMeeting {
    current_pending_meeting(&app)
}

/// Stop a job if it is running, or take it out of the queue.
#[tauri::command]
#[specta::specta]
pub fn cancel_transcription_job(app: AppHandle, id: i64) {
    manager(&app).cancel_job(id);
}

/// The transcription queue in order, the running job first. Changes are
/// announced by `transcription-queue-changed`.
#[tauri::command]
#[specta::specta]
pub fn get_transcription_queue(app: AppHandle) -> Vec<QueueItem> {
    manager(&app).queue_items()
}

#[tauri::command]
#[specta::specta]
pub fn get_diarization_job(app: AppHandle) -> Option<DiarizationJob> {
    manager(&app).current_job()
}
