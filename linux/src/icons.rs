//! The app's own symbolic icons (`scripts/make-symbols.py` draws them), one
//! for each symbol of the macOS app. None is taken from the desktop's icon
//! theme: many (Tango, on Xfce) lack the names GNOME's has, and the buttons
//! would be left with a "missing image" sign.

use gtk::{gdk, glib};

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$((
            concat!("netscout-", $name, "-symbolic.svg"),
            include_str!(concat!("../data/icons/symbolic/netscout-", $name, "-symbolic.svg")),
        )),*]
    };
}

const ICONS: &[(&str, &str)] = icons![
    "archivebox",
    "arrow-down-circle-fill",
    "cable",
    "camera",
    "check-circle",
    "check-circle-fill",
    "circle-dashed",
    "compare",
    "desktop",
    "drives",
    "export",
    "external-link",
    "gamepad",
    "gear",
    "globe",
    "grid",
    "handset",
    "import",
    "info-circle",
    "keyboard",
    "laptop",
    "lightbulb",
    "menu",
    "pencil",
    "pencil-circle-fill",
    "pencil-slash",
    "phone",
    "play",
    "plus-circle-fill",
    "power",
    "power-circle",
    "power-circle-fill",
    "printer",
    "puzzle",
    "question-circle",
    "radiowaves",
    "refresh",
    "reset",
    "router",
    "scope",
    "search",
    "sensor",
    "server",
    "sidebar-left",
    "sidebar-right",
    "speaker",
    "stop",
    "swap",
    "switch",
    "table",
    "tablet",
    "tag",
    "tag-fill",
    "terminal",
    "tv",
    "video",
    "warning-fill",
    "wifi",
];

/// The one libadwaita's own widgets (the text rows) take from the theme.
const LIBADWAITA: (&str, &str) = (
    "document-edit-symbolic.svg",
    include_str!("../data/icons/symbolic/netscout-pencil-symbolic.svg"),
);

/// Put the icons where GTK finds them: written to the cache folder, as there
/// is no resource bundle.
pub fn install(display: &gdk::Display) {
    // In the folders of hicolor, the theme every other falls back on: a file
    // outside a theme is shown, but not in the text's colour.
    let root = glib::user_cache_dir().join("netscout").join("icons");
    let dir = root.join("hicolor/symbolic/apps");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("netscout: no icons, {}: {e}", dir.display());
        return;
    }
    for (name, svg) in ICONS.iter().chain([&LIBADWAITA]) {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(svg) {
            let _ = std::fs::write(&path, svg);
        }
    }
    gtk::IconTheme::for_display(display).add_search_path(&root);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sources(dir: &Path, out: &mut String) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.file_name().is_some_and(|n| n != "icons.rs") {
                out.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
    }

    /// Every icon named in the sources is one of ours, whatever the theme.
    #[test]
    fn no_icon_from_the_theme() {
        let mut text = String::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut text);
        let used: Vec<&str> = text.split('"').filter(|s| s.ends_with("-symbolic")).collect();
        assert!(used.len() > 40);
        for name in used {
            assert!(
                ICONS.iter().any(|(file, _)| file.strip_suffix(".svg") == Some(name)),
                "{name} is not in ICONS"
            );
        }
    }
}
