//! Hosted Link and incremental Plaid imports for the encrypted LedgerAhead vault.

use std::fmt;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use jiff::Zoned;
use reqwest::blocking::Client;
use reqwest::header::HeaderValue;
use reqwest::redirect::Policy;
use reqwest::{StatusCode, Url};
use serde_json::{Map, Value, json};

type Call<'a> = dyn Fn(&str, Value) -> Result<Value> + 'a;
const INVALID: &str = "Incomplete Plaid data. Refresh and try again.";
const UNFINISHED: &str = "No completed login yet. Finish in Plaid, then try again.";
const PENDING: &str = "Retry the pending disconnect in Accounts first.";

/// Accepts only a Plaid Hosted Link session, including when reopening a saved URL.
pub fn hosted_url(input: &str) -> Result<Url> {
    const INVALID_URL: &str = "Unexpected Plaid login address.";
    // Check the raw path before URL parsing can normalize dot segments or backslashes.
    let token = input
        .strip_prefix("https://secure.plaid.com/hl/")
        .or_else(|| input.strip_prefix("https://secure.plaid.com:443/hl/"))
        .context(INVALID_URL)?;
    ensure!(
        !token.is_empty()
            && token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        INVALID_URL
    );
    Url::parse(input).map_err(|_| anyhow::anyhow!(INVALID_URL))
}

fn credential(value: &str) -> Result<HeaderValue> {
    let mut header = HeaderValue::from_str(value)
        .map_err(|_| anyhow::anyhow!("Check your Plaid credentials."))?;
    header.set_sensitive(true);
    Ok(header)
}

#[derive(Debug)]
struct ItemNotFound;

impl fmt::Display for ItemNotFound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Plaid could not find this connection. Check your credentials and environment.")
    }
}

impl std::error::Error for ItemNotFound {}

fn response_data(status: StatusCode, data: Value) -> Result<Value> {
    // Never surface a raw server response, header or token in the dashboard or vault errors.
    if !status.is_success() {
        match data["error_code"].as_str() {
            Some("ITEM_NOT_FOUND") if status == StatusCode::BAD_REQUEST => bail!(ItemNotFound),
            Some("ITEM_LOGIN_REQUIRED" | "PENDING_EXPIRATION") => bail!("Repair this login."),
            Some("PRODUCT_NOT_READY") => bail!("Plaid is preparing your data. Refresh later."),
            Some("INVALID_LINK_TOKEN") => bail!("Dismiss the expired login and try again."),
            Some("INVALID_API_KEYS") => bail!("Check your Plaid credentials and environment."),
            _ => bail!(
                "Plaid request failed (HTTP {}). Try again.",
                status.as_u16()
            ),
        }
    }
    ensure!(data.is_object() && data["error_code"].is_null(), INVALID);
    Ok(data)
}

/// Applies a connection action on a blocking worker. Checkpoints new tokens before
/// importing data and pending disconnects before revoking access.
pub fn apply(
    state: &mut Value,
    request: &Value,
    env: &str,
    client_id: &str,
    secret: &str,
    persist: impl FnMut(&Value) -> Result<()>,
) -> Result<()> {
    if request["action"] == "cancel" {
        state["link"] = Value::Null;
        return Ok(());
    }
    let origin = match env {
        "sandbox" => "https://sandbox.plaid.com",
        "production" => "https://production.plaid.com",
        _ => bail!("Invalid PLAID_ENV."),
    };
    ensure!(
        !client_id.is_empty() && !secret.is_empty(),
        "Configure Plaid in Accounts first."
    );
    let client_id = credential(client_id)?;
    let secret = credential(secret)?;
    let client = Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(30))
        .redirect(Policy::none())
        .build()
        .map_err(|_| anyhow::anyhow!("Could not initialize the Plaid client."))?;
    let call = |path: &str, body: Value| {
        let response = client
            .post(format!("{origin}{path}"))
            .header("PLAID-CLIENT-ID", client_id.clone())
            .header("PLAID-SECRET", secret.clone())
            .json(&body)
            .send()
            .map_err(|_| anyhow::anyhow!("Unable to reach Plaid. Check your connection."))?;
        let status = response.status();
        let data = response.json().map_err(|_| anyhow::anyhow!(INVALID))?;
        response_data(status, data)
    };
    run(state, request, &call, persist)
}

fn run(
    state: &mut Value,
    request: &Value,
    call: &Call<'_>,
    mut persist: impl FnMut(&Value) -> Result<()>,
) -> Result<()> {
    match request["action"].as_str() {
        Some("link") => start_link(state, request, call),
        Some("disconnect") => disconnect(state, request, call, persist),
        Some("finish" | "sync") => {
            if request["action"] == "finish" {
                finish_link(state, call)?;
                persist(state)?;
            }
            let pending = state["pendingDisconnect"].clone();
            for item in state["items"].as_array_mut().context(INVALID)? {
                if !pending.is_null() && item["id"] == pending {
                    continue;
                }
                if let Err(error) = sync(item, call) {
                    item["failed"] = json!(error.to_string());
                }
            }
            Ok(())
        }
        _ => bail!("Unknown connection action."),
    }
}

fn required<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value[field]
        .as_str()
        .filter(|s| !s.is_empty())
        .context(INVALID)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn start_link(state: &mut Value, request: &Value, call: &Call<'_>) -> Result<()> {
    ensure!(
        state["link"].is_null() || request["replacePending"] == true,
        "Finish or dismiss your existing session first."
    );
    let mut body = json!({
        "client_name": "LedgerAhead", "language": "en", "country_codes": ["US"],
        "user": {"client_user_id": required(state, "user")?}, "hosted_link": {}
    });
    if request["id"].is_null() {
        body["products"] = if request["checking"] == true {
            json!(["transactions"])
        } else {
            json!(["liabilities", "transactions"])
        };
    } else {
        let id = required(request, "id")?;
        ensure!(state["pendingDisconnect"] != id, PENDING);
        let item = list(&state["items"])
            .iter()
            .find(|item| item["id"] == id)
            .context("Connection no longer exists.")?;
        body["access_token"] = json!(required(item, "token")?);
        if request["selectAccounts"] == true {
            body["update"] = json!({"account_selection_enabled": true});
        }
    }
    let result = call("/link/token/create", body)?;
    let url = hosted_url(required(&result, "hosted_link_url")?)?;
    state["link"] = json!({
        "url": url.as_str(), "token": required(&result, "link_token")?,
        "id": request["id"], "name": request["name"], "checking": request["checking"],
        "selectAccounts": request["selectAccounts"] == true
    });
    Ok(())
}

fn finish_link(state: &mut Value, call: &Call<'_>) -> Result<()> {
    let link = &state["link"];
    ensure!(
        link["id"].is_null() || link["id"] != state["pendingDisconnect"],
        PENDING
    );
    let result = call(
        "/link/token/get",
        json!({"link_token":required(link, "token")?}),
    )?;
    let sessions = list(&result["link_sessions"]);
    if link["id"].is_null() {
        let public_token = sessions
            .iter()
            .flat_map(|s| list(&s["results"]["item_add_results"]))
            .find_map(|result| required(result, "public_token").ok())
            .context(UNFINISHED)?;
        let mut item = json!({"name":link["name"],"checking":link["checking"]});
        let items = state["items"].as_array_mut().context(INVALID)?;
        let exchange = call(
            "/item/public_token/exchange",
            json!({"public_token":public_token}),
        )?;
        item["id"] = json!(required(&exchange, "item_id")?);
        item["token"] = json!(required(&exchange, "access_token")?);
        items.push(item);
    } else {
        // Update mode keeps the existing access token.
        ensure!(
            sessions
                .iter()
                .any(|s| s["finished_at"].is_string() && s["on_exit"].is_null()),
            UNFINISHED
        );
    }
    state["link"] = Value::Null;
    Ok(())
}

fn disconnect(
    state: &mut Value,
    request: &Value,
    call: &Call<'_>,
    mut persist: impl FnMut(&Value) -> Result<()>,
) -> Result<()> {
    let id = required(request, "id")?;
    let retry = state["pendingDisconnect"] == id;
    ensure!(retry || state["pendingDisconnect"].is_null(), PENDING);
    let items = state["items"].as_array().context(INVALID)?;
    let index = items
        .iter()
        .position(|item| item["id"] == id)
        .context("Connection no longer exists.")?;
    let body = json!({"access_token":required(&items[index], "token")?});
    if !retry {
        state["pendingDisconnect"] = json!(id);
        if let Err(error) = persist(state) {
            state
                .as_object_mut()
                .context(INVALID)?
                .remove("pendingDisconnect");
            return Err(error);
        }
    }
    // A previous removal may have succeeded before the response or final save was lost.
    match call("/item/remove", body) {
        Ok(data) => {
            required(&data, "request_id")?;
            ensure!(
                data["removed"].is_null() || data["removed"] == true,
                INVALID
            );
        }
        Err(error) if retry && error.is::<ItemNotFound>() => {}
        Err(error) => return Err(error),
    }
    let removed = state["items"]
        .as_array_mut()
        .context(INVALID)?
        .remove(index);
    state
        .as_object_mut()
        .context(INVALID)?
        .remove("pendingDisconnect");
    if state["link"]["id"] == id {
        state["link"] = Value::Null;
    }
    if let Some(overrides) = state["overrides"].as_object_mut() {
        for card in list(&removed["cards"]) {
            if let Some(key) = card["id"].as_str() {
                overrides.remove(key);
            }
        }
    }
    if let Some(rules) = state["expenseRules"].as_array_mut() {
        rules.retain(|r| {
            !r["account"]
                .as_str()
                .is_some_and(|a| a.starts_with(&format!("{id}-")))
        });
    }
    for bank in list(&removed["banks"])
        .iter()
        .chain(list(&removed["savings"]))
    {
        if state["selected"] == bank["id"] {
            state["selected"] = Value::Null;
        }
        if let Some(income) = state["income"].as_array_mut() {
            income.retain(|pay| pay["bank"] != bank["id"]);
        }
    }
    Ok(())
}

const CARD_PAYMENT: &str = "LOAN_PAYMENTS_CREDIT_CARD_PAYMENT";

/// Derive history from the current transaction snapshot, including pre-upgrade imports.
/// Do not expose raw transaction IDs, tokens, or unrelated transactions to the page.
pub fn payment_history(state: &Value) -> Vec<Value> {
    let today = Zoned::now().date();
    let mut history = Vec::new();
    for item in list(&state["items"]) {
        let (Some(item_id), Some(rows)) = (item["id"].as_str(), item["rows"].as_object()) else {
            continue;
        };
        let accounts: std::collections::HashMap<_, _> = ["cards", "banks"]
            .into_iter()
            .flat_map(|field| {
                list(&item[field])
                    .iter()
                    .filter_map(move |a| Some((a["id"].as_str()?, field == "cards")))
            })
            .collect();
        for row in rows.values() {
            if row["pending"] != false || row["detail"] != CARD_PAYMENT {
                continue;
            }
            let (Some(raw), Some(date), Some(value)) = (
                row["account"].as_str(),
                row["date"].as_str(),
                row["value"].as_i64(),
            ) else {
                continue;
            };
            if value == 0 || !matches!(date.parse::<jiff::civil::Date>(), Ok(d) if d <= today) {
                continue;
            }
            let account = format!("{item_id}-{raw}");
            let Some(&card) = accounts.get(account.as_str()) else {
                continue;
            };
            history.push(json!({"account":account,"date":date,"card":card,
                "reversal":card == (value > 0),"amount":value.unsigned_abs(),"description":row["name"]}));
        }
    }
    history
}

fn cents(amount: &Value) -> Option<i64> {
    amount.as_f64().map(|value| (value * 100.0).round() as i64)
}

fn merge_page(rows: &mut Map<String, Value>, page: &Value) -> Result<()> {
    for field in ["added", "modified"] {
        for transaction in page[field].as_array().context(INVALID)? {
            let id = required(transaction, "transaction_id")?;
            let category = &transaction["personal_finance_category"];
            let name = transaction["merchant_name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| transaction["name"].as_str())
                .unwrap_or("Transaction");
            rows.insert(
                id.to_owned(),
                json!({
                    "account": required(transaction, "account_id")?,
                    "date": required(transaction, "date")?,
                    "value": cents(&transaction["amount"]).context(INVALID)?,
                    "pending": transaction["pending"] == true, "name": name,
                    "category":category["primary"], "detail":category["detailed"]
                }),
            );
        }
    }
    for removed in page["removed"].as_array().context(INVALID)? {
        rows.remove(required(removed, "transaction_id")?);
    }
    Ok(())
}

fn sync(item: &mut Value, call: &Call<'_>) -> Result<()> {
    let token = required(item, "token")?;
    let checking_only = item["checking"] == true;
    let path = if checking_only {
        "/accounts/get"
    } else {
        "/liabilities/get"
    };
    let data = call(path, json!({"access_token": token}))?;
    // Stage all pages so a retry starts from the previous committed cursor and rows.
    let mut rows = item["rows"].as_object().cloned().unwrap_or_default();
    let mut cursor = item["cursor"].clone();
    let historical = loop {
        let mut body = json!({"access_token": token});
        if cursor.as_str().is_some_and(|s| !s.is_empty()) {
            body["cursor"] = cursor.clone();
        }
        let mut page = call("/transactions/sync", body)?;
        merge_page(&mut rows, &page)?;
        let next = page["next_cursor"].take();
        ensure!(next.is_string(), INVALID);
        let more = page["has_more"].as_bool().context(INVALID)?;
        ensure!(!more || (next != cursor && next != ""), INVALID);
        cursor = next;
        if !more {
            break page["transactions_update_status"] == "HISTORICAL_UPDATE_COMPLETE";
        }
    };

    let now = Zoned::now();
    let today = now.date().to_string();
    let updated = now.timestamp().as_millisecond();
    let mut banks = Vec::new();
    let mut savings = Vec::new();
    let mut cards = Vec::new();
    let mut expenses = Vec::new();
    let mut deposits = Vec::new();
    for account in data["accounts"].as_array().context(INVALID)? {
        let checking = account["subtype"] == "checking";
        let saving = account["subtype"] == "savings";
        if account["balances"]["iso_currency_code"] != "USD"
            || (!checking && !saving && (checking_only || account["type"] != "credit"))
        {
            continue;
        }
        let raw_id = required(account, "account_id")?;
        let id = format!("{}-{raw_id}", required(item, "id")?);
        let mut name = required(account, "name")?.to_owned();
        if let Some(mask) = account["mask"].as_str().filter(|s| !s.is_empty()) {
            name = format!("{name} • {mask}");
        }
        let mut entry = json!({"id":id,"name":name,"updated":updated,"linked":true});
        let posted = rows
            .iter()
            .filter(|(_, row)| row["account"] == raw_id && row["pending"] != true);
        if checking {
            entry["available"] = json!(cents(&account["balances"]["available"]));
            banks.push(entry);
        } else if saving {
            entry["available"] = json!(cents(&account["balances"]["available"]));
            entry["current"] = json!(cents(&account["balances"]["current"]));
            savings.push(entry);
        } else {
            let liability = list(&data["liabilities"]["credit"])
                .iter()
                .find(|l| l["account_id"] == raw_id)
                .unwrap_or(&Value::Null);
            entry["current"] = json!(cents(&account["balances"]["current"]));
            let transactions = posted.clone().map(|(_, row)| row);
            statement(&mut entry, liability, transactions, &today, historical)?;
            cards.push(entry);
        }
        for (transaction_id, row) in posted {
            let date = required(row, "date")?;
            if date > today.as_str() {
                continue;
            }
            let amount = row["value"].as_i64().context(INVALID)?;
            let category = row["category"].as_str().unwrap_or_default();
            if (checking || saving) && amount < 0 && row["detail"] == "INCOME_WAGES" {
                deposits.push(json!({
                    "bank":id, "date":date, "name":row["name"], "value":amount.checked_neg().context(INVALID)?
                }));
            } else if !saving
                && amount > 0
                && !category.is_empty()
                && !["TRANSFER", "LOAN_PAYMENTS", "INCOME"]
                    .iter()
                    .any(|prefix| category.starts_with(prefix))
            {
                expenses.push(json!({
                    "id":transaction_id,"account":id,"date":date,"name":row["name"],
                    "value":amount,"category":category
                }));
            }
        }
    }
    item["rows"] = Value::Object(rows);
    item["cursor"] = cursor;
    item["banks"] = Value::Array(banks);
    item["savings"] = Value::Array(savings);
    item["cards"] = Value::Array(cards);
    item["expenses"] = Value::Array(expenses);
    item["deposits"] = Value::Array(deposits);
    item["partial"] = Value::Bool(!historical);
    item["updated"] = json!(updated);
    item["failed"] = Value::Bool(false);
    Ok(())
}

fn statement<'a>(
    card: &mut Value,
    liability: &Value,
    posted: impl Iterator<Item = &'a Value>,
    today: &str,
    historical: bool,
) -> Result<()> {
    let issue = liability["last_statement_issue_date"].as_str();
    let mut paid = 0_i64;
    let mut review = !historical || liability["is_overdue"] == true;
    if let Some(issue) = issue {
        for row in posted {
            let date = required(row, "date")?;
            if date < issue || date > today {
                continue;
            }
            if date > issue && row["detail"] == CARD_PAYMENT {
                // Card-side payments are negative, reversals are positive.
                paid = paid
                    .checked_sub(row["value"].as_i64().context(INVALID)?)
                    .context(INVALID)?;
            }
            let name = row["name"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            review |= ["reversal", "returned payment", "cash advance"]
                .iter()
                .any(|s| name.contains(s));
        }
        review |= issue.is_empty()
            || issue > today
            || paid < 0
            || (liability["last_payment_date"]
                .as_str()
                .is_some_and(|date| date > issue)
                && cents(&liability["last_payment_amount"]).is_none_or(|last| paid < last));
    } else {
        review = true;
    }
    card["issue"] = json!(issue);
    card["statement"] = json!(cents(&liability["last_statement_balance"]));
    card["minimum"] = json!(cents(&liability["minimum_payment_amount"]));
    card["due"] = liability["next_payment_due_date"].clone();
    card["overdue"] = liability["is_overdue"].clone();
    card["paid"] = json!(paid);
    card["review"] = json!(review);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_links_only_allow_plaid_sessions() -> Result<()> {
        for input in [
            "https://secure.plaid.com/hl/test_123-abc",
            "https://secure.plaid.com:443/hl/test",
        ] {
            assert_eq!(hosted_url(input)?.host_str(), Some("secure.plaid.com"));
        }
        for input in [
            "http://secure.plaid.com/hl/test",
            "https://plaid.com/hl/test",
            "https://other.plaid.com/hl/test",
            "https://secure.plaid.com.example.org/hl/test",
            "https://user:pass@secure.plaid.com/hl/test",
            "https://@secure.plaid.com/hl/test",
            "https://secure.plaid.com:8443/hl/test",
            "https://secure.plaid.com/other/test",
            "https://secure.plaid.com/hl/",
            "https://secure.plaid.com/hl/test/extra",
            "https://secure.plaid.com/hl/test%2Fextra",
            "https://secure.plaid.com/hl/test?redirect=elsewhere",
            "https://secure.plaid.com/hl/test#fragment",
            "https://secure.plaid.com/hl/../hl/test",
        ] {
            assert!(
                hosted_url(input).is_err(),
                "Unexpected login URL accepted: {input}"
            );
        }
        Ok(())
    }

    #[test]
    fn credentials_and_server_messages_are_redacted() -> Result<()> {
        let secret = "fixture-secret";
        let header = credential(secret)?;
        assert_eq!(header, secret);
        assert!(
            !format!("{header:?}").contains(secret),
            "Debug output exposed the credential"
        );
        let invalid =
            credential("fixture-secret\n").expect_err("Line breaks are invalid in headers");
        assert!(
            !format!("{invalid:?}").contains(secret),
            "Invalid header error exposed the credential"
        );
        let error = response_data(
            StatusCode::BAD_REQUEST,
            json!({"error_code":secret,"error_message":secret}),
        )
        .expect_err("A server error must be reported");
        assert!(
            !format!("{error:?}").contains(secret),
            "Server message leaked through the error"
        );
        Ok(())
    }

    fn payment(id: &str, amount: i64) -> Value {
        json!({
            "account_id": "card", "transaction_id": id, "date": "2024-04-10",
            "amount": amount, "pending": false,
            "personal_finance_category": {
                "primary": "LOAN_PAYMENTS", "detailed": "LOAN_PAYMENTS_CREDIT_CARD_PAYMENT"
            }
        })
    }

    #[test]
    fn payments_follow_account_and_statement_after_all_pages() -> Result<()> {
        let mut item = json!({"id": "i", "token": "test"});
        let call = |path: &str, body: Value| {
            if path == "/liabilities/get" {
                return Ok(json!({
                    "accounts": [
                        {"account_id": "card", "type": "credit", "name": "Card",
                         "balances": {"iso_currency_code": "USD", "current": 2200}},
                        {"account_id": "other", "type": "credit", "name": "Other",
                         "balances": {"iso_currency_code": "USD"}}
                    ],
                    "liabilities": {"credit": [{
                        "account_id": "card", "last_statement_balance": 2000,
                        "last_statement_issue_date": "2024-04-01"
                    }]}
                }));
            }
            assert_eq!(path, "/transactions/sync");
            if body["cursor"].is_null() {
                let mut pending = payment("pending", -400);
                pending["pending"] = json!(true);
                let mut other = payment("other", -500);
                other["account_id"] = json!("other");
                let mut on_issue_date = payment("old", -700);
                on_issue_date["date"] = json!("2024-04-01");
                return Ok(json!({
                    "next_cursor": "one", "has_more": true,
                    "added": [payment("1",-100),payment("2",-250),payment("3",-500),
                              pending,other,on_issue_date], "modified": [], "removed": []
                }));
            }
            assert_eq!(body["cursor"], "one");
            Ok(json!({
                "next_cursor":"two", "has_more":false,
                "transactions_update_status":"HISTORICAL_UPDATE_COMPLETE",
                "added":[payment("4",50)],"modified":[payment("1",-300)],
                "removed":[{"transaction_id":"3"}]
            }))
        };
        sync(&mut item, &call)?;
        assert_eq!(item["cursor"], "two");
        assert_eq!(item["partial"], false);
        assert_eq!(item["cards"][0]["statement"], 200_000);
        assert_eq!(item["cards"][0]["paid"], 50_000);
        assert_eq!(item["cards"][0]["review"], false);
        assert_eq!(item["cards"][1]["review"], true);
        let history = payment_history(&json!({"items":[item]}));
        assert_eq!(history.len(), 5);
        assert!(
            history
                .iter()
                .any(|p| p["amount"] == 70000 && p["date"] == "2024-04-01")
        );
        assert!(
            history
                .iter()
                .any(|p| p["amount"] == 5000 && p["reversal"] == true)
        );
        assert!(
            history
                .iter()
                .any(|p| p["amount"] == 30000 && p["account"] == "i-card")
        );
        assert_eq!(history.iter().filter(|p| p["amount"] == 50000).count(), 1);
        assert_eq!(item["expenses"], json!([]));
        Ok(())
    }

    #[test]
    fn payment_history_is_scoped_to_visible_accounts_and_posted_payments() {
        let mut rows = Map::new();
        for (id, account, value, detail, date) in [
            ("bill", "bank", 12345, CARD_PAYMENT, "2025-01-02"),
            (
                "refund",
                "card",
                -150,
                "GENERAL_MERCHANDISE_OTHER_GENERAL_MERCHANDISE",
                "2025-01-03",
            ),
            ("future", "card", -12345, CARD_PAYMENT, "2999-01-01"),
            ("hidden", "gone", -12345, CARD_PAYMENT, "2025-01-02"),
        ] {
            rows.insert(id.into(), json!({"account":account,"value":value,"detail":detail,"date":date,"pending":false}));
        }
        let state = json!({"items":[{"id":"x","token":"private","banks":[{"id":"x-bank"}],
            "cards":[{"id":"x-card"}],"rows":rows}]});
        let log = payment_history(&state);
        assert_eq!(log.len(), 1);
        assert_eq!(log[0]["amount"], 12345);
        assert_eq!(log[0]["card"], false);
        assert_eq!(log[0]["reversal"], false);
    }

    #[test]
    fn interrupted_page_preserves_previous_snapshot() {
        let original = json!({"token":"test","cursor":"old","rows":{"1":{}},"cards":[{}]});
        let mut item = original.clone();
        let result = sync(&mut item, &|path, body| {
            if path == "/liabilities/get" {
                return Ok(json!({"accounts":[]}));
            }
            if body["cursor"] == "old" {
                return Ok(
                    json!({"next_cursor":"one","has_more":true,"added":[],"modified":[],
                                 "removed":[{"transaction_id":"1"}]}),
                );
            }
            bail!("Interrupted");
        });
        assert!(result.is_err(), "A partial sync cannot be committed");
        assert_eq!(item, original);
    }

    #[test]
    fn checking_separates_posted_payroll_and_purchases() -> Result<()> {
        let mut item = json!({"id":"i","token":"test","checking":true});
        sync(&mut item, &|path, _| {
            if path == "/accounts/get" {
                return Ok(json!({"accounts":[
                    {"account_id":"bank","name":"Checking","subtype":"checking",
                     "balances":{"iso_currency_code":"USD","available":45.61}},
                    {"account_id":"save","name":"Savings","subtype":"savings",
                     "balances":{"iso_currency_code":"USD","current":102.25}},
                    {"account_id":"foreign","name":"Checking","subtype":"checking",
                     "balances":{"iso_currency_code":"CAD","available":456}}
                ]}));
            }
            assert_eq!(path, "/transactions/sync");
            let wages = json!({
                "transaction_id":"pay","account_id":"bank","amount":-100.10,
                "date":"2024-04-10","name":"Payroll","pending":false,
                "personal_finance_category":{"primary":"INCOME","detailed":"INCOME_WAGES"}
            });
            let mut salary = wages.clone();
            salary["transaction_id"] = json!("salary");
            salary["account_id"] = json!("save");
            let mut pending = wages.clone();
            pending["transaction_id"] = json!("pending");
            pending["pending"] = json!(true);
            Ok(
                json!({"next_cursor":"end","has_more":false,"modified":[],"removed":[],
                    "added":[wages,pending,salary,{
                        "transaction_id":"buy","account_id":"bank","amount":20.25,
                        "date":"2024-04-09","merchant_name":"Cafe","pending":false,
                        "personal_finance_category":{"primary":"FOOD_AND_DRINK"}
                    }]
                }),
            )
        })?;
        assert_eq!(list(&item["banks"]).len(), 1);
        assert_eq!(item["partial"], true);
        assert_eq!(item["banks"][0]["available"], 4561);
        assert_eq!(item["savings"][0]["current"], 10225);
        assert!(item["savings"][0]["available"].is_null());
        assert_eq!(
            item["deposits"],
            json!([{
                "bank":"i-bank","date":"2024-04-10","value":10010,"name":"Payroll"
            },{"bank":"i-save","date":"2024-04-10","value":10010,"name":"Payroll"}])
        );
        assert_eq!(
            item["expenses"],
            json!([{
                "account":"i-bank","date":"2024-04-09","value":2025,"id":"buy",
                "name":"Cafe","category":"FOOD_AND_DRINK"
            }])
        );
        Ok(())
    }

    #[test]
    fn exchange_is_checkpointed_before_retryable_sync_failure() -> Result<()> {
        let mut state = json!({"user":"u","items":[]});
        let call = |path: &str, body: Value| match path {
            "/link/token/create" => {
                assert_eq!(body["products"], json!(["transactions"]));
                Ok(json!({"link_token":"t","hosted_link_url":"https://secure.plaid.com/hl/test"}))
            }
            "/link/token/get" => Ok(json!({"link_sessions":[{"results":{
                "item_add_results":[{"public_token":"public"}]
            }}]})),
            "/item/public_token/exchange" => {
                assert_eq!(body["public_token"], "public");
                Ok(json!({"item_id":"i","access_token":"access"}))
            }
            "/accounts/get" => bail!("Offline"),
            _ => bail!("Unexpected request"),
        };
        start_link(&mut state, &json!({"name":"Bank","checking":true}), &call)?;
        let mut checkpoint = Value::Null;
        run(&mut state, &json!({"action":"finish"}), &call, |data| {
            checkpoint = data.clone();
            Ok(())
        })?;
        assert_eq!(checkpoint["items"][0]["token"], "access");
        assert_eq!(checkpoint["items"][0]["failed"], Value::Null);
        assert_eq!(checkpoint["link"], Value::Null);
        assert_eq!(state["items"][0]["failed"], "Offline");
        Ok(())
    }

    #[test]
    fn pending_login_is_replaced_only_after_success_and_consent() -> Result<()> {
        let mut state = json!({"user":"u","items":[{"id":"i","token":"private"}],"link":{"id":"i","token":"old"}});
        let mut request = json!({"name":"Other bank"});
        assert!(start_link(&mut state, &request, &|_, _| panic!("unexpected request")).is_err());
        request["replacePending"] = json!(true);
        assert!(start_link(&mut state, &request, &|_, _| bail!("Offline")).is_err());
        assert_eq!(state["link"]["token"], "old");
        start_link(&mut state, &request, &|_, body| {
            assert!(body.get("access_token").is_none());
            assert_eq!(body["products"], json!(["liabilities", "transactions"]));
            Ok(json!({"link_token":"new","hosted_link_url":"https://secure.plaid.com/hl/test"}))
        })?;
        assert!(state["link"]["id"].is_null());
        assert_eq!(state["link"]["name"], "Other bank");
        assert_eq!(state["items"][0]["token"], "private");
        Ok(())
    }

    #[test]
    fn account_selection_updates_existing_connection() -> Result<()> {
        let mut state = json!({"user":"u","items":[{"id":"i","token":"existing"}]});
        start_link(
            &mut state,
            &json!({"id":"i","selectAccounts":true}),
            &|_, body| {
                assert_eq!(body["update"]["account_selection_enabled"], true);
                assert_eq!(body["access_token"], "existing");
                assert!(body.get("products").is_none());
                Ok(json!({"link_token":"t","hosted_link_url":"https://secure.plaid.com/hl/test"}))
            },
        )?;
        assert_eq!(state["link"]["id"], "i");
        Ok(())
    }

    #[test]
    fn repair_reuses_token_and_disconnect_only_cleans_up_after_revocation() -> Result<()> {
        let mut state = json!({
            "user":"u","items":[{"id":"i","token":"access",
                "banks":[{"id":"i-bank"}],"cards":[{"id":"i-card"}]}],
            "selected":"i-bank","income":[{"bank":"i-bank"},{"bank":"manual"}],
            "overrides":{"i-card":{},"other":{}}
        });
        let request = json!({"action":"disconnect","id":"i"});
        start_link(&mut state, &request, &|_, body| {
            assert_eq!(body["access_token"], "access");
            assert_eq!(body["products"], Value::Null);
            Ok(json!({"link_token":"t","hosted_link_url":"https://secure.plaid.com/hl/test"}))
        })?;
        finish_link(&mut state, &|path, _| {
            assert_eq!(path, "/link/token/get");
            Ok(json!({"link_sessions":[{"finished_at":"2024-04-11T01:00:00Z"}]}))
        })?;
        assert_eq!(list(&state["items"]).len(), 1);
        let mut pending = state.clone();
        pending["pendingDisconnect"] = json!("i");
        let failed = run(&mut state, &request, &|_, _| bail!("Offline"), |data| {
            assert_eq!(data, &pending);
            Ok(())
        });
        assert!(failed.is_err(), "Revocation failure should be reported");
        assert_eq!(state, pending);
        run(
            &mut state,
            &request,
            &|path, body| {
                assert_eq!(path, "/item/remove");
                assert_eq!(body["access_token"], "access");
                Ok(json!({"request_id":"r"}))
            },
            |_| Ok(()),
        )?;
        assert_eq!(state["pendingDisconnect"], Value::Null);
        assert_eq!(state["items"], json!([]));
        assert_eq!(state["selected"], Value::Null);
        assert_eq!(state["income"], json!([{"bank":"manual"}]));
        assert_eq!(state["overrides"], json!({"other":{}}));
        Ok(())
    }

    #[test]
    fn failed_checkpoint_prevents_remote_revocation() {
        let original = json!({"items":[{"id":"i","token":"access"}]});
        let mut state = original.clone();
        let result = run(
            &mut state,
            &json!({"action":"disconnect","id":"i"}),
            &|_, _| panic!("Revoked access without saving the pending disconnect"),
            |_| bail!("Disk full"),
        );
        assert!(result.is_err(), "A failed save must stop the disconnect");
        assert_eq!(state, original);
    }

    #[test]
    fn lost_final_save_can_recover_only_the_pending_disconnect() -> Result<()> {
        let mut state = json!({
            "items":[{"id":"i","token":"access"},{"id":"j","token":"other"}],
            "link":{"id":"i","token":"repair"}
        });
        let request = json!({"action":"disconnect","id":"i"});
        let mut checkpoint = Value::Null;
        run(
            &mut state,
            &request,
            &|_, _| Ok(json!({"request_id":"r"})),
            |data| {
                checkpoint = data.clone();
                Ok(())
            },
        )?;
        assert_eq!(checkpoint["pendingDisconnect"], "i");
        assert_eq!(checkpoint["items"][0]["token"], "access");
        assert_eq!(state["link"], Value::Null);
        assert_eq!(state["items"], json!([{"id":"j","token":"other"}]));
        // Simulate a restart with only the pre-revocation checkpoint on disk.
        let blocked = run(
            &mut checkpoint,
            &json!({"action":"disconnect","id":"j"}),
            &|_, _| panic!("Revoked another item while a disconnect was pending"),
            |_| panic!("Overwrote the original checkpoint"),
        );
        assert!(
            blocked.is_err(),
            "Only the pending disconnect should be retried"
        );
        run(
            &mut checkpoint,
            &request,
            &|path, body| {
                assert_eq!(path, "/item/remove");
                assert_eq!(body["access_token"], "access");
                response_data(
                    StatusCode::BAD_REQUEST,
                    json!({"error_code":"ITEM_NOT_FOUND"}),
                )
            },
            |_| Ok(()),
        )?;
        assert_eq!(checkpoint, state);
        Ok(())
    }

    #[test]
    fn unconfirmed_removal_preserves_the_connection() -> Result<()> {
        let mut state = json!({"items":[{"id":"i","token":"access"}]});
        let request = json!({"action":"disconnect","id":"i"});
        for (status, data) in [
            (
                StatusCode::BAD_REQUEST,
                json!({"error_code":"ITEM_NOT_FOUND"}),
            ),
            (
                StatusCode::BAD_REQUEST,
                json!({"error_code":"INVALID_API_KEYS"}),
            ),
            (
                StatusCode::BAD_GATEWAY,
                json!({"error_code":"ITEM_NOT_FOUND"}),
            ),
            (StatusCode::OK, json!({"request_id":"r","removed":false})),
            (StatusCode::OK, json!({})),
        ] {
            let result = run(
                &mut state,
                &request,
                &|_, _| response_data(status, data.clone()),
                |_| Ok(()),
            );
            assert!(
                result.is_err(),
                "Removal was not confirmed for {status} {data}"
            );
            assert_eq!(state["items"][0]["token"], "access");
            assert_eq!(state["pendingDisconnect"], "i");
        }
        run(
            &mut state,
            &json!({"action":"sync"}),
            &|_, _| panic!("Refreshed a pending connection"),
            |_| Ok(()),
        )?;
        Ok(())
    }
}
