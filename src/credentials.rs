//! Native Plaid settings. Only Rust handles developer credentials.
use crate::vault::LOCK_MINUTES;
use gtk::gio::GioFuture;
use gtk::prelude::*;
use gtk::{
    AlertDialog, Align, ApplicationWindow, Box, Button, DropDown, Label, Orientation,
    PasswordEntry, ScrolledWindow, Stack, glib,
};
use std::cell::Cell;
use std::rc::Rc;
use zeroize::Zeroizing;

/// A change the user approved in the native window.
pub enum Change {
    /// Open a workspace without changing its credentials.
    Switch(String),
    /// Store a complete pair for the selected workspace.
    Save {
        env: String,
        client_id: Zeroizing<String>,
        secret: Zeroizing<String>,
    },
    /// Forget credentials in the current workspace only.
    Remove,
}

fn label(text: &str) -> Label {
    Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .max_width_chars(54)
        .build()
}

fn field(form: &Box, name: &str) -> PasswordEntry {
    let entry = PasswordEntry::builder().enable_undo(false).build();
    let title = label(name);
    title.set_mnemonic_widget(Some(&entry));
    form.append(&title);
    form.append(&entry);
    entry
}

/// Ask for a workspace change, returning `None` on cancellation.
pub async fn prompt(
    parent: &ApplicationWindow,
    env: &str,
    ready: bool,
    can_remove: bool,
    minutes: u32,
) -> Option<(Change, u32)> {
    let form = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .margin_top(20)
        .margin_bottom(20)
        .margin_start(20)
        .margin_end(20)
        .build();
    let stack = parent.child().and_downcast::<Stack>()?;
    form.set_halign(Align::Center);
    form.set_valign(Align::Center);
    let heading = label("Settings");
    heading.add_css_class("title-1");
    form.append(&heading);
    let panel = ScrolledWindow::builder().child(&form).build();
    panel.add_css_class("ledger-settings");
    stack.add_named(&panel, Some("settings"));
    let choices = LOCK_MINUTES.map(|n| format!("{n} minute{}", if n == 1 { "" } else { "s" }));
    let timeout = DropDown::from_strings(&choices.each_ref().map(String::as_str));
    timeout.set_selected(LOCK_MINUTES.iter().position(|&n| n == minutes).unwrap() as u32);
    let title = label("Auto-lock after inactivity · All workspaces");
    title.set_mnemonic_widget(Some(&timeout));
    form.append(&title);
    form.append(&timeout);
    form.append(&label("Plaid workspace"));
    let workspace = DropDown::from_strings(&["Sandbox · Test banks", "Production · Live banks"]);
    let current = u32::from(env == "production");
    workspace.set_selected(current);
    form.append(&workspace);
    form.append(&label(
        "Each workspace has separate accounts. Production requires approved Plaid access.",
    ));
    form.append(&label("Use only Plaid developer credentials. Never enter a bank password here. Type both values directly or use password manager auto-type. Omarchy saves ordinary copies in clipboard history."));
    let client_id = field(&form, "Client ID");
    let secret = field(&form, "Secret");
    form.append(&label(
        "Leave both fields blank to keep the selected workspace’s credentials.",
    ));
    let error = label("Enter both values or leave both blank.");
    error.add_css_class("error");
    error.set_visible(false);
    form.append(&error);

    let actions = Box::new(Orientation::Horizontal, 10);
    actions.set_halign(Align::End);
    form.append(&actions);
    let change = Rc::new(Cell::new(None));
    if ready && can_remove {
        let remove = Button::with_label("Remove credentials…");
        remove.add_css_class("destructive-action");
        actions.append(&remove);
        workspace.connect_selected_notify(glib::clone!(
            #[weak]
            remove,
            move |workspace| {
                remove.set_sensitive(workspace.selected() == current);
            }
        ));
        remove.connect_clicked(glib::clone!(
            #[weak]
            stack,
            #[strong]
            change,
            move |_| {
                change.set(Some(Change::Remove));
                stack.set_visible_child_name("dashboard");
            }
        ));
    } else if ready {
        form.append(&label("Finish or dismiss pending connections and disconnect banks before removing credentials."));
    }
    let cancel = Button::with_label("Cancel");
    actions.append(&cancel);
    cancel.connect_clicked(glib::clone!(
        #[weak]
        stack,
        move |_| stack.set_visible_child_name("dashboard")
    ));
    let save = Button::with_label("Save");
    save.add_css_class("suggested-action");
    actions.append(&save);
    save.connect_clicked(glib::clone!(
        #[weak]
        stack,
        #[strong]
        client_id,
        #[strong]
        secret,
        #[strong]
        change,
        move |_| {
            let env = if workspace.selected() == 1 {
                "production"
            } else {
                "sandbox"
            }
            .to_owned();
            let client_id = Zeroizing::new(client_id.text().trim().to_owned());
            let secret = Zeroizing::new(secret.text().trim().to_owned());
            let action = match (client_id.is_empty(), secret.is_empty()) {
                (true, true) => Change::Switch(env),
                (false, false) => Change::Save {
                    env,
                    client_id,
                    secret,
                },
                _ => {
                    error.set_visible(true);
                    return;
                }
            };
            change.set(Some(action));
            stack.set_visible_child_name("dashboard");
        }
    ));

    stack.set_visible_child_name("settings");
    timeout.grab_focus();
    GioFuture::new(&panel, move |panel, _, done| {
        let done = Cell::new(Some(done));
        panel.connect_unmap(move |_| {
            client_id.set_text("");
            secret.set_text("");
            if let Some(done) = done.take() {
                done.resolve(());
            }
        });
    })
    .await;
    stack.remove(&panel);
    let action = change.take()?;
    if matches!(action, Change::Remove) {
        let confirmation = AlertDialog::builder()
            .message(format!("Remove saved Plaid credentials from {env}?"))
            .detail("Your manual entries and the other workspace will stay unchanged.")
            .buttons(["Cancel", "Remove"])
            .default_button(0)
            .cancel_button(0)
            .build();
        if confirmation.choose_future(Some(parent)).await != Ok(1) {
            return None;
        }
    }
    let selected = if matches!(action, Change::Remove) {
        minutes
    } else {
        LOCK_MINUTES[timeout.selected() as usize]
    };
    Some((action, selected))
}
