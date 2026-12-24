# Meetings assistant implementation plan

> Executed natively, in sequence (approved with the spec). Tasks share `meeting.rs`, `lib.rs`, `bindings.ts` and locales.

**Goal:** Titles from History to meetings, a Teams call notice that records in one click, a "copy for Claude" button with a daily SP-Brain ingestion, and speaker recognition across meetings.

**Architecture:** Pure logic (title rules, call tracking, prompt text, voice matching) lives in unit-tested functions; Windows and database code stays thin around it. New meeting data goes in extra columns/tables of `meetings.db`.

**Tech Stack:** Tauri 2, Rust, React/TS, rusqlite, `windows` 0.61, `ort` 2.0.0-rc.12, Node 24 `node:sqlite`.

**Spec:** `docs/superpowers/specs/2026-12-24-meetings-assistant-design.md`

## Global constraints

- No local Rust: Rust tests run in CI (`test.yml`), the app builds with `build-test.yml`.
- `bindings.ts` is edited by hand; fork strings go in `en` and `es`; Rust falls back to English for empty tray strings.
- Voice embeddings never leave the PC and never reach the Claude text.

## Review focus

1. Call window minimised (UI tree gone, mic still in use): the call must not be treated as ended.
2. Back-to-back calls: the first recording stops, the second call gets its own notice.
3. Notice clicked while the previous recording is still transcribing: the flag must not be consumed by that recording.
4. Title typed while the job runs wins over the one captured at start.
5. Direct transcription fails on a recording flagged as a meeting: it is still processed, and the flag never leaks to the next one.

## Tasks

- [ ] **1. Titles (Rust).** `history.rs`: `user_title(&str) -> Option<String>`, `HistoryManager::{find_entry, rename_entry}`; command `rename_history_entry(id, title)`. `meeting.rs`: `DiarizationJob.name`, title resolved at start and re-read on save. Tests: generated titles give `None`, imported/typed titles survive, blank gives `None`.
- [ ] **2. Raw text, Claude prompt, exclusion (Rust).** `meetings.raw_text`, `meetings.claude_excluded`; `backfill_raw_text`, `raw_transcript(id)`, `claude_prompt(..)`; commands `export_meeting_prompt`, `set_meeting_claude_excluded`. Tests: order of the two transcripts, `handy_id`, missing raw note.
- [ ] **3. UI for 1 and 2.** Shared `EditableTitle`, `MeetingTitleDialog`, `ClaudeIcon`, menu entry, locales, bindings.
- [ ] **4. Teams.** `teams.rs`: `clean_title`, `CallTracker::observe(Option<&str>, Instant) -> Vec<CallEvent>`, session state; `teams_toast.rs`; tray offer; no paste for notice sessions; setting `teams_call_notice`. Tests: grace of 20 s, title change, back-to-back calls, title clean-up.
- [ ] **5. CI, install, check in the app.**
- [ ] **6. `scripts/claude-meetings/handy-reuniones.mjs`** (`pending`, `show`, `mark`) with a `node:test` suite on temporary databases, then the scheduled task.
- [ ] **7. Voice model benchmark** on meetings 59, 61, 62, 63, 66: leave-one-meeting-out; thresholds with zero wrong automatic names.
- [ ] **8. `voices.rs`**, storage, job step, UI, "Voices" dialog. Detailed after task 7 fixes model, features and thresholds.
- [ ] **9. CI, install, check in the app; delete the temporary audio copies.**
