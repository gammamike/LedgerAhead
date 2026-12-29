//! The portal checks /proc/PID/root, which is inaccessible for the protected
//! vault process. Start a separate, core-limited requester with no vault state.
use crate::plaid;
use anyhow::{Context, Result, ensure};
use gtk::prelude::ToVariant;
use gtk::{gio, glib};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

const FLAG: &str = "--plaid-portal";
const BUS: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const OPEN: &str = "org.freedesktop.portal.OpenURI";
const ERROR: &str = "Could not open Plaid. Check your desktop portal and default browser.";

pub fn is_helper() -> bool {
    std::env::args_os().nth(1).is_some_and(|arg| arg == FLAG)
}

pub fn launch(link: &str) -> Result<()> {
    let mut child = Command::new("/proc/self/exe")
        .arg(FLAG)
        .env_clear()
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            std::env::var_os("DBUS_SESSION_BUS_ADDRESS").context(ERROR)?,
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context(ERROR)?;
    let written = child
        .stdin
        .take()
        .context(ERROR)?
        .write_all(link.as_bytes());
    let status = child.wait().context(ERROR)?;
    ensure!(written.is_ok() && status.success(), ERROR);
    Ok(())
}

pub fn run() -> Result<()> {
    let mut link = Zeroizing::new(String::new());
    io::stdin().take(4097).read_to_string(&mut link)?;
    ensure!(link.len() <= 4096, ERROR);
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let (interface, method, params) = if link.is_empty() {
        (
            "org.freedesktop.DBus.Properties",
            "Get",
            (OPEN, "version").to_variant(),
        )
    } else {
        let url = plaid::hosted_url(&link)?;
        let options = HashMap::<String, glib::Variant>::new();
        (OPEN, "OpenURI", ("", url.as_str(), options).to_variant())
    };
    bus.call_sync(
        Some(BUS),
        OBJECT,
        interface,
        method,
        Some(&params),
        None,
        gio::DBusCallFlags::NONE,
        10000,
        gio::Cancellable::NONE,
    )?;
    Ok(())
}
