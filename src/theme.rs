//! Apply the active Omarchy palette without modifying the system theme.
use gtk::prelude::*;
use gtk::{gio, glib};
use std::fs;
use std::path::PathBuf;
use webkit6::WebView;
use webkit6::prelude::WebViewExt;

fn current() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| glib::home_dir().join(".local/state"))
        .join("omarchy/current")
}

pub fn css() -> String {
    let Ok(text) = fs::read_to_string(current().join("theme/colors.toml")) else {
        return String::new();
    };
    let mut variables = String::new();
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim().trim_start_matches(['\'', '"']);
        if name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            && let Some(code) = value.get(..7)
            && code.starts_with('#')
            && code[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            variables.push_str(&format!("--om-{name}:{code};"));
        }
    }
    if !variables.contains("--om-background:") {
        return String::new();
    }
    format!(":root{{{variables}}}{}", include_str!("../share/theme.css"))
}

pub fn watch(web: &WebView) {
    let Ok(monitor) = gio::File::for_path(current())
        .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
    else {
        return;
    };
    let weak = web.downgrade();
    monitor.connect_changed(move |_, _, _, _| {
        if let Some(web) = weak.upgrade() {
            let script = format!(
                "document.getElementById('desktop').textContent={}",
                serde_json::json!(css())
            );
            web.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |_| {});
        }
    });
    web.connect_destroy(move |_| {
        monitor.cancel();
    });
}

// WebKitGTK delegates expanded HTML selects to GTK. Keep the provider active
// for the full window lifetime, including when the settings page is closed.
pub fn install_controls(window: &gtk::ApplicationWindow) {
    let styles = gtk::CssProvider::new();
    styles.load_from_data(include_str!("../share/settings.css"));
    let display = WidgetExt::display(window);
    gtk::style_context_add_provider_for_display(
        &display,
        &styles,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    window.connect_destroy(move |_| {
        gtk::style_context_remove_provider_for_display(&display, &styles);
    });
}
