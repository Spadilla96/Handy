//! Follows Microsoft Teams calls (new Teams, WebView2) through UI Automation.
//!
//! Three jobs share one watcher thread:
//!
//! * **Mute sync:** the microphone button of a call has the stable id
//!   `microphone-button`; its accessible name flips between "mute" and
//!   "unmute" wording, which is the only state it exposes. While a recording is
//!   in progress, every change mutes or unmutes Handy's microphone. Outside a
//!   call nothing is touched, so the overlay button stays independent.
//! * **Audio source:** a call found while the source is "system audio only"
//!   switches it to "microphone + system", so the user's own voice is never
//!   left out of a meeting.
//! * **Call notice:** when a call starts, a Windows notification (and the tray)
//!   offers to record it as a meeting, titled after the call window. A
//!   recording started that way stops by itself once the call ends.
//!
//! Walking the UI tree is not free, so outside a recording it is gated by a
//! cheap signal: Windows records in the registry whether Teams is using the
//! microphone. That signal also keeps a call alive while its window is
//! minimised and its UI tree is gone.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

use crate::commands::meeting::{current_pending_meeting, write_pending_meeting, PendingMeeting};
use crate::managers::audio::AudioRecordingManager;

/// A call only counts as over after this long without any sign of it, so
/// reconnecting doesn't cut the recording.
const CALL_END_GRACE: Duration = Duration::from_secs(20);
/// A recording asked for from the notice can wait for the previous
/// transcription to finish, but not forever.
const START_TIMEOUT: Duration = Duration::from_secs(600);
/// Longest title taken from a window name.
const MAX_TITLE_CHARS: usize = 80;

static CALL_ACTIVE: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State {
    offer: None,
    session: Session::None,
    recording_title: None,
});

/// A recording started from the call notice.
#[derive(Clone, Debug, PartialEq)]
enum Session {
    None,
    /// Asked for; becomes `Active` once Handy is recording.
    Starting {
        title: String,
        since: Instant,
    },
    Active,
    /// The call ended and the recording was told to stop.
    Stopping,
}

/// A call the user can still choose to record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallOffer {
    /// May be empty if Teams shows none.
    pub title: String,
    /// "Ignore" was pressed: keep the menu entry, drop the icon badge.
    pub ignored: bool,
}

struct State {
    offer: Option<CallOffer>,
    session: Session,
    /// Title of the call heard during the recording in progress.
    recording_title: Option<String>,
}

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Whether a Teams call window was seen on the latest check.
pub fn call_active() -> bool {
    CALL_ACTIVE.load(Ordering::Relaxed)
}

/// The call the tray should offer to record, if any.
pub fn call_offer() -> Option<CallOffer> {
    let state = state();
    match state.session {
        Session::None => state.offer.clone(),
        _ => None,
    }
}

/// "Ignore" on the notice.
pub fn ignore_call(app: &AppHandle) {
    if let Some(offer) = state().offer.as_mut() {
        offer.ignored = true;
    }
    crate::tray::update_tray_menu(app);
}

/// Record the current call as a meeting titled after it. A recording that is
/// already running is flagged as a meeting instead of being toggled off.
pub fn start_call_recording(app: &AppHandle) {
    let title = state()
        .offer
        .as_ref()
        .map(|o| o.title.clone())
        .unwrap_or_default();
    let recording = app
        .state::<Arc<AudioRecordingManager>>()
        .inner()
        .is_recording();
    if recording {
        let pending = current_pending_meeting(app);
        if !pending.enabled || pending.name.trim().is_empty() {
            write_pending_meeting(
                app,
                PendingMeeting {
                    enabled: true,
                    name: title,
                },
            );
        }
        return;
    }
    {
        let mut state = state();
        if state.session != Session::None {
            return;
        }
        // The meeting flag is set once recording really starts: setting it now
        // would give it to a previous recording still being transcribed.
        state.session = Session::Starting {
            title,
            since: Instant::now(),
        };
    }
    log::info!("Recording the Teams call from its notice");
    crate::signal_handle::send_transcription_input(app, "transcribe", "Teams");
    crate::tray::update_tray_menu(app);
}

/// Recording could not start (no microphone, no model): offer the call again.
pub fn recording_start_failed(app: &AppHandle) {
    {
        let mut state = state();
        if !matches!(state.session, Session::Starting { .. }) {
            return;
        }
        state.session = Session::None;
    }
    crate::tray::update_tray_menu(app);
}

/// What the watcher knew about the recording that is ending.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EndedRecording {
    /// Started from the call notice: its text must not be pasted into
    /// whatever window happens to be focused when the call ends.
    pub from_notice: bool,
    /// Title of the call heard while recording.
    pub call_title: Option<String>,
}

/// Read and clear the state of the recording being stopped or cancelled.
pub fn take_ended_recording() -> EndedRecording {
    let mut state = state();
    let from_notice = matches!(state.session, Session::Active | Session::Stopping);
    if from_notice {
        state.session = Session::None;
    }
    EndedRecording {
        from_notice,
        call_title: state.recording_title.take(),
    }
}

/// Whether a call button's accessible name means the microphone is muted
/// (`Some(true)`), live (`Some(false)`), or is not recognised (`None`).
///
/// The name describes the action the button performs: "Unmute" while muted,
/// "Mute" while live.
pub fn parse_muted(name: &str) -> Option<bool> {
    let name = name.to_lowercase();
    if name.contains("unmute") || name.contains("reactivar") {
        Some(true)
    } else if name.contains("mute") || name.contains("desactivar") {
        Some(false)
    } else {
        None
    }
}

/// The meeting title in a call window's name, e.g. "Weekly | Microsoft Teams".
/// Empty when the name holds nothing but Teams' own wording.
pub fn clean_title(window_name: &str) -> String {
    const OWN_WORDS: [&str; 6] = [
        "microsoft teams",
        "vista compacta de la reunión",
        "vista compacta de reunión",
        "vista compacta",
        "meeting compact view",
        "compact view",
    ];
    let visible: String = window_name
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}')
        })
        .collect();
    let title = visible
        .split(" | ")
        .map(str::trim)
        .filter(|part| !part.is_empty() && !part.contains('@'))
        .filter(|part| !OWN_WORDS.contains(&part.to_lowercase().as_str()))
        .collect::<Vec<_>>()
        .join(" | ");
    title
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub enum CallEvent {
    Started(String),
    TitleChanged(String),
    Ended,
}

/// Turns the raw "is there a call window right now" checks into events.
#[derive(Default)]
pub struct CallTracker {
    title: Option<String>,
    absent_since: Option<Instant>,
}

impl CallTracker {
    pub fn is_active(&self) -> bool {
        self.title.is_some()
    }

    /// `call` is the title of the call seen now (may be empty), or `None`.
    pub fn observe(&mut self, call: Option<&str>, now: Instant) -> Vec<CallEvent> {
        match (call, self.title.clone()) {
            (Some(title), None) => {
                self.title = Some(title.to_string());
                self.absent_since = None;
                vec![CallEvent::Started(title.to_string())]
            }
            (Some(title), Some(current)) => {
                let was_absent = self.absent_since.take().is_some();
                if title.is_empty() || title == current {
                    return Vec::new();
                }
                self.title = Some(title.to_string());
                if was_absent && !current.is_empty() {
                    // Left one call and joined another within the grace.
                    vec![CallEvent::Ended, CallEvent::Started(title.to_string())]
                } else {
                    vec![CallEvent::TitleChanged(title.to_string())]
                }
            }
            (None, Some(_)) => {
                let since = *self.absent_since.get_or_insert(now);
                if now.duration_since(since) < CALL_END_GRACE {
                    return Vec::new();
                }
                self.title = None;
                self.absent_since = None;
                vec![CallEvent::Ended]
            }
            (None, None) => Vec::new(),
        }
    }
}

/// What the watcher must do for the notice's recording on this check.
#[derive(Debug, PartialEq)]
enum SessionStep {
    Nothing,
    /// Recording began: flag it as a meeting with this title.
    Flag(String),
    /// The call is over: stop the recording.
    Stop,
}

fn advance_session(
    session: &mut Session,
    recording: bool,
    call_over: bool,
    now: Instant,
) -> SessionStep {
    match session {
        Session::Starting { title, .. } if recording => {
            let title = std::mem::take(title);
            *session = Session::Active;
            SessionStep::Flag(title)
        }
        Session::Starting { since, .. } => {
            if now.duration_since(*since) > START_TIMEOUT {
                *session = Session::None;
            }
            SessionStep::Nothing
        }
        Session::Active | Session::Stopping if !recording => {
            *session = Session::None;
            SessionStep::Nothing
        }
        Session::Active if call_over => {
            *session = Session::Stopping;
            SessionStep::Stop
        }
        _ => SessionStep::Nothing,
    }
}

/// Start the background watcher (Windows only; a no-op elsewhere).
pub fn start(app: &tauri::AppHandle) {
    #[cfg(windows)]
    {
        let app = app.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("teams-calls".into())
            .spawn(move || watch::run(app))
        {
            log::warn!("Failed to start the Teams call watcher: {e}");
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(windows)]
mod watch {
    use super::{
        advance_session, call_offer, clean_title, parse_muted, state, CallEvent, CallOffer,
        CallTracker, Session, SessionStep, CALL_ACTIVE,
    };
    use crate::commands::meeting::{write_pending_meeting, PendingMeeting};
    use crate::managers::audio::AudioRecordingManager;
    use crate::settings::{get_settings, AudioSource};
    use crate::teams_toast::CallToast;
    use log::{debug, info, warn};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, Manager};
    use windows::core::BSTR;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, TreeScope_Children,
        TreeScope_Descendants, UIA_AutomationIdPropertyId,
    };

    const POLL_INTERVAL: Duration = Duration::from_millis(700);
    /// Between UI checks outside a recording, while Teams uses the microphone.
    const IDLE_POLL_INTERVAL: Duration = Duration::from_secs(2);
    /// Same, while it doesn't: only finds calls joined without a microphone.
    const QUIET_POLL_INTERVAL: Duration = Duration::from_secs(10);
    const TEAMS_WINDOW_CLASS: &str = "TeamsWebView";
    const MIC_BUTTON_ID: &str = "microphone-button";
    const HANGUP_BUTTON_ID: &str = "hangup-button";
    const MIC_USAGE_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\MSTeams_8wekyb3d8bbwe";

    /// What one look at the Teams windows found.
    #[derive(Default)]
    struct Probe {
        /// Accessible name of the microphone button, in a call or its lobby.
        mic_button: Option<String>,
        /// Title of the call, once actually joined.
        call: Option<String>,
    }

    struct Teams {
        automation: IUIAutomation,
    }

    impl Teams {
        fn new() -> Option<Self> {
            // SAFETY: plain COM initialisation on this dedicated thread; an
            // already-initialised apartment is fine, so the result is ignored.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let automation: IUIAutomation =
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
                Some(Self { automation })
            }
        }

        fn find_by_id(
            &self,
            window: &IUIAutomationElement,
            id: &str,
        ) -> Option<IUIAutomationElement> {
            // SAFETY: UI Automation calls on interfaces owned by this thread.
            unsafe {
                let condition = self
                    .automation
                    .CreatePropertyCondition(
                        UIA_AutomationIdPropertyId,
                        &VARIANT::from(BSTR::from(id)),
                    )
                    .ok()?;
                window.FindFirst(TreeScope_Descendants, &condition).ok()
            }
        }

        fn probe(&self) -> Probe {
            let mut found = Probe::default();
            // SAFETY: UI Automation calls on interfaces owned by this thread.
            unsafe {
                let Ok(windows) = self.automation.GetRootElement().and_then(|root| {
                    let all = self.automation.CreateTrueCondition()?;
                    root.FindAll(TreeScope_Children, &all)
                }) else {
                    return found;
                };
                for i in 0..windows.Length().unwrap_or(0) {
                    let Ok(window) = windows.GetElement(i) else {
                        continue;
                    };
                    let is_teams = window
                        .CurrentClassName()
                        .is_ok_and(|class| class.to_string() == TEAMS_WINDOW_CLASS);
                    if !is_teams {
                        continue;
                    }
                    if found.mic_button.is_none() {
                        found.mic_button = self
                            .find_by_id(&window, MIC_BUTTON_ID)
                            .and_then(|b| b.CurrentName().ok())
                            .map(|name| name.to_string());
                    }
                    if self.find_by_id(&window, HANGUP_BUTTON_ID).is_some() {
                        let name = window
                            .CurrentName()
                            .map(|n| n.to_string())
                            .unwrap_or_default();
                        found.call = Some(clean_title(&name));
                        break;
                    }
                }
            }
            found
        }
    }

    /// Whether Windows says Teams is capturing the microphone right now.
    fn teams_uses_microphone() -> bool {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(MIC_USAGE_KEY)
            .and_then(|key| key.get_value::<u64, _>("LastUsedTimeStop"))
            .is_ok_and(|stopped| stopped == 0)
    }

    pub fn run(app: AppHandle) {
        let mut teams: Option<Teams> = None;
        // Last Teams mute state applied during this recording; `None` while no
        // call is detected, so joining a call mid-recording re-aligns.
        let mut last: Option<bool> = None;
        let mut warned_unknown = false;
        let mut last_check: Option<Instant> = None;
        let mut tracker = CallTracker::default();
        let mut toast: Option<CallToast> = None;
        let mut shown_offer: Option<CallOffer> = None;

        loop {
            std::thread::sleep(POLL_INTERVAL);

            let recorder = app.state::<Arc<AudioRecordingManager>>();
            let settings = get_settings(&app);
            let recording = recorder.is_recording();
            let system_only = settings.audio_source == AudioSource::System;
            let notice = settings.teams_call_notice;
            if !recording {
                last = None;
            }

            // Kept going until the tracker settles, so that turning the notice
            // off never leaves an offer behind.
            if !recording && !system_only && !notice && !tracker.is_active() {
                CALL_ACTIVE.store(false, Ordering::Relaxed);
                advance(&app, false, true);
                continue;
            }
            let mic_in_use = teams_uses_microphone();
            let interval = if recording {
                Duration::ZERO
            } else if mic_in_use || tracker.is_active() {
                IDLE_POLL_INTERVAL
            } else {
                QUIET_POLL_INTERVAL
            };
            if last_check.is_some_and(|at| at.elapsed() < interval) {
                advance(&app, recording, false);
                continue;
            }
            last_check = Some(Instant::now());

            if teams.is_none() {
                teams = Teams::new();
            }
            let Some(teams) = teams.as_ref() else {
                continue;
            };

            let probe = teams.probe();
            let button = probe.mic_button;
            CALL_ACTIVE.store(button.is_some() || probe.call.is_some(), Ordering::Relaxed);

            // A minimised call window loses its UI tree; the microphone still
            // in use says the call goes on (an empty title changes nothing).
            let call = probe
                .call
                .or_else(|| (tracker.is_active() && mic_in_use).then(String::new));
            let mut call_over = false;
            for event in tracker.observe(call.as_deref(), Instant::now()) {
                match event {
                    CallEvent::Started(title) => {
                        info!("Teams call started");
                        state().offer = Some(CallOffer {
                            title: title.clone(),
                            ignored: false,
                        });
                        if notice && !recording {
                            toast = CallToast::show(&app, &title);
                        }
                    }
                    CallEvent::TitleChanged(title) => {
                        if let Some(offer) = state().offer.as_mut() {
                            offer.title = title;
                        }
                    }
                    CallEvent::Ended => {
                        info!("Teams call ended");
                        call_over = true;
                        state().offer = None;
                        toast = None;
                    }
                }
            }
            if !notice || recording {
                toast = None;
            }
            {
                let mut state = state();
                if !notice {
                    state.offer = None;
                }
                if recording {
                    if let Some(title) = call.as_deref().filter(|t| !t.is_empty()) {
                        // The first call heard names the recording.
                        state
                            .recording_title
                            .get_or_insert_with(|| title.to_string());
                    }
                } else {
                    state.recording_title = None;
                }
            }
            advance(&app, recording, call_over || !tracker.is_active());
            let offer = call_offer();
            if offer != shown_offer {
                crate::tray::update_tray_menu(&app);
                shown_offer = offer;
            }

            if !recording {
                continue;
            }
            if CALL_ACTIVE.load(Ordering::Relaxed)
                && system_only
                && recorder.upgrade_source_for_call()
            {
                // The mute state seen so far had no microphone to apply to.
                last = None;
            }
            if !settings.teams_mic_sync {
                last = None;
                continue;
            }

            let muted = button.and_then(|name| {
                let parsed = parse_muted(&name);
                if parsed.is_none() && !warned_unknown {
                    warned_unknown = true;
                    warn!("Unrecognised Teams microphone button name: '{name}'");
                }
                parsed
            });

            match muted {
                Some(muted) if last != Some(muted) => {
                    last = Some(muted);
                    debug!(
                        "Teams microphone is now {}",
                        if muted { "muted" } else { "live" }
                    );
                    // Fails harmlessly when the source has no microphone.
                    let _ = recorder.set_mic_enabled(!muted, "teams");
                }
                Some(_) => {}
                None => last = None,
            }
        }
    }

    /// Move the recording started from the notice along.
    fn advance(app: &AppHandle, recording: bool, call_over: bool) {
        let step = {
            let mut state = state();
            if state.session == Session::None {
                return;
            }
            advance_session(&mut state.session, recording, call_over, Instant::now())
        };
        match step {
            SessionStep::Nothing => {}
            SessionStep::Flag(title) => write_pending_meeting(
                app,
                PendingMeeting {
                    enabled: true,
                    name: title,
                },
            ),
            SessionStep::Stop => {
                info!("Teams call ended: stopping its recording");
                crate::signal_handle::send_transcription_input(app, "transcribe", "Teams");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanish_names() {
        assert_eq!(parse_muted("Reactivar audio del micrófono"), Some(true));
        assert_eq!(parse_muted("Desactivar audio del micrófono"), Some(false));
    }

    #[test]
    fn english_names() {
        assert_eq!(parse_muted("Unmute mic (Ctrl+Shift+M)"), Some(true));
        assert_eq!(parse_muted("Mute mic (Ctrl+Shift+M)"), Some(false));
    }

    #[test]
    fn unknown_name_is_not_guessed() {
        assert_eq!(parse_muted("Encender la cámara"), None);
        assert_eq!(parse_muted(""), None);
    }

    #[test]
    fn titles_from_window_names() {
        assert_eq!(
            clean_title("Weekly HM | Microsoft Teams"),
            "Weekly HM".to_string()
        );
        assert_eq!(
            clean_title("Vista compacta de la reunión | Ppto 2027 | Microsoft Teams"),
            "Ppto 2027"
        );
        assert_eq!(
            clean_title("Ventas | Red | ana@empresa.com | Microsoft Teams"),
            "Ventas | Red"
        );
        assert_eq!(clean_title("Microsoft Teams"), "");
        assert_eq!(
            clean_title("\u{200e}Uno a uno | Microsoft Teams"),
            "Uno a uno"
        );
        assert_eq!(
            clean_title(&"x".repeat(200)).chars().count(),
            MAX_TITLE_CHARS
        );
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn call_ends_only_after_the_grace() {
        let t0 = Instant::now();
        let mut tracker = CallTracker::default();
        assert_eq!(
            tracker.observe(Some("Weekly"), t0),
            vec![CallEvent::Started("Weekly".into())]
        );
        assert!(tracker.observe(None, t0 + secs(2)).is_empty());
        assert!(tracker.observe(None, t0 + secs(21)).is_empty());
        assert_eq!(tracker.observe(None, t0 + secs(22)), vec![CallEvent::Ended]);
        assert!(!tracker.is_active());
        assert!(tracker.observe(None, t0 + secs(60)).is_empty());
    }

    #[test]
    fn reconnecting_or_minimising_keeps_the_call() {
        let t0 = Instant::now();
        let mut tracker = CallTracker::default();
        tracker.observe(Some("Weekly"), t0);
        tracker.observe(None, t0 + secs(2));
        assert!(tracker.observe(Some("Weekly"), t0 + secs(15)).is_empty());
        // Minimised for a long time: seen, but without a title.
        assert!(tracker.observe(Some(""), t0 + secs(300)).is_empty());
        assert!(tracker.observe(None, t0 + secs(301)).is_empty());
        assert!(tracker.is_active());
    }

    #[test]
    fn back_to_back_calls_are_two_calls() {
        let t0 = Instant::now();
        let mut tracker = CallTracker::default();
        tracker.observe(Some("Weekly"), t0);
        tracker.observe(None, t0 + secs(2));
        assert_eq!(
            tracker.observe(Some("Ppto"), t0 + secs(8)),
            vec![CallEvent::Ended, CallEvent::Started("Ppto".into())]
        );
    }

    #[test]
    fn late_title_is_a_change_not_a_new_call() {
        let t0 = Instant::now();
        let mut tracker = CallTracker::default();
        tracker.observe(Some(""), t0);
        assert_eq!(
            tracker.observe(Some("Weekly"), t0 + secs(2)),
            vec![CallEvent::TitleChanged("Weekly".into())]
        );
    }

    #[test]
    fn notice_recording_is_flagged_then_stopped_once() {
        let t0 = Instant::now();
        let mut session = Session::Starting {
            title: "Weekly".into(),
            since: t0,
        };
        // Waiting for the previous transcription.
        assert_eq!(
            advance_session(&mut session, false, false, t0 + secs(30)),
            SessionStep::Nothing
        );
        assert_eq!(
            advance_session(&mut session, true, false, t0 + secs(31)),
            SessionStep::Flag("Weekly".into())
        );
        assert_eq!(
            advance_session(&mut session, true, true, t0 + secs(60)),
            SessionStep::Stop
        );
        assert_eq!(
            advance_session(&mut session, true, true, t0 + secs(61)),
            SessionStep::Nothing
        );
        assert_eq!(
            advance_session(&mut session, false, true, t0 + secs(62)),
            SessionStep::Nothing
        );
        assert_eq!(session, Session::None);
    }

    #[test]
    fn notice_recording_that_never_starts_is_dropped() {
        let t0 = Instant::now();
        let mut session = Session::Starting {
            title: String::new(),
            since: t0,
        };
        advance_session(&mut session, false, false, t0 + START_TIMEOUT + secs(1));
        assert_eq!(session, Session::None);
    }
}
