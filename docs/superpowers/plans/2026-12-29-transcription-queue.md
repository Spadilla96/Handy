# Transcription queue: implementation plan

**Goal:** Queue meetings and re-transcriptions; run them one at a time, surviving restarts.

**Architecture:** `managers/job_queue.rs` holds the ordered, persisted list. `MeetingManager` owns it and one runner thread that executes jobs synchronously. The frontend mirrors it from the `transcription-queue-changed` event.

**Spec:** `docs/superpowers/specs/2026-12-29-transcription-queue-design.md`

**Constraints:** no local Rust toolchain or node_modules: tests and builds run in GitHub Actions. `bindings.ts` is edited by hand. Texts in `en` and `es`.

- [ ] **Task 1: `managers/job_queue.rs`.** `JobQueue::open(Connection)`, `push(JobSpec) -> Result<i64>` (`already-queued`), `start_next() -> Option<QueuedJob>`, `finish()`, `remove_waiting(pred) -> Vec<QueuedJob>`, `rename(history_id, name)`, `items() -> Vec<QueueItem>`. Tests: order; one at a time; duplicates; same entry with another kind; restart keeps order and counts attempts; the running job can't be removed as waiting; rename persists.
- [ ] **Task 2: `managers/meeting.rs`, `commands/history.rs`.** Enqueue instead of start; runner; cancel by job id; `RetranscribeGuard` removed. Cancelling before the worker exists must still stop the job.
- [ ] **Task 3: protections.** History and meeting-audio cleanup skip queued items; a failed meeting's recording is kept; a pending model reload is held back during a job and requested after it.
- [ ] **Task 4: frontend.** Store, Meetings list, History detail and row, import.
- [ ] **Task 5: verify.** Review, CI tests, build, install.

**Review focus:** cancelling between jobs; dictating during the second of two meetings; a job that crashes Handy at every start; entry deleted while queued; watching a meeting finish while the next one starts.
