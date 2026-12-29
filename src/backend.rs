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
            "markExpense" => mark_expense(&mut state, request)?,
            "savePlan" => save_plan(&mut state, request)?,
            "rename" | "renameConnection" => rename(&mut state, request)?,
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

fn rename(state: &mut Value, request: &Value) -> Result<()> {
    ensure!(
        request["revision"] == state["revision"],
        "Accounts changed. Reopen LedgerAhead."
    );
    let id = request["id"].as_str().context("Missing account.")?;
    let name = request["name"].as_str().context("Enter a name.")?.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control),
        "Enter a name between 1 and 80 characters."
    );
    for item in state["items"]
        .as_array_mut()
        .context("Missing connections.")?
    {
        if request["action"] == "renameConnection" {
            if item["id"] == id {
                item["name"] = json!(name);
                return Ok(());
            }
        } else if ["banks", "savings", "cards"].iter().any(|field| {
            item[*field]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|r| r["id"] == id))
        }) {
            // Sync replaces imported rows, so keep local names on their parent connection.
            item["nicknames"][id] = json!(name);
            return Ok(());
        }
    }
    anyhow::bail!("That account is no longer connected.")
}

fn mark_expense(state: &mut Value, request: &Value) -> Result<()> {
    ensure!(
        state["revision"] == request["revision"],
        "Transactions changed. Reopen Spending."
    );
    let account = request["account"].as_str().context("Missing account.")?;
    let id = request["id"].as_str().context("Missing transaction.")?;
    let purchase = state["manualExpenses"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(
            state["items"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|i| i["expenses"].as_array().into_iter().flatten()),
        )
        .find(|t| t["account"] == account && t["id"] == id)
        .context("Transaction no longer exists.")?;
    let merchant = purchase["name"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let kind = request["kind"].as_str().context("Choose a category.")?;
    ensure!(
        matches!(
            kind,
            "Rent" | "Utilities" | "Insurance" | "Other required" | "Flexible"
        ),
        "Choose a valid category."
    );
    let all = request["all"] == true;
    ensure!(!all || !merchant.is_empty(), "Choose a named merchant.");
    let review = request["review"].as_str().unwrap_or_default();
    ensure!(
        review.is_empty() || (review.len() == 10 && review.parse::<Date>().is_ok()),
        "Check the review date."
    );
    if state["expenseRules"].is_null() {
        state["expenseRules"] = json!([]);
    }
    let rules = state["expenseRules"]
        .as_array_mut()
        .context("Cannot update expense rules.")?;
    rules.retain(|r| {
        r["account"] != account || (r["id"] != id && (!all || r["merchant"] != merchant))
    });
    let inherited = rules
        .iter()
        .any(|r| r["account"] == account && r["merchant"] == merchant);
    if kind != "Flexible" || (!all && inherited) {
        let mut rule = json!({"account":account, "kind":kind, "review":review});
        if all {
            rule["merchant"] = json!(merchant);
        } else {
            rule["id"] = json!(id);
        }
        rules.push(rule);
    }
    Ok(())
}

fn save_plan(state: &mut Value, request: &Value) -> Result<()> {
    ensure!(
        request["revision"] == state["revision"],
        "Accounts changed. Reopen the plan."
    );
    let plan = &request["plan"];
    if plan.is_null() {
        state["plan"] = Value::Null;
        return Ok(());
    }
    let source = plan["source"]
        .as_str()
        .context("Choose a funding account.")?;
    ensure!(
        source.is_empty()
            || state["items"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|item| item["savings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|a| a["id"] == source)),
        "Select an available savings account."
    );
    let name = plan["destination"].as_str().unwrap_or_default().trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control),
        "Name your savings goal."
    );
    for key in ["amount", "other"] {
        ensure!(
            plan[key].as_u64().is_some_and(|v| v <= 99_999_999_900),
            "Check your plan amounts."
        );
    }
    let date = plan["date"]
        .as_str()
        .context("Choose a contribution date.")?;
    ensure!(
        date.len() == 10
            && ("1900-01-01"..="2100-12-31").contains(&date)
            && date.parse::<Date>().is_ok(),
        "Check the contribution date."
    );
    state["plan"] = json!({"source":source,"destination":name,"date":date,
        "amount":plan["amount"],"other":plan["other"]});
    Ok(())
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
        let rule = &p["override"];
        if !rule["dueDay"].is_null() {
            ensure!(
                rule["dueDay"]
                    .as_u64()
                    .is_some_and(|day| (1..=31).contains(&day))
                    && rule["due"]
                        .as_str()
                        .is_some_and(|date| date.parse::<Date>().is_ok()),
                "Choose a valid monthly payment date."
            );
        }
        s["overrides"][id] = rule.clone();
    }
    Ok(())
}

fn view(s: &Value, environment: &str) -> Value {
    let mut out = json!({"env":environment,"refreshOnOpen":s["refreshOnOpen"]==true,"ready":ready(s),"pendingDisconnect":s["pendingDisconnect"],"link":s["link"]["url"].is_string(),
        "revision":s["revision"],"selected":s["selected"],"income":s["income"],"cards":s["cards"],"banks":s["banks"],
        "items":[],"savings":[],"expenses":[],"deposits":[],"manualExpenses":s["manualExpenses"].as_array().cloned().unwrap_or_default()});
    out["expenseRules"] = s["expenseRules"].clone();
    out["plan"] = s["plan"].clone();
    out["payments"] = Value::Array(plaid::payment_history(s));
    // Expose only the login purpose and display name, never the hosted URL or token.
    let link = &s["link"];
    if link["url"].is_string() {
        out["linkKind"] = json!(if link["id"].is_null() {
            "new"
        } else if link["selectAccounts"] == true {
            "select"
        } else {
            "update"
        });
        out["linkName"] = link["name"].clone();
    }
    for item in s["items"].as_array().into_iter().flatten() {
        if link["id"].is_string() && link["id"] == item["id"] {
            out["linkName"] = item["name"].clone();
        }
        let empty = ["cards", "banks", "savings"]
            .iter()
            .all(|k| item[k].as_array().is_none_or(Vec::is_empty));
        out["items"].as_array_mut().unwrap().push(json!({"id":item["id"],"name":item["name"],"updated":item["updated"],"failed":item["failed"],"empty":empty,"partial":item["partial"]}));
        for field in ["banks", "savings", "cards", "expenses", "deposits"] {
            let dest = out[field].as_array_mut().unwrap();
            for record in item[field].as_array().into_iter().flatten() {
                let mut row = record.clone();
                if matches!(field, "cards" | "banks" | "savings") {
                    if let Some(id) = record["id"].as_str()
                        && let Some(name) = item["nicknames"][id].as_str()
                    {
                        row["originalName"] = record["name"].clone();
                        row["name"] = json!(name);
                    }
                    row["linked"] = json!(true);
                    row["failed"] = item["failed"].clone();
                }
                if field == "cards" {
                    row["partial"] = item["partial"].clone();
                    let o = &s["overrides"][record["id"].as_str().unwrap_or_default()];
                    // A recurring date is independent of the statement-specific amount.
                    if o["dueDay"].is_number() {
                        row["dueDay"] = o["dueDay"].clone();
                        if row["due"].is_null() {
                            row["manualDue"] = json!(true);
                            row["due"] = o["due"].clone();
                        }
                    }
                    if !o.is_null()
                        && o["issue"] == row["issue"]
                        && o["statement"] == row["statement"]
                        && o["paid"] == row["paid"]
                        && (o["due"] == record["due"]
                            || o["manualDue"] == true && record["due"].is_null())
                    {
                        for k in ["confirmed", "checked"] {
                            row[k] = o[k].clone();
                        }
                        if record["due"].is_null() && o["manualDue"] == true {
                            row["due"] = o["due"].clone();
                            row["manualDue"] = json!(true);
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
    fn required_merchant_rules_persist_and_can_be_reversed() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = Backend::isolated(dir.path());
        let mut state = new_state();
        state["items"] = json!([{"expenses":[{"id":"t","account":"a","name":"Electric Co"}]}]);
        app.vault.save(&state)?;
        let mut mark = json!({"action":"markExpense","account":"a","id":"t","kind":"Utilities","all":true,"review":"2027-01-01"});
        app.handle(&mark)?;
        let mut reopened = Backend::isolated(dir.path());
        let data = reopened.handle(&json!({"action":"get"}))?;
        assert_eq!(
            data["expenseRules"],
            json!([{"merchant":"electric co","account":"a","kind":"Utilities","review":"2027-01-01"}])
        );
        mark["revision"] = data["revision"].clone();
        mark["kind"] = json!("Flexible");
        mark["account"] = json!("wrong");
        assert!(reopened.handle(&mark).is_err());
        mark["account"] = json!("a");
        assert_eq!(reopened.handle(&mark)?["expenseRules"], json!([]));
        Ok(())
    }
    #[test]
    fn plans_survive_reopening_and_reject_invalid_changes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = Backend::isolated(dir.path());
        let mut state = new_state();
        state["items"] = json!([{"savings":[{"id":"s"}]}]);
        app.vault.save(&state)?;
        let plan = json!({"source":"s","destination":"Investment","date":"2026-03-31","amount":200000,"other":80000});
        let request = json!({"action":"savePlan","plan":plan});
        let saved = app.handle(&request)?;
        assert!(app.handle(&request).is_err());
        let mut app = Backend::isolated(dir.path());
        assert_eq!(app.handle(&json!({"action":"get"}))?["plan"], plan);
        for (key, value) in [
            ("source", json!("unknown")),
            ("amount", json!(-1)),
            ("date", json!("2026-02-31")),
        ] {
            let mut bad = request.clone();
            bad["revision"] = saved["revision"].clone();
            bad["plan"][key] = value;
            assert!(app.handle(&bad).is_err());
        }
        let cleared =
            app.handle(&json!({"action":"savePlan","plan":null,"revision":saved["revision"]}))?;
        assert!(cleared["plan"].is_null());
        Ok(())
    }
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
    fn local_names_survive_refresh_and_keep_links() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = Backend::isolated(dir.path());
        let mut state = new_state();
        state["selected"] = json!("b");
        state["items"] = json!([{"id":"i","name":"Bank","token":"private",
            "banks":[{"id":"b","name":"Checking"}], "savings":[{"id":"s","name":"Savings"}],
            "cards":[{"id":"c","name":"Visa"}]}]);
        app.vault.save(&state)?;
        let mut data = app.handle(&json!({"action":"get"}))?;
        for (field, id, label) in [
            ("banks", "b", "Bills"),
            ("cards", "c", "Travel"),
            ("savings", "s", "Reserve"),
            ("items", "i", "Credit Union"),
        ] {
            let action = if field == "items" {
                "renameConnection"
            } else {
                "rename"
            };
            data = app.handle(
                &json!({"action":action,"id":id,"name":label,"revision":data["revision"]}),
            )?;
            assert_eq!(data[field][0]["name"], label);
        }
        let mut refreshed = read(&app.vault)?;
        refreshed["items"][0]["cards"] = json!([{"id":"c","name":"Visa Platinum","current":100}]);
        save(&app.vault, &mut refreshed)?;
        let data = app.handle(&json!({"action":"get"}))?;
        assert_eq!(data["cards"][0]["name"], "Travel");
        assert_eq!(data["cards"][0]["current"], 100);
        assert_eq!(data["selected"], "b");
        assert!(!data.to_string().contains("private"));
        for (id, name) in [("b", " "), ("missing", "Test")] {
            assert!(
                app.handle(
                    &json!({"action":"rename","id":id,"name":name,"revision":data["revision"]})
                )
                .is_err()
            );
        }
        Ok(())
    }
    #[test]
    fn recurring_date_survives_new_statement_but_bank_date_takes_priority() {
        let mut state = json!({"cards":[],"banks":[],"items":[{"cards":[{"id":"c","statement":500}]}],
            "overrides":{"c":{"dueDay":31,"due":"2026-01-31","manualDue":true,"statement":400,"confirmed":300}}});
        let data = view(&state, "sandbox");
        assert_eq!(data["cards"][0]["dueDay"], 31);
        assert_eq!(data["cards"][0]["due"], "2026-01-31");
        assert!(data["cards"][0]["confirmed"].is_null());
        state["items"][0]["cards"][0]["due"] = json!("2026-02-26");
        let data = view(&state, "sandbox");
        assert_eq!(data["cards"][0]["due"], "2026-02-26");
        assert_ne!(data["cards"][0]["manualDue"], true);
    }
    #[test]
    fn pending_session_identifies_the_bank_without_exposing_login_secrets() {
        let state = json!({"cards":[],"banks":[],"items":[{"id":"i","name":"Credit Union"}],
            "link":{"id":"i","selectAccounts":true,"token":"secret","url":"secret"}});
        let result = view(&state, "sandbox");
        assert_eq!(result["linkKind"], "select");
        assert_eq!(result["linkName"], "Credit Union");
        assert!(!result.to_string().contains("secret"));
    }
    #[test]
    fn savings_is_visible_without_becoming_checking() {
        let data = json!({"banks":[], "cards":[], "items":[{"savings":[{"name":"Shares","available":1200}]}]});
        let result = view(&data, "sandbox");
        assert_eq!(result["items"][0]["empty"], false);
        assert_eq!(result["savings"][0]["available"], 1200);
        assert_eq!(result["banks"], json!([]));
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
