//! The native lock screen owns the authenticated session. Old renderers lose
//! access immediately, even if their in-flight request finishes later.
use crate::{
    backend::Backend,
    credentials,
    vault::{self, Vault},
    webview,
};
use anyhow::{Context, Result, ensure};
use gtk::prelude::*;
use gtk::{Align, ApplicationWindow, Button, Label, Orientation, PasswordEntry, gdk, gio, glib};
use serde_json::{Value, json};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use zeroize::Zeroizing;

pub struct Session {
    pub window: glib::WeakRef<ApplicationWindow>,
    pub generation: Cell<u64>,
    backend: Cell<Option<Backend>>,
    busy: Cell<bool>,
    dir: PathBuf,
    timer: Cell<Option<glib::SourceId>>,
    subscriptions: Cell<Vec<gio::SignalSubscription>>,
    minutes: Cell<u32>,
}

impl Session {
    pub fn attach(window: &ApplicationWindow, dir: PathBuf) -> Rc<Self> {
        crate::theme::install_controls(window);
        let session = Rc::new(Self {
            window: window.downgrade(),
            dir,
            generation: Cell::new(0),
            backend: Cell::new(None),
            busy: Cell::new(false),
            timer: Cell::new(None),
            subscriptions: Cell::new(Vec::new()),
            minutes: Cell::new(15),
        });
        let action = gio::SimpleAction::new("lock", None);
        let weak = Rc::downgrade(&session);
        action.connect_activate(move |_, _| {
            if let Some(owner) = weak.upgrade() {
                owner.lock();
            }
        });
        window.add_action(&action);
        // Keep the session alive for the lifetime of the main window.
        let owner = Rc::clone(&session);
        window.connect_destroy(move |_| owner.invalidate());
        session.track_activity(window);
        let weak = Rc::downgrade(&session);
        window.connect_close_request(move |_| {
            if let Some(owner) = weak.upgrade() {
                owner.invalidate();
            }
            glib::Propagation::Proceed
        });
        session.watch_lock();
        session
    }

    pub fn track_activity(self: &Rc<Self>, window: &impl IsA<gtk::Widget>) {
        let keys = gtk::EventControllerLegacy::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_event(move |_, event| {
            let Some(owner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if let Some(key) = event.downcast_ref::<gdk::KeyEvent>()
                && key.event_type() == gdk::EventType::KeyPress
                && key.keyval().to_lower() == gdk::Key::l
                && key
                    .modifier_state()
                    .contains(gdk::ModifierType::CONTROL_MASK)
            {
                owner.lock();
                return glib::Propagation::Stop;
            }
            if matches!(
                event.event_type(),
                gdk::EventType::KeyPress
                    | gdk::EventType::ButtonPress
                    | gdk::EventType::TouchBegin
                    | gdk::EventType::Scroll
                    | gdk::EventType::MotionNotify
            ) {
                owner.reset_idle();
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
    }

    fn reset_idle(self: &Rc<Self>) {
        if self
            .window
            .upgrade()
            .is_some_and(|w| w.child().is_some_and(|child| child.is::<gtk::Stack>()))
        {
            self.arm(Duration::from_secs(u64::from(self.minutes.get()) * 60));
        }
    }

    fn watch_lock(self: &Rc<Self>) {
        let mut subscriptions = vec![];
        for (bus, sender, interface, signal) in [
            (
                gio::BusType::System,
                "org.freedesktop.login1",
                "org.freedesktop.login1.Session",
                "Lock",
            ),
            (
                gio::BusType::System,
                "org.freedesktop.login1",
                "org.freedesktop.login1.Manager",
                "PrepareForSleep",
            ),
            (
                gio::BusType::Session,
                "org.freedesktop.ScreenSaver",
                "org.freedesktop.ScreenSaver",
                "ActiveChanged",
            ),
        ] {
            let Ok(bus) = gio::bus_get_sync(bus, gio::Cancellable::NONE) else {
                continue;
            };
            let weak = Rc::downgrade(self);
            subscriptions.push(bus.subscribe_to_signal(
                Some(sender),
                Some(interface),
                Some(signal),
                None,
                None,
                gio::DBusSignalFlags::NONE,
                move |event| {
                    if (signal == "Lock" || event.parameters.get::<(bool,)>() == Some((true,)))
                        && let Some(owner) = weak.upgrade()
                    {
                        owner.lock();
                    }
                },
            ));
        }
        self.subscriptions.set(subscriptions);
    }

    pub fn arm(self: &Rc<Self>, duration: Duration) {
        if let Some(id) = self.timer.take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        self.timer
            .set(Some(glib::timeout_add_local_once(duration, move || {
                if let Some(owner) = weak.upgrade() {
                    owner.timer.take();
                    owner.lock();
                }
            })));
    }

    fn invalidate(&self) {
        self.generation.set(self.generation.get() + 1);
        self.backend.take();
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    pub fn lock(self: &Rc<Self>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        self.invalidate();
        for dialog in gtk::Window::list_toplevels()
            .iter()
            .filter_map(|w| w.downcast_ref::<gtk::Window>())
        {
            if dialog.transient_for().as_ref() == Some(window.upcast_ref()) {
                dialog.close();
            }
        }
        if let Some(stack) = window.child().and_downcast::<gtk::Stack>()
            && let Some(web) = stack
                .child_by_name("dashboard")
                .and_downcast::<webkit6::WebView>()
        {
            use webkit6::prelude::WebViewExt;
            web.terminate_web_process();
        }
        match Vault::needs_setup(&self.dir) {
            Ok(setup) => self.show_gate(&window, setup),
            Err(e) => window.set_child(Some(&Label::new(Some(&format!(
                "Could not open the vault. {e}"
            ))))),
        }
    }

    fn show_gate(self: &Rc<Self>, window: &ApplicationWindow, setup: bool) {
        let form = gtk::Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(14)
            .halign(Align::Center)
            .valign(Align::Center)
            .margin_start(24)
            .margin_end(24)
            .build();
        let title = Label::new(Some("LedgerAhead"));
        title.add_css_class("title-1");
        form.append(&title);
        let message = if setup {
            "Create a separate LedgerAhead passphrase with at least 14 characters. Keep it in your password manager. You need both this passphrase and your desktop keyring to reopen your data. There is no reset."
        } else {
            "Enter your LedgerAhead passphrase to unlock your accounts."
        };
        let detail = Label::builder()
            .label(message)
            .wrap(true)
            .max_width_chars(48)
            .xalign(0.0)
            .build();
        form.append(&detail);
        let entry = PasswordEntry::builder()
            .enable_undo(false)
            .placeholder_text("LedgerAhead passphrase")
            .build();
        let confirm = PasswordEntry::builder()
            .enable_undo(false)
            .placeholder_text("Confirm passphrase")
            .visible(setup)
            .build();
        form.append(&entry);
        form.append(&confirm);
        let reminder = Label::builder()
            .label("Never use your bank password. Avoid copying secrets into clipboard history.")
            .wrap(true)
            .max_width_chars(48)
            .xalign(0.0)
            .build();
        reminder.add_css_class("dim-label");
        form.append(&reminder);
        let submit = Button::with_label(if setup { "Create vault" } else { "Unlock" });
        submit.add_css_class("suggested-action");
        form.append(&submit);
        let error = Label::builder().wrap(true).max_width_chars(48).build();
        error.add_css_class("error");
        form.append(&error);
        let weak = Rc::downgrade(self);
        let generation = self.generation.get();
        let next = confirm.clone();
        let button = submit.downgrade();
        entry.connect_activate(move |_| {
            if setup {
                next.grab_focus();
            } else if let Some(button) = button.upgrade() {
                button.emit_clicked();
            }
        });
        let button = submit.downgrade();
        confirm.connect_activate(move |_| {
            if let Some(button) = button.upgrade() {
                button.emit_clicked()
            }
        });
        let first = entry.clone();
        submit.connect_clicked(move |submit| {
            let Some(owner) = weak.upgrade() else { return };
            if owner.generation.get() != generation {
                return;
            }
            if owner.busy.get() {
                error.set_text("Wait for the previous operation to finish.");
                return;
            }
            let pass = Zeroizing::new(first.text().as_bytes().to_vec());
            let matches = !setup || confirm.text().as_bytes() == pass.as_slice();
            first.set_text("");
            confirm.set_text("");
            if !matches {
                error.set_text("The passphrases did not match.");
                first.grab_focus();
                return;
            }
            if pass.is_empty() {
                error.set_text("Enter a passphrase.");
                return;
            }
            owner.busy.set(true);
            submit.set_sensitive(false);
            let submit = submit.clone();
            let error = error.clone();
            error.set_text("Opening vault…");
            let dir = owner.dir.clone();
            glib::spawn_future_local(async move {
                let result = gio::spawn_blocking(move || Backend::unlock(dir, &pass, setup)).await;
                owner.busy.set(false);
                if owner.generation.get() != generation {
                    return;
                }
                submit.set_sensitive(true);
                match result {
                    Ok(Ok(backend)) => owner.enter(backend),
                    Ok(Err(e)) => error.set_text(&e.to_string()),
                    Err(_) => error.set_text("Unable to open the vault."),
                }
            });
        });
        window.set_child(Some(&form));
        entry.grab_focus();
    }

    pub fn enter(self: &Rc<Self>, backend: Backend) {
        if let Some(window) = self.window.upgrade() {
            self.generation.set(self.generation.get() + 1);
            self.backend.set(Some(backend));
            self.minutes.set(vault::lock_minutes(&self.dir));
            let stack = gtk::Stack::new();
            stack.add_named(&webview(self), Some("dashboard"));
            window.set_child(Some(&stack));
            self.reset_idle();
        }
    }

    pub async fn request(self: &Rc<Self>, request: Value) -> Result<Value> {
        let generation = self.generation.get();
        let mut backend = self
            .backend
            .take()
            .context("LedgerAhead is locked or busy.")?;
        self.busy.set(true);
        let result = async {
            let change = if request["action"] == "settings" {
                let (env, ready, can_remove) = match backend.settings() {
                    Ok(settings) => settings,
                    Err(error) => {
                        self.backend.set(Some(backend));
                        return Err(error);
                    }
                };
                let window = self.window.upgrade().context("Closed")?;
                let change =
                    credentials::prompt(&window, &env, ready, can_remove, self.minutes.get()).await;
                ensure!(self.generation.get() == generation, "Locked");
                change
            } else {
                None
            };
            let selected = change.as_ref().map(|(_, minutes)| *minutes);
            let dir = self.dir.clone();
            let previous = self.minutes.get();
            let (backend, result) = gio::spawn_blocking(move || {
                let result = if let Some((change, minutes)) = change {
                    backend.configure(change).and_then(|view| {
                        if minutes != previous {
                            vault::save_lock_minutes(&dir, minutes)?;
                        }
                        Ok(view)
                    })
                } else if request["action"] == "settings" {
                    backend.handle(&json!({"action":"get"}))
                } else {
                    backend.handle(&request)
                };
                (backend, result)
            })
            .await
            .map_err(|_| anyhow::anyhow!("The account worker stopped."))?;
            if self.generation.get() == generation {
                self.backend.set(Some(backend));
                if result.is_ok()
                    && let Some(minutes) = selected
                {
                    self.minutes.set(minutes);
                    self.reset_idle();
                }
            }
            result
        }
        .await;
        self.busy.set(false);
        result
    }
}
