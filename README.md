# LedgerAhead

LedgerAhead is a read-only US credit card planner for Linux. Connect supported financial institutions through Plaid or enter accounts manually. Forecast checking balances, review spending, and estimate how much of your pay will remain after card payments, other bills, and savings contributions. It never schedules or sends payments.

![LedgerAhead with fictional accounts](docs/dashboard.png)

The original ClearDue vault directory, keyring identifiers and desktop ID are retained for compatibility. Existing users can unlock with their current passphrase.

## Start

Open **LedgerAhead** from your desktop application launcher. You can also run `ledgerahead` in a terminal. On first launch, set a unique vault passphrase of at least 14 characters. Save it in a password manager. There is no passphrase reset. Existing installations migrate when you set the passphrase.

1. Open **Accounts**. If you plan to connect real banks, choose **Settings** and select **Production** before entering your own data. Sandbox and Production have separate balances, schedules, and credentials. You can use either workspace manually without Plaid credentials.
2. Add a checking account using the amount available to spend today. Select the account that will pay your bills.
3. Add each card with its current balance, statement balance, minimum, and due date. Leave missing balances blank. Update manual entries when payments post and when a statement changes. Reset payments, credits, and reversals when starting a new statement.
4. Add expected net paychecks. Use **Every two weeks** for a 14-day cycle. For twice-monthly pay, add two monthly entries. Dates beyond the end of a short month fall on its last day. The forecast makes no weekend or holiday adjustment.
5. Check **Overview** for the lowest projected cash and the balance after each event. **Spending** shows categorized expenses. Use **Add expense** for manual cards. Expense records affect spending analysis only.

Press **Ctrl+1**, **Ctrl+2**, **Ctrl+3**, or **Ctrl+4** for Overview, Accounts, Spending, or Savings plan. Press **Esc** to dismiss a dialog.

Use **Lock** or **Ctrl+L** before stepping away. LedgerAhead locks after 15 minutes of inactivity by default, even when you switch windows. Change this in **Accounts → Settings → Auto-lock after inactivity**. The timer applies to both Sandbox and Production. It also listens for desktop lock and sleep notifications where available. Locking discards unsaved edits. An operation already underway can finish after locking. Unlock to resume a saved bank connection.

## Connect a bank

Start with a [Plaid Sandbox](https://plaid.com/docs/sandbox/) account. Live connections require approved Production access and the appropriate products. Check [product coverage](https://plaid.com/docs/institutions/) and your plan before linking. If a bank or card is unavailable through Plaid, add it manually.

1. In **Accounts → Settings**, select the workspace. Enter only the matching Plaid developer client ID and secret in the native settings window. Environment variables are ignored. Never enter a bank username, password, or verification code in LedgerAhead. Type secrets directly or use password manager auto-type because ordinary copies can persist in your desktop clipboard history. Leave both blank to retain credentials already saved for that workspace.
2. Select **Connect bank**. Give the connection a name and select either cards, checking and savings or just checking and savings. Use one connection per bank login. Linking the same accounts twice can double-count bills.
3. Choose **Open bank search in Plaid**. Sign in with Plaid or your institution in the system browser. Return to LedgerAhead and select **Finish connection**. For a different bank, use **Connect another bank**. For more accounts at the same bank, use **Choose accounts** next to that connection. **Resume bank login** only updates that bank.
4. Select your checking account for payments. The Overview checking forecast excludes hypothetical transfers. Savings plan models those transfers separately. If an account is missing after refreshing, use **Choose accounts** on the existing connection. Keep previously shared accounts selected. Use **Refresh** after Plaid finishes importing history. Enable automatic refresh if you want LedgerAhead to fetch linked accounts on startup when any import is at least 12 hours old.
5. In **Accounts**, select **Rename** next to a bank connection or individual linked account to set a private display name. It stays in the local vault across refreshes.
6. Use **Repair login** to restore an existing connection. **Disconnect** revokes the Plaid connection and removes its imported data, linked paychecks, and confirmations after you approve. If a disconnect is pending, retry it before removing credentials. Disconnect all banks and dismiss pending logins in that workspace before removing its saved Plaid credentials in Settings.

## Savings plan

In **Accounts → Expected paychecks**, choose where pay is deposited, including linked savings. Refresh after upgrading to detect qualifying wage deposits in savings. Check that existing paycheck entries have the right destination to avoid double counting.

Under **Savings plan**, select the source, name your savings or investment goal, enter a monthly amount and first contribution date, and reserve other bills due in the next 30 days. Update that reserve as bills post. A contribution leaves spendable cash even if its destination is another linked account. LedgerAhead does not schedule transfers. Preview changes before saving one plan per workspace.

The plan subtracts known dated card payments, other reserves and scheduled contributions from expected pay. Combined cash also includes starting balances. The checklist models moving only the checking shortfall from savings before each bill. A negative projected balance means the plan needs attention even if later pay covers that gap. Today’s pay and contributions are assumed posted. Short months use the last day, so the rolling 30-day window can include zero, one or two monthly transfers. Missing bills and future purchases can overstate what is left.

## Required expenses

In **Spending**, choose **Mark required** beside a posted transaction or an expanded finding. Choose Rent, Utilities, Insurance or Other required. Apply it once or to the same merchant name on that account. Individual exceptions take priority. Choose Flexible to undo. An optional review date brings the expense back to Spending when due, including for older charges still in history. This is an in-app reminder only.

Required charges remain in category totals and the collapsed Required expenses section. Repeat spending and subscription suggestions exclude them, while duplicate and monthly increase checks still run. These labels do not schedule future bills. Include upcoming costs outside card statements in the plan reserve.

## Payment history

Open **Payment history** beside a linked card in Overview or Accounts. Select **All linked cards** or **Checking withdrawals** to change the source. LedgerAhead reads posted transactions classified by Plaid as credit card payments from your existing vault, including earlier statements. History depends on the available import and transaction categories. Pending transactions and ordinary refunds are excluded. Opposite signs are flagged as possible reversals.

An equal amount posted within five calendar days is a possible match only when both sides have just one candidate. Checking withdrawals stay separate, including ambiguous or unmatched entries. History never changes your payment forecast.

## Interpret the forecast

- Current debt sums positive known credit balances. Known payments combine confirmed amounts and estimates. The forecast uses dated payments only. An unknown figure can make the projected balance too high.
- For ordinary statements the estimate subtracts posted payments and eligible credits and adds reversals. Linked accounts use card-side payments classified as credit card payments after statement close. Pending payments and the matching checking withdrawal do not count. Refunds are not automatically applied.
- Use **Verify** to enter an issuer-confirmed remaining amount or missing deadline. When Plaid omits a date, enter the next due date and check **Repeat monthly**. The app uses the last day of shorter months and prioritizes a date supplied by the bank. An unresolved past payment remains visible. A linked confirmation applies to the matching statement, due date, and detected payment total. Confirmations from earlier days trigger review. Incomplete history, failed connections, and records older than 36 hours also require review. Fetch time does not guarantee that the bank provided current data.
- The projection starts with today's available balance. Include today's deposits in that balance. Bills come before deposits on the same date. The horizon covers at least 30 days and extends through the last entered due date. Other withdrawals, earlier automatic payments, and future unlisted statements are excluded.
- Compare the result with each issuer, especially for cash advances, carried balances, installments, and returned payments. Keep issuer alerts enabled.

## Local analysis and storage

LedgerAhead suggests paychecks after three similar posted wage deposits from the same source and account. It uses the median deposit and looks for roughly biweekly or monthly intervals. Review the date and amount before adding a suggestion. The forecast ignores unapproved suggestions.

**Spending → Spending review** runs locally whenever the view updates. Review all accounts together or filter to one. Expand a finding to see its charges. It compares 30 days with the prior 30 and flags purchases above three times the prior category median when there are at least three prior charges. It highlights identical amounts at the same merchant within two days, including across accounts. These can be legitimate separate purchases. Three charges 26–35 days apart on one account can indicate a subscription or a price increase after two equal payments. For selected categories with purchases on at least three days, it estimates the cost of one fewer purchase using the merchant average. These examples can overlap. The review cannot see individual receipt items, change the forecast, or move money. No outside AI service receives your data.

Rust hosts a GTK 4 window with an embedded WebKitGTK interface. The app requires no local HTTP server or Node runtime. Plaid processes linked account data externally. The Rust backend keeps Plaid credentials and tokens in an AES-256-GCM encrypted vault under `$XDG_DATA_HOME/cleardue`, normally `~/.local/share/cleardue`. Argon2id combines your passphrase with a desktop keyring secret to protect the master key. Recovery requires the entire data directory including `vault.key`, the matching Secret Service keyring entry, and your passphrase. Keep backups private. Losing any of these can make your data unreadable.

LedgerAhead passes a validated temporary Plaid login link to a desktop portal helper through a pipe. Your browser or desktop may retain the URL. The app restricts crash dumps and clears sensitive buffers where possible. This cannot guarantee erasure of every memory copy or protect an unlocked session from malicious software.

## Build and verify

Use stable Rust, GTK 4.10 or later, WebKitGTK 6.0, libsecret with an unlocked Secret Service provider, an XDG desktop portal with OpenURI support, desktop-file-utils, and Make. JavaScript tests use Node 22 or newer. The isolated keyring test needs jq, D-Bus, and GNOME Keyring.

```sh
make test
cargo clippy --release --locked --all-targets --all-features -- -D warnings
LEDGERAHEAD_DESKTOP_TEST=1 bash tests/keyring.sh
make install
```

The desktop test opens a window with fictional accounts. The keyring test starts a disposable D-Bus session. The Plaid tests use fixtures. Close LedgerAhead and reopen it after installing an update.
