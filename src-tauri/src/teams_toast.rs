//! Windows notification offering to record a Teams call.
//!
//! Handy is not a packaged app, so it registers its own app id under HKCU for
//! Windows to accept its notifications. Clicks are handled in-process, which
//! needs no COM activator because Handy is running whenever one is shown.

use std::path::Path;

use log::{info, warn};
use tauri::{AppHandle, Manager};
use windows::core::{IInspectable, Interface, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
};

use crate::managers::teams;
use crate::tray_i18n::{get_tray_translations, TrayStrings};

const APP_ID: &str = "com.pais.handy.meetings";
const RECORD: &str = "record";
const IGNORE: &str = "ignore";

/// A notice on screen; it is withdrawn when dropped.
pub struct CallToast(ToastNotification);

impl CallToast {
    pub fn show(app: &AppHandle, title: &str) -> Option<Self> {
        match show(app, title) {
            Ok(toast) => {
                info!("Teams call notice shown");
                Some(Self(toast))
            }
            Err(e) => {
                // The tray still offers the call.
                warn!("Could not show the Teams call notice: {e}");
                None
            }
        }
    }
}

impl Drop for CallToast {
    fn drop(&mut self) {
        if let Ok(notifier) =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))
        {
            let _ = notifier.Hide(&self.0);
        }
    }
}

fn register_app_id(icon: Option<&Path>) -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(format!("Software\\Classes\\AppUserModelId\\{APP_ID}"))?;
    key.set_value("DisplayName", &"Handy")?;
    if let Some(icon) = icon {
        // Windows doesn't read the \\?\ form Tauri may return.
        let icon = icon.to_string_lossy().replace(r"\\?\", "");
        key.set_value("IconUri", &icon)?;
    }
    Ok(())
}

/// The app's strings, with English for keys its language lacks.
pub fn strings(app: &AppHandle) -> (String, String, String) {
    let pick = |s: &TrayStrings| {
        (
            s.call_detected.clone(),
            s.record_call.clone(),
            s.ignore_call.clone(),
        )
    };
    let language = crate::settings::get_settings(app).app_language;
    let own = pick(&get_tray_translations(Some(language)));
    if own.0.is_empty() || own.1.is_empty() || own.2.is_empty() {
        pick(&get_tray_translations(Some("en".to_string())))
    } else {
        own
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn show(app: &AppHandle, title: &str) -> windows::core::Result<ToastNotification> {
    let icon = app
        .path()
        .resolve(
            "resources/handy.png",
            tauri::path::BaseDirectory::Resource,
        )
        .ok();
    if let Err(e) = register_app_id(icon.as_deref()) {
        warn!("Could not register Handy for notifications: {e}");
    }

    let (heading, record, ignore) = strings(app);
    let xml = format!(
        r#"<toast launch="{RECORD}" duration="long"><visual><binding template="ToastGeneric"><text>{heading}</text><text>{title}</text></binding></visual><actions><action content="{record}" arguments="{RECORD}"/><action content="{ignore}" arguments="{IGNORE}"/></actions></toast>"#,
        heading = escape(&heading),
        title = escape(title),
        record = escape(&record),
        ignore = escape(&ignore),
    );
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;

    let app = app.clone();
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, args| {
            let action = args
                .ok()?
                .cast::<ToastActivatedEventArgs>()?
                .Arguments()?
                .to_string();
            if action == IGNORE {
                teams::ignore_call(&app);
            } else {
                teams::start_call_recording(&app);
            }
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)?;
    Ok(toast)
}
