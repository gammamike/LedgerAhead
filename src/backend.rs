//! One owner for account updates. Only a projection of the vault reaches WebKit.
use crate::credentials::Change;
use crate::plaid;
use crate::vault::{self, Vault};
use anyhow::{Context, Result, ensure};

use jiff::civil::Date;
use zeroize::{Zeroize, Zeroizing};

use serde_json::{Value, json};
use std::path::PathBuf;

use uuid::Uuid;

pub struct Backend {
    vault: Vault,
}

fn new_state() -> Value {
    json!({"user":Uuid::new_v4().to_string(),"cards":[],"banks":[],"income":[],"items":[],"manualExpenses":[],"overrides":{}})
}

fn ready(s: &Value) -> bool {
    ["clientId", "secret"]
        .iter()
        .all(|key| s[key].as_str().is_some_and(|v| !v.is_empty()))
}
fn can_remove(s: &Value) -> bool {
    s["items"].as_array().is_some_and(Vec::is_empty)
        && s["link"].is_null()
        && s["pendingDisconnect"].is_null()
}

struct State(Value);
impl std::ops::Deref for State {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.0
    }
}
impl std::ops::DerefMut for State {
    fn deref_mut(&mut self) -> &mut Value {
        &mut self.0
    }
}
impl Drop for State {
    fn drop(&mut self) {
        fn erase(v: &mut Value) {
            match v {
                Value::String(text) => text.zeroize(),
                Value::Array(rows) => rows.iter_mut().for_each(erase),
                Value::Object(fields) => fields.values_mut().for_each(erase),
                _ => {}
            }
        }
        erase(&mut self.0);
    }
}

fn open_login(state: &Value) -> Result<()> {
    ensure!(
        state["pendingDisconnect"].is_null() || state["link"]["id"] != state["pendingDisconnect"],
        "Finish the pending disconnect first."
    );
    let link = plaid::hosted_url(
        state["link"]["url"]
            .as_str()
            .context("Start a bank connection first.")?,
    )?;
    crate::portal::launch(link.as_str())?;
    Ok(())
}

impl Backend {
    #[cfg(test)]
    pub fn isolated(dir: &std::path::Path) -> Self {
        Self {
            vault: Vault::isolated(dir),
        }
    }
    pub fn unlock(dir: PathBuf, passphrase: &[u8], setup: bool) -> Result<Self> {
        let environment = Vault::selected_environment(&dir)?.unwrap_or_else(|| "sandbox".into());
        let vault = Vault::unlock(dir, &environment, passphrase, setup)?;
        let _verified = read(&vault)?;
        Ok(Self { vault })
    }

    pub fn settings(&mut self) -> Result<(String, bool, bool)> {
        let state = read(&self.vault)?;
        Ok((self.vault.env.clone(), ready(&state), can_remove(&state)))
    }

    pub fn configure(&mut self, change: Change) -> Result<Value> {
        let environment = match &change {
            Change::Switch(env) | Change::Save { env, .. } => env,
            Change::Remove => &self.vault.env,
        };
        let next = self.vault.workspace(environment)?;
        let mut state = read(&next)?;
        match change {
            Change::Switch(_) => {}
            Change::Save {
                client_id, secret, ..
            } => {
                let id = client_id.trim();
                let key = secret.trim();
                ensure!(
                    [id, key].into_iter().all(|s| !s.is_empty()
                        && s.len() <= 512
                        && s.bytes().all(|b| b.is_ascii_graphic())),
                    "Check both Plaid developer credentials."
                );
                ensure!(
                    can_remove(&state) || state["clientId"] == id,
                    "Disconnect banks and dismiss pending logins before changing the client ID."
                );
                for (field, value) in [("clientId", id), ("secret", key)] {
                    if let Value::String(old) = &mut state[field] {
                        old.zeroize();
                    }
                    state[field] = json!(value);
                }
                save(&next, &mut state)?;
            }
            Change::Remove => {
                ensure!(
                    can_remove(&state),
                    "Disconnect banks and dismiss pending logins first."
                );
                for field in ["clientId", "secret"] {
                    if let Value::String(old) = &mut state[field] {
                        old.zeroize();
                    }
                    state[field] = Value::Null;
                }
                state["refreshOnOpen"] = json!(false);
                save(&next, &mut state)?;
            }
        }
        if next.env != self.vault.env {
            vault::atomic_write(&next.dir.join("environment"), &[next.env.as_bytes()])?;
        }
        self.vault = next;
        Ok(view(&state, &self.vault.env))
    }

    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        let action = request["action"].as_str().context("Missing action")?;
        let mut state = read(&self.vault)?;
        match action {
            "get" => return Ok(view(&state, &self.vault.env)),
            "open" => {
                open_login(&state)?;
                return Ok(json!({}));
            }
            "save" => update(&mut state, request)?,
            "refreshPreference" => {
                state["refreshOnOpen"] = json!(request["enabled"] == true);
            }
            "link" | "finish" | "sync" | "cancel" | "disconnect" => {
                let environment = self.vault.env.clone();
                let id = Zeroizing::new(state["clientId"].as_str().unwrap_or_default().to_owned());
                let secret =
                    Zeroizing::new(state["secret"].as_str().unwrap_or_default().to_owned());
                ensure!(
                    action == "cancel" || (!id.is_empty() && !secret.is_empty()),
                    "Configure Plaid in Accounts first."
                );
                state["revision"] = json!(Uuid::new_v4().to_string());
                plaid::apply(
                    &mut state,
                    request,
                    &environment,
                    &id,
                    &secret,
                    |checkpoint| self.vault.save(checkpoint),
                )?;
            }
            _ => anyhow::bail!("Unknown request."),
        }
        save(&self.vault, &mut state)?;
        Ok(view(&state, &self.vault.env))
    }
}

fn read(vault: &Vault) -> Result<State> {
    if vault.exists()? {
        vault.read().map(State)
    } else {
        Ok(State(new_state()))
    }
}
fn save(vault: &Vault, s: &mut Value) -> Result<()> {
    s["revision"] = json!(Uuid::new_v4().to_string());
    vault.save(s)
}

fn update(s: &mut Value, p: &Value) -> Result<()> {
    let data = &p["data"];
    ensure!(
        data["revision"] == s["revision"],
        "The accounts changed. Reopen LedgerAhead before editing."
    );
    for field in ["cards", "banks", "income", "manualExpenses"] {
        let records = data[field].as_array().context("Missing account records.")?;
        let mut manual = Vec::new();
        for r in records {
            if r["linked"] == true {
                continue;
            }
            ensure!(
                r["id"].is_string() && r["name"].as_str().is_some_and(|n| !n.trim().is_empty()),
                "Enter a name."
            );
            for k in ["date", "due", "checked"] {
                if !r[k].is_null() && r[k] != "" {
                    let text = r[k].as_str().context("Invalid date.")?;
                    ensure!(
                        text.len() == 10
                            && ("1900-01-01"..="2100-12-31").contains(&text)
                            && text.parse::<Date>().is_ok(),
                        "Check the date."
                    );
                }
            }
            for k in [
                "value",
                "available",
                "current",
                "minimum",
                "statement",
                "paid",
                "credits",
                "reversed",
                "confirmed",
            ] {
                ensure!(
                    r[k].is_null()
                        || r[k]
                            .as_i64()
                            .is_some_and(|v| v.unsigned_abs() <= 100_000_000_000
                                && (v >= 0 || matches!(k, "available" | "current"))),
                    "Enter a valid dollar amount."
                );
            }
            if matches!(field, "income" | "manualExpenses") {
                ensure!(
                    r["value"].as_i64().is_some_and(|n| n > 0)
                        && r["date"].is_string()
                        && r["date"] != "",
                    "A positive amount and date are required."
                );
            }
            if field == "income" {
                ensure!(
                    matches!(r["repeat"].as_str(), Some("14" | "monthly" | "once")),
                    "Choose a pay schedule."
                );
            }
            manual.push(r.clone());
        }
        s[field] = Value::Array(manual);
    }
    s["selected"] = data["selected"].clone();
    if let Some(id) = p["override"]["id"].as_str() {
        s["overrides"][id] = p["override"].clone();
    }
    Ok(())
}

fn view(s: &Value, environment: &str) -> Value {
    let mut out = json!({"env":environment,"refreshOnOpen":s["refreshOnOpen"]==true,"ready":ready(s),"pendingDisconnect":s["pendingDisconnect"],"link":s["link"]["url"].is_string(),
        "revision":s["revision"],"selected":s["selected"],"income":s["income"],"cards":s["cards"],"banks":s["banks"],
        "items":[],"expenses":[],"deposits":[],"manualExpenses":s["manualExpenses"].as_array().cloned().unwrap_or_default()});
    for item in s["items"].as_array().into_iter().flatten() {
        let empty = ["cards", "banks"]
            .iter()
            .all(|k| item[k].as_array().is_none_or(Vec::is_empty));
        out["items"].as_array_mut().unwrap().push(json!({"id":item["id"],"name":item["name"],"updated":item["updated"],"failed":item["failed"],"empty":empty,"partial":item["partial"]}));
        for field in ["banks", "cards", "expenses", "deposits"] {
            let dest = out[field].as_array_mut().unwrap();
            for record in item[field].as_array().into_iter().flatten() {
                let mut row = record.clone();
                if matches!(field, "cards" | "banks") {
                    row["linked"] = json!(true);
                    row["failed"] = item["failed"].clone();
                }
                if field == "cards" {
                    let o = &s["overrides"][record["id"].as_str().unwrap_or_default()];
                    if !o.is_null()
                        && o["issue"] == row["issue"]
                        && o["statement"] == row["statement"]
                        && o["paid"] == row["paid"]
                        && (o["due"] == row["due"]
                            || o["manualDue"] == true && row["due"].is_null())
                    {
                        for k in ["confirmed", "checked", "manualDue", "due"] {
                            row[k] = o[k].clone();
                        }
                    }
                }
                dest.push(row);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_data_persists_and_stale_requests_fail() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Backend {
            vault: Vault::isolated(dir.path()),
        };
        let p = json!({"action":"save","data":{"cards":[],"banks":[{"id":"b","name":"Bank","available":100}],"manualExpenses":[],"income":[],"selected":"b"}});
        app.handle(&p).unwrap();
        assert_eq!(
            app.handle(&json!({"action":"get"})).unwrap()["banks"][0]["available"],
            100
        );
        assert!(app.handle(&p).is_err());
    }
    #[test]
    fn hides_credentials_and_expires_confirmation_after_payment() {
        let mut s = json!({"cards":[],"banks":[],"items":[{"token":"sensitive","cards":[{"id":"c","paid":10,"statement":150}]}],"secret":"sensitive","link":{"url":"sensitive"},"overrides":{"c":{"paid":10,"statement":150,"confirmed":120}}});
        let result = view(&s, "sandbox");
        assert!(!result.to_string().contains("sensitive"));
        assert_eq!(result["cards"][0]["confirmed"], 120);
        s["items"][0]["cards"][0]["paid"] = json!(20);
        assert!(view(&s, "sandbox")["cards"][0]["confirmed"].is_null());
    }
}

#[cfg(test)]
mod renderer_authority {
    use super::*;
    #[test]
    fn renderer_cannot_change_credentials_or_switch_vault() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Backend::isolated(dir.path());
        assert!(
            app.handle(&json!({"action":"configure","env":"production"}))
                .is_err()
        );
        assert!(!dir.path().join("environment").exists());
    }
}

#[cfg(test)]
mod lifecycle {
    use super::*;
    #[test]
    fn native_settings_keep_workspace_credentials_private_and_remove_only_when_safe() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let mut app = Backend::isolated(dir.path());
        let save = app.configure(Change::Save {
            env: "production".into(),
            client_id: Zeroizing::new("fixture-id".into()),
            secret: Zeroizing::new("fixture-secret".into()),
        })?;
        assert_eq!(save["ready"], true);
        assert!(!save.to_string().contains("fixture"));
        assert_eq!(
            app.configure(Change::Switch("sandbox".into()))?["ready"],
            false
        );
        assert_eq!(
            app.configure(Change::Switch("production".into()))?["ready"],
            true
        );
        let mut state = read(&app.vault)?;
        state["link"] = json!({"url":"fixture-login"});
        app.vault.save(&state)?;
        assert!(app.configure(Change::Remove).is_err());
        state["link"] = Value::Null;
        app.vault.save(&state)?;
        assert_eq!(app.configure(Change::Remove)?["ready"], false);
        assert!(!app.vault.read()?.to_string().contains("fixture"));
        Ok(())
    }
}
