//! Opens a session in Merlin through its URL scheme, passing only the
//! protocol and the address (Merlin asks for the user and password itself),
//! like the macOS app's `MerlinLauncher`:
//!
//!     merlin://ssh/172.31.31.162
//!     merlin://telnet/172.31.31.162
//!     merlin://rdp/172.31.31.162
//!
//! An app that opens these links says so in its .desktop file
//! (`MimeType=x-scheme-handler/merlin;`): that is how Merlin is found,
//! however it was installed. A Merlin without it is reported as not
//! handling links.

use gtk::gio;
use gtk::prelude::*;

use crate::config;
use crate::terminal::Remote;

const GROUP: &str = "integrations";
const KEY: &str = "merlin";

/// Preferenze → Integrazioni → Merlin; off until the user turns it on.
pub fn enabled() -> bool {
    config::get(GROUP, KEY).as_deref() == Some("true")
}

pub fn set_enabled(on: bool) {
    config::set(GROUP, KEY, if on { "true" } else { "false" });
}

/// The app that opens `merlin://` links.
fn handler() -> Option<gio::AppInfo> {
    gio::AppInfo::default_for_uri_scheme("merlin")
}

/// A Merlin is installed, whether or not it opens links.
fn is_installed() -> bool {
    gio::AppInfo::all().iter().any(|app| {
        let id = app.id().unwrap_or_default().to_lowercase();
        is_merlin(&app.name(), &id)
    })
}

/// By its name or the macOS app's identifier (not any name with "merlin" in
/// it: there are others, such as editors' helpers).
fn is_merlin(name: &str, id: &str) -> bool {
    name.trim().eq_ignore_ascii_case("merlin")
        || id == "merlin.desktop"
        || id == "eu.raapp.imeterminal.desktop"
}

/// Why a device cannot be opened in Merlin, if it cannot.
pub fn unavailable_reason() -> Option<&'static str> {
    if handler().is_some() {
        None
    } else if is_installed() {
        Some("Merlin è installato ma non gestisce i collegamenti merlin://. Serve una versione di Merlin che li supporti.")
    } else {
        Some("Merlin non installato.")
    }
}

fn url(kind: Remote, ip: &str) -> String {
    let scheme = match kind {
        Remote::Ssh => "ssh",
        Remote::Telnet => "telnet",
        Remote::Rdp => "rdp",
    };
    format!("merlin://{scheme}/{ip}")
}

pub fn open(kind: Remote, ip: &str, context: Option<&gio::AppLaunchContext>) -> Result<(), String> {
    let Some(app) = handler() else {
        return Err(unavailable_reason().unwrap_or("Merlin non installato.").into());
    };
    let url = url(kind, ip);
    crate::debug_log(&format!("merlin: {url}"));
    app.launch_uris(&[&url], context)
        .map_err(|e| format!("Impossibile aprire Merlin: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert_eq!(url(Remote::Ssh, "10.0.0.1"), "merlin://ssh/10.0.0.1");
        assert_eq!(url(Remote::Telnet, "10.0.0.1"), "merlin://telnet/10.0.0.1");
        assert_eq!(url(Remote::Rdp, "10.0.0.1"), "merlin://rdp/10.0.0.1");
    }

    #[test]
    fn tells_merlin_apart() {
        assert!(is_merlin("Merlin", "org.example.app.desktop"));
        assert!(is_merlin("Terminale", "eu.raapp.imeterminal.desktop"));
        assert!(!is_merlin("OCaml Merlin", "ocamlmerlin.desktop"));
    }
}
