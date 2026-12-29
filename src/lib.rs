//! LedgerAhead desktop host. The embedded page has no network access.
mod backend;
mod credentials;
mod plaid;
mod portal;
mod session;
mod theme;
mod vault;

use gtk::prelude::*;
use gtk::{Application, ApplicationWindow, glib};
use serde_json::{Value, json};
use session::Session;
use std::rc::Rc;
use uuid::Uuid;
use webkit6::prelude::{PolicyDecisionExt, WebViewExt};
use webkit6::{
    NavigationPolicyDecision, NetworkSession, UserContentManager, WebView, javascriptcore,
};
use zeroize::Zeroizing;

const ORIGIN: &str = "https://ledgerahead.invalid/";

fn page() -> String {
    let nonce = Uuid::new_v4().simple().to_string();
    let model = include_str!("../public/model.js").replace("export function ", "function ");
    let (_, app) = include_str!("../public/app.js")
        .split_once("from \"./model.js\";")
        .expect("dashboard imports its data model");
    let styles = include_str!("../public/style.css");
    let script = format!(
        r#"<script type="module" nonce="{nonce}">
    window.ledgerahead = async request => JSON.parse(await window.webkit.messageHandlers.accounts.postMessage(JSON.stringify(request)));
    {model}
    {app}
    </script>"#
    );
    let policy = format!(
        r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
    <style>{styles}</style><style id="desktop">{}</style>"#,
        theme::css()
    );
    include_str!("../public/index.html")
        .replace(r#"<link rel="stylesheet" href="/style.css" />"#, &policy)
        .replace(r#"<script type="module" src="/app.js"></script>"#, &script)
}

fn webview(session: &Rc<Session>) -> WebView {
    let manager = UserContentManager::new();
    let generation = session.generation.get();
    let owner = Rc::downgrade(session);
    manager.connect_script_message_with_reply_received(Some("accounts"), move |_, msg, reply| {
        let Some(context) = msg.context() else {
            return false;
        };
        let Some(session) = owner.upgrade() else {
            return false;
        };
        if generation != session.generation.get() {
            return false;
        }
        let Some(window) = session.window.upgrade() else {
            return false;
        };
        let Some(app) = window.application() else {
            return false;
        };
        let guard = app.hold();
        let request = Zeroizing::new(msg.to_str().to_string());
        let reply = reply.clone();
        glib::spawn_future_local(async move {
            let _guard = guard;
            if generation != session.generation.get() {
                return;
            }
            let response = match serde_json::from_str::<Value>(&request) {
                Ok(data) if data["action"] == "lock" => {
                    session.lock();
                    return;
                }
                Ok(data) => session
                    .request(data)
                    .await
                    .unwrap_or_else(|e| json!({"error":e.to_string()})),
                Err(_) => json!({"error":"Invalid dashboard request."}),
            };
            if generation == session.generation.get() {
                let encoded = Zeroizing::new(response.to_string());
                reply.return_value(&javascriptcore::Value::new_string(
                    &context,
                    Some(encoded.as_str()),
                ));
            }
        });
        true
    });
    assert!(manager.register_script_message_handler_with_reply("accounts", None));
    let web = WebView::builder()
        .network_session(&NetworkSession::new_ephemeral())
        .user_content_manager(&manager)
        .build();
    web.add_css_class("ledger-dashboard");
    web.connect_decide_policy(|_, decision, _| {
        if let Some(nav) = decision.downcast_ref::<NavigationPolicyDecision>() {
            let uri = nav
                .navigation_action()
                .and_then(|a| a.request())
                .and_then(|r| r.uri());
            if uri.as_deref() != Some(ORIGIN) {
                decision.ignore();
                return true;
            }
        }
        false
    });
    let weak = Rc::downgrade(session);
    web.connect_web_process_terminated(move |_, _| {
        if let Some(session) = weak.upgrade()
            && session.generation.get() == generation
        {
            session.lock();
        }
    });
    theme::watch(&web);
    web.load_html(&page(), Some(ORIGIN));
    web
}

fn activate(app: &Application) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let window = ApplicationWindow::builder()
        .application(app)
        .title("LedgerAhead")
        .default_width(1220)
        .default_height(880)
        .build();
    let session = Session::attach(&window, glib::user_data_dir().join("cleardue"));
    session.lock();
    window.present();
}

fn harden() -> std::io::Result<()> {
    use rustix::process::{self, DumpableBehavior, Resource, Rlimit};
    process::setrlimit(
        Resource::Core,
        Rlimit {
            current: Some(0),
            maximum: Some(0),
        },
    )?;
    if !portal::is_helper() {
        process::set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    }
    Ok(())
}

/// Start the protected native application or the isolated portal requester.
pub fn run() -> glib::ExitCode {
    use std::os::unix::process::CommandExt;
    use std::{env, process::Command};
    if harden().is_err() {
        eprintln!("LedgerAhead could not disable crash dumps.");
        return glib::ExitCode::FAILURE;
    }
    // Replace an inherited environment before GTK starts any processes.
    if ["PLAID_SECRET", "PLAID_CLIENT_ID"]
        .iter()
        .any(|key| env::var_os(key).is_some())
    {
        let _ = Command::new("/proc/self/exe")
            .arg0("ledgerahead")
            .args(env::args_os().skip(1))
            .env_remove("PLAID_SECRET")
            .env_remove("PLAID_CLIENT_ID")
            .exec();
        eprintln!("LedgerAhead could not start with a clean environment.");
        return glib::ExitCode::FAILURE;
    }
    if portal::is_helper() {
        return if portal::run().is_ok() {
            glib::ExitCode::SUCCESS
        } else {
            glib::ExitCode::FAILURE
        };
    }
    glib::set_application_name("LedgerAhead");
    let app = Application::builder()
        .application_id("io.cleardue.Desktop")
        .build();
    app.connect_activate(activate);
    app.set_accels_for_action("window.close", &["<Control>w", "<Control>q"]);
    app.run()
}

#[cfg(feature = "desktop-test")]
pub mod desktop_test;
