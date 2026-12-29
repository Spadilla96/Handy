# More than eight speakers: implementation plan

**Goal:** Re-diarize crowded meetings in windows and join speakers by voice.

**Spec:** `docs/superpowers/specs/2026-12-29-more-than-eight-speakers-design.md`

**Constraints:** no local Rust toolchain: tests and builds run in GitHub Actions. Meetings with fewer than 8 speakers must not change.

- [ ] **Task 1: `managers/speaker_merge.rs` (pure).** `windows(duration) -> Vec<(f64, f64)>`, `is_crowded(&[SpeakerSegment]) -> bool`, `merge(&[WindowSpeaker]) -> Vec<SpeakerSegment>`. Tests: short remainder joins the last window; more than eight voices stay apart; same voice joins across windows; stricter threshold inside one window; brief voices join or stay apart; ids follow first appearance.
- [ ] **Task 2: `managers/meeting.rs`.** `spawn_worker`, `diarize_in_windows`, `split_crowded` between the first pass and voice recognition. Falls back to the first pass on error; cancelling kills the current worker. Progress never goes backwards.
- [ ] **Task 3: colours for 16 speakers** in `speakerColors.ts` and `MeetingsSettings.tsx`.
- [ ] **Task 4: verify** with CI tests, build, install and the "Comité CKD" recording.

**Review focus:** cancelling between two windows; missing voice model; silent window; meeting of one window; temporary audio removed after errors.
