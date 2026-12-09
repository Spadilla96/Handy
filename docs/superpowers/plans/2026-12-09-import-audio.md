# Importar audios — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Import an audio file from disk into History and transcribe it, optionally as a meeting.

**Architecture:** Rust decodes the file with symphonia, mixes it to mono, and resamples it to 16 kHz with the existing `FrameResampler`. It writes a normal `handy-{ts}.wav` to `recordings/` and creates a history entry with empty text. The frontend then runs the existing re-transcription command, or a new meeting command that takes options.

**Tech Stack:** Rust (symphonia 0.5, hound, rubato), Tauri 2 + tauri-specta, React/TS, zustand, i18next, `@tauri-apps/plugin-dialog`.

**Spec:** `docs/superpowers/specs/2026-12-09-import-audio-design.md`

## Global Constraints
- symphonia `0.5` (the lockfile already has 0.5.5), `default-features = false`, features `["mp3","aac","isomp4","flac","ogg","vorbis","wav","pcm"]`.
- Supported extensions (picker filter): `mp3, m4a, mp4, aac, wav, flac, ogg, oga`.
- Error strings matched by the frontend: `unsupported-format`, `empty-audio`.
- Entry timestamp is now. Title is the file stem.
- Meeting defaults: enhance `true`, model = Whisper default (`None`). Non-meeting: model `null`, enhance `false`.
- All UI strings go through i18n (en + es). Use conventional commits.

## Review Focus
1. **Mono 16 kHz WAV import:** the output keeps its duration, with no double resampling. Test it in Task 1.
2. **Stereo 48 kHz m4a from Teams:** the output is mono and keeps its duration. A stereo 44.1 kHz WAV test in Task 1 covers this.
3. **`.webm` or a renamed garbage file:** the user sees "unsupported format", the app does not crash, and no entry is created. Test it in Task 1 (garbage bytes produce `unsupported-format`).
4. **A file that holds only a header (0 samples):** it returns `empty-audio`, and no WAV is left behind. Test it in Task 1.
5. **Importing while a meeting job or re-transcription is busy:** the entry is still created, and the busy toast already shown by the stores appears. Check this manually in Task 4.

---

### Task 1: Decoder `decode_to_16k_mono`

**Files:**
- Modify: `src-tauri/Cargo.toml` (add symphonia as described in Global Constraints)
- Create: `src-tauri/src/audio_toolkit/audio/decode.rs` (with a `#[cfg(test)] mod tests`)
- Modify: `src-tauri/src/audio_toolkit/audio/mod.rs`, `src-tauri/src/audio_toolkit/mod.rs` (re-export)

**Interfaces:**
- Produces: `pub fn decode_to_16k_mono(path: &Path) -> anyhow::Result<Vec<f32>>`. On a probe or codec failure it returns an error whose message is exactly `unsupported-format`. On zero decoded samples it returns `empty-audio`.

- [ ] **Step 1: Write the failing tests** in `decode.rs`. Use `tempfile` and `hound` to write the fixtures.
  - `stereo_44k_wav_becomes_16k_mono`: 2.0 s of 440 Hz stereo at 44100. Assert `(out.len() as f64 - 32000.0).abs() / 32000.0 < 0.01`, and assert the peak is > 0.3.
  - `mono_16k_wav_passthrough_length`: 1.0 s mono at 16000. Assert `out.len()` is within 1% of 16000.
  - `garbage_is_unsupported`: a file `x.webm` holding `[0u8; 512]`. Assert `err.to_string() == "unsupported-format"`.
  - `empty_wav_is_empty_audio`: a mono WAV header with 0 samples. Assert `err.to_string() == "empty-audio"`.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml decode::` and check that it fails to compile because `decode_to_16k_mono` is not defined.
- [ ] **Step 3: Implement.**
  - Probe with a `Hint` built from the file extension, and pick the default track.
  - Decode packets into `SampleBuffer<f32>`. Average the interleaved channels into mono.
  - Ignore `DecodeError` packets.
  - Stop on `IoError(UnexpectedEof)` or on `ResetRequired`.
  - If the rate is not 16000, resample with `FrameResampler::new(rate, 16000, Duration::from_millis(30))`, using `push` and then `finish`. Truncate the output to `round(in_len * 16000 / rate)` to drop the padded last frame.
- [ ] **Step 4: Run** the same command. Expect 4 passed.
- [ ] **Step 5: Commit** with `feat(import): decode audio files to 16 kHz mono with symphonia`.

### Task 2: `import_audio_file` command

**Files:**
- Modify: `src-tauri/src/managers/history.rs`.
  - Extract the body of `save_entry` into private `insert_entry(file_name, title, text, post_process_requested, post_processed_text, post_process_prompt)`.
  - `save_entry` keeps its signature and passes `format_timestamp_title(now)`.
  - Add `pub fn save_imported_entry(&self, file_name: String, title: String) -> Result<HistoryEntry>`, which uses empty text and `post_process_requested = false`.
- Modify: `src-tauri/src/commands/history.rs`, which gets the new command plus a pure helper and its test.
- Modify: `src-tauri/src/lib.rs`, to register `commands::history::import_audio_file` in `collect_commands!`.

**Interfaces:**
- Consumes: `decode_to_16k_mono` (Task 1), `save_wav_file`.
- Produces: `#[tauri::command] #[specta::specta] pub async fn import_audio_file(history_manager: State<'_, Arc<HistoryManager>>, path: String) -> Result<HistoryEntry, String>`. In TS this is `commands.importAudioFile(path)`.
- Produces: `pub(crate) fn import_title(path: &Path) -> String`. It returns the file stem, or `"Audio"` as the fallback.

- [ ] **Step 1: Write the failing test** `import_title_uses_file_stem`. Assert that `import_title(Path::new(r"C:\a\Reunión Q4.m4a")) == "Reunión Q4"` and that `import_title(Path::new("")) == "Audio"`.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml import_title` and check that it fails.
- [ ] **Step 3: Implement** `import_title`, `save_imported_entry` and the command.
  - In `spawn_blocking`, decode the file and write it to `recordings_dir()/handy-{unix_ts}.wav`.
  - Call `verify_wav_file`. If verification fails, delete the WAV and return the error.
  - Errors from `decode_to_16k_mono` pass through as their message.
- [ ] **Step 4: Run** the test (it should pass), then `cargo clippy --manifest-path src-tauri/Cargo.toml` with no new warnings.
- [ ] **Step 5: Commit** with `feat(import): command that turns an audio file into a history entry`.

### Task 3: Meeting with options (backend)

**Files:**
- Modify: `src-tauri/src/managers/meeting.rs:686-697`. Add `pub fn start_diarization_with_options(self: &Arc<Self>, entry: HistoryEntry, name: Option<String>, options: JobOptions) -> Result<()>`. The existing `start_diarization` delegates to it with `{ model: None, enhance: true }`.
- Modify: `src-tauri/src/commands/meeting.rs`. Add `diarize_history_entry_with_options(app, id: i64, name: Option<String>, model: Option<String>, enhance: Option<bool>) -> Result<(), String>`, using the same body as `diarize_history_entry`. `enhance` defaults to `true`, and an empty `name` or `model` becomes `None`.
- Modify: `src-tauri/src/lib.rs` to register the command.

- [ ] **Step 1: Implement** both functions. Neither has logic beyond the defaults, so no unit test is needed; the build is the check.
- [ ] **Step 2: Run** `cargo clippy --manifest-path src-tauri/Cargo.toml`, then `bun run tauri dev` once so `src/bindings.ts` regenerates. Check that the bindings contain `importAudioFile` and `diarizeHistoryEntryWithOptions`.
- [ ] **Step 3: Commit** with `feat(meetings): start a meeting from a history entry with model/enhance options`, and include `src/bindings.ts` in it.

### Task 4: UI — button, dialog, focus on the new entry

**Files:**
- Create: `src/stores/importStore.ts`, a zustand store with `{ focusId: number | null; nonce: number; focus(id: number): void }`.
- Create: `src/components/import/ImportAudioDialog.tsx`.
  - Props: `{ path: string | null; onClose(): void }`.
  - Contents: the file name, a `ToggleSwitch` labelled "¿Es una reunión?", and, when it is on, a title input (prefilled with the file stem), a model `<select>` (`commands.getAvailableModels()`, first option "Whisper (predeterminado)" = `""`) and an "Mejorar audio" checkbox (default `true`).
  - The footer has Cancel and Import buttons. Import shows a spinner and "Convirtiendo…" while the import runs.
- Modify: `src/components/TopBar.tsx`. Add an icon button (`FileAudio` from lucide, `size-9`, same `bg-mid-gray/20` look as the cancel button) before the "Nueva grabación" button.
  - Show it only when not recording.
  - It calls `open({ multiple: false, filters: [{ name: t("import.filterName"), extensions: [...] }] })` from `@tauri-apps/plugin-dialog`.
- Modify: `src/App.tsx`. On `importStore.nonce > 0`, call `setCurrentSection("history")`, following the same pattern as `meetingNavigateNonce`.
- Modify: `src/components/settings/history/HistorySettings.tsx`. On a nonce change, call `setSelectedId(focusId)`.
- Modify: `src/i18n/locales/en/translation.json` and `es/translation.json`. Add an `import.*` block with: button tooltip, filter name, dialog title, isMeeting, meetingTitle, model, modelDefault, enhance, import, converting, cancel, and errors `unsupportedFormat` and `emptyAudio`.

**Import flow** (the Import button handler):
1. Call `const res = await commands.importAudioFile(path)`.
   - On error, show `toast.error` with the i18n text for `unsupported-format` or `empty-audio`. For any other error, show the raw message.
2. Call `importStore.focus(res.data.id)` and close the dialog.
3. If this is a meeting: run the model check and download confirmation from `MeetingButton` (`HistoryActions.tsx:84-96`). Set the store's pending job the way `meetingStore.diarize` does (move that logic into a new store action `diarizeWithOptions(historyId, {name, model, enhance})` that calls `commands.diarizeHistoryEntryWithOptions`).
4. Otherwise, call `commands.retryHistoryEntryTranscription(id, null, false)`. `HistoryDetail` already shows the progress through `history-retranscribe-progress`. On a `retranscribe_busy` error, show the existing busy toast.

- [ ] **Step 1: Implement** the files above.
- [ ] **Step 2: Run** `bun run lint`, `bun run format:check` and `bunx tsc --noEmit`, and expect them to be clean.
- [ ] **Step 3: Check manually** in `bun run tauri dev`:
  - An mp3 and a Teams m4a show up selected in History and get transcribed with live progress.
  - A file imported as a meeting shows `MeetingJobProgress` and then a saved meeting with the given title.
  - A `.webm` file gives the "formato no soportado" toast and creates no entry.
  - The button is hidden while recording.
  - Importing while a meeting job runs gives the busy toast, and the entry stays retryable.
- [ ] **Step 4: Commit** with `feat(import): import audio button and meeting options dialog`.

### Task 5: Ship
- [ ] Run `bun run format` and `cargo test --manifest-path src-tauri/Cargo.toml`, and check that everything passes.
- [ ] Commit the spec and the plan with `docs: import audio design and plan`. Then follow the usual flow: push to the fork, wait for the CI build, install the build, and notify the user.
