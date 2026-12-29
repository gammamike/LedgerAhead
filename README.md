# LedgerAhead

LedgerAhead is a read-only US credit card planner for Linux. It projects how much money will remain in one checking account after each bill and paycheck. It never schedules or sends payments.

![LedgerAhead on Omarchy with fictional accounts](docs/dashboard.png)

The original ClearDue vault directory, keyring identifiers and desktop ID are retained for compatibility. Existing users can unlock with their current passphrase.

## Start

Press **Super + Space**, search for **LedgerAhead**, and press Enter. You can also run `ledgerahead` in a terminal. On first launch, set a unique vault passphrase of at least 14 characters. Save it in a password manager. There is no passphrase reset. Existing installations migrate when you set the passphrase. Use **View demo** to explore fictional data. Closing the window discards demo changes.

1. Open **Accounts**. If you plan to connect real banks, choose **Settings** and select **Production** before entering your own data. Sandbox and Production have separate balances, schedules, and credentials. You can use either workspace manually without Plaid credentials.
2. Add a checking account using the amount available to spend today. Select the account that will pay your bills.
3. Add each card with its current balance, statement balance, minimum, and due date. Leave missing balances blank. Update manual entries when payments post and when a statement changes. Reset payments, credits, and reversals when starting a new statement.
4. Add expected net paychecks. Use **Every two weeks** for a 14-day cycle. For twice-monthly pay, add two monthly entries. Dates beyond the end of a short month fall on its last day. The forecast makes no weekend or holiday adjustment.
5. Check **Overview** for the lowest projected cash and the balance after each event. **Spending** shows categorized expenses. Use **Add expense** for manual cards. Expense records affect spending analysis only.

Press **Ctrl+1**, **Ctrl+2**, or **Ctrl+3** for Overview, Accounts, or Spending. Press **Esc** to dismiss a dialog.

Use **Lock** or **Ctrl+L** before stepping away. LedgerAhead locks after 15 minutes of inactivity by default, even when you switch windows. Change this in **Accounts → Settings → Auto-lock after inactivity**. The timer applies to Sandbox, Production, and demo mode. It also listens for desktop lock and sleep notifications where available. Locking discards unsaved edits. An operation already underway can finish after locking. Unlock to resume a saved bank connection.

## Connect a bank

Start with a [Plaid Sandbox](https://plaid.com/docs/sandbox/) account. Live connections require approved Production access and the appropriate products. Check [product coverage](https://plaid.com/docs/institutions/) and your plan before linking. Enter any missing cards manually, including Apple Card if you cannot link it.

1. In **Accounts → Settings**, select the workspace. Enter only the matching Plaid developer client ID and secret in the native settings window. Environment variables are ignored. Never enter a bank username, password, or verification code in LedgerAhead. Type secrets directly or use password manager auto-type because ordinary copies can persist in Omarchy clipboard history. Leave both blank to retain credentials already saved for that workspace.
2. Select **Connect bank**. Give the connection a name and select either cards and checking or checking only. Use one connection per bank login. Linking the same accounts twice can double-count bills.
3. Choose **Open Plaid login**. Sign in with Plaid or your institution in the system browser. Return to LedgerAhead and select **Finish connection**.
4. Select your funding account. Use **Refresh** after Plaid finishes importing history. Enable automatic refresh if you want LedgerAhead to fetch linked accounts on startup when any import is at least 12 hours old.
5. Use **Repair login** to restore an existing connection. **Disconnect** revokes the Plaid connection and removes its imported data, linked paychecks, and confirmations after you approve. If a disconnect is pending, retry it before removing credentials. Disconnect all banks and dismiss pending logins in that workspace before removing its saved Plaid credentials in Settings.

## Interpret the forecast

- Current debt sums positive known credit balances. Known payments combine confirmed amounts and estimates. The forecast uses dated payments only. An unknown figure can make the projected balance too high.
- For ordinary statements the estimate subtracts posted payments and eligible credits and adds reversals. Linked accounts use card-side payments classified as credit card payments after statement close. Pending payments and the matching checking withdrawal do not count. Refunds are not automatically applied.
- Use **Verify** to enter an issuer-confirmed remaining amount or missing deadline. A linked confirmation applies to the matching statement, due date, and detected payment total. Confirmations from earlier days trigger review. Incomplete history, failed connections, and records older than 36 hours also require review. Fetch time does not guarantee that the bank provided current data.
- The projection starts with today's available balance. Include today's deposits in that balance. Bills come before deposits on the same date. The horizon covers at least 30 days and extends through the last entered due date. Other withdrawals, earlier automatic payments, and future unlisted statements are excluded.
- Compare the result with each issuer, especially for cash advances, carried balances, installments, and returned payments. Keep issuer alerts enabled.

## Local analysis and storage

LedgerAhead suggests paychecks after three similar posted wage deposits from the same source and account. It uses the median deposit and looks for roughly biweekly or monthly intervals. Review the date and amount before adding a suggestion. The forecast ignores unapproved suggestions.

Spending compares the last 30 days with the previous 30. It flags purchases above three times the prior category median when there are at least three comparison charges. It looks for similar charges about a month apart at the same merchant on the same account. These are estimates. No outside AI service receives your data.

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
