import {
  day,
  shift,
  forecast,
  savingsProjection,
  cardIssues,
  paymentLog,
  applyDueDay,
  amount,
  reviewSpending,
  payroll,
  upcoming,
  transactions,
  stale,
  incompleteItem,
} from "./model.js";
const $ = (s) => document.querySelector(s),
  main = $("main"),
  modal = $("dialog");
const esc = (x) =>
  String(x ?? "").replace(/[&<>"']/g, (c) => "&#" + c.charCodeAt(0) + ";");
const money = (n) =>
  n == null
    ? "Unknown"
    : (n < 0 ? "−" : "") +
      "$" +
      (Math.abs(n) / 100).toLocaleString("en-US", {
        minimumFractionDigits: 2,
        maximumFractionDigits: 2,
      });
const date = (d) =>
  d
    ? new Date(d + "T12:00:00").toLocaleDateString("en-US", {
        month: "short",
        day: "numeric",
        ...(d.slice(0, 4) !== day().slice(0, 4) ? { year: "numeric" } : {}),
      })
    : "Unknown";
const stamp = (t) =>
  t
    ? new Date(t).toLocaleString("en-US", {
        month: "short",
        day: "numeric",
        hour: "numeric",
        minute: "2-digit",
      })
    : "Never";
const btn = (action, label, id = "", cls = "") =>
  `<button class="${cls}" data-do="${action}" data-id="${esc(id)}">${label}</button>`;
const tag = (text, color = "") =>
  `<span class="tag ${color}">${esc(text)}</span>`;
const row = (name, value) =>
  `<div class="row"><span>${name}</span><b>${value}</b></div>`;
let today = day();
const after = (n) => shift(today, n);
let s,
  tab = "overview",
  timer;
const attention = document.createElement("dialog");
document.body.append(attention);
function approve(question, label) {
  attention.innerHTML = `<form method="dialog"><h2>${esc(question)}</h2><div class="actions"><button value="cancel" autofocus>Cancel</button><button value="yes" class="primary">${label}</button></div></form>`;
  attention.returnValue = "";
  attention.showModal();
  return new Promise((resolve) => {
    attention.onclose = () => resolve(attention.returnValue === "yes");
  });
}
function note(message) {
  clearTimeout(timer);
  const t = $("#toast");
  t.textContent = message;
  t.hidden = false;
  timer = setTimeout(() => (t.hidden = true), 6500);
}
async function api(action, extra = {}) {
  const busy = document.body.classList.contains("busy");
  if (busy && action !== "lock")
    throw Error("Wait for the current request to finish.");
  document.body.classList.add("busy");
  try {
    const result = await window.ledgerahead({ action, ...extra });
    if (result.error) throw Error(result.error);
    return result;
  } finally {
    if (!busy) document.body.classList.remove("busy");
  }
}
async function init() {
  try {
    s = await api("get");
    render();
    if (
      s.refreshOnOpen &&
      s.ready &&
      s.items.some(
        (i) =>
          i.id !== s.pendingDisconnect &&
          (!i.updated || Date.now() - i.updated >= 12 * 3600000),
      )
    ) {
      try {
        s = await api("sync");
        render();
      } catch (error) {
        note(error.message);
      }
    }
  } catch (error) {
    $("#mode").textContent = "";
    main.innerHTML = `<section class="welcome"><h1>Couldn’t open your workspace</h1><p>${esc(error.message)}</p>${btn("retry", "Try again", "", "primary")}</section>`;
  }
}
async function save(data, override) {
  const { cards, banks, income, manualExpenses, selected, revision } = data;
  s = await api("save", {
    data: { cards, banks, income, manualExpenses, selected, revision },
    override,
  });
  modal.close();
  render();
}
function title(name, sub, actions = "") {
  return `<div class="heading"><div><h1>${name}</h1><div class="muted">${sub}</div></div><div class="actions">${actions}</div></div>`;
}
function graph(f) {
  if (f.low == null)
    return "<p>Select a checking account with an available balance to see the projection.</p>";
  const days = (d) => (Date.parse(d) - Date.parse(today)) / 86400000;
  const points = [
    { date: today, balance: f.bank.available, name: "Opening balance" },
    ...f.events,
    {
      date: f.end,
      balance: f.events.at(-1)?.balance ?? f.bank.available,
      name: "Ending balance",
    },
  ];
  const max = Math.max(...points.map((p) => p.balance), 100),
    min = Math.min(f.low, 0);
  const x = (d) => 62 + (days(d) / days(f.end)) * 578,
    y = (v) => 15 + (132 * (max - v)) / (max - min);
  const path = points
    .map((p, i) =>
      i ? "H" + x(p.date) + "V" + y(p.balance) : "M62 " + y(p.balance),
    )
    .join(" ");
  return `<svg class="chart" viewBox="0 0 665 186" role="img" aria-label="Projected available cash by date"><defs><linearGradient id="fill" x2="0" y2="1"><stop stop-color="#63e6bd" stop-opacity=".35"/><stop offset="1" stop-color="#63e6bd" stop-opacity="0"/></linearGradient></defs>
 ${[0, 0.33, 0.66, 1]
   .map((t) => {
     const v = max - (max - min) * t;
     return `<path d="M62 ${y(v)}H640" stroke="#ffffff26" stroke-dasharray="4 4"/><text x="52" y="${y(v) + 4}" text-anchor="end">${Math.round(v / 100).toLocaleString("en-US", { style: "currency", currency: "USD", maximumFractionDigits: 0, notation: "compact", maximumSignificantDigits: 2 })}</text>`;
   })
   .join("")}
 ${min < 0 ? `<path d="M62 ${y(0)}H640" stroke="#ff967a"/>` : ""}
 <path d="${path}V150H62Z" fill="url(#fill)"/><path d="${path}" fill="none" stroke="#6be6bb" stroke-width="3"/>
 ${points.map((p) => `<circle cx="${x(p.date)}" cy="${y(p.balance)}" r="4.5" fill="${p.balance < 0 ? "#ff967a" : "#83f2cc"}" stroke="#133335" stroke-width="2"><title>${esc(p.name)} · ${date(p.date)} · ${money(p.balance)}</title></circle>`).join("")}
 ${[0, 1, 2, 3, 4].map((i) => `<text x="${62 + i * 144.5}" y="178" text-anchor="middle">${i ? date(after(Math.round((days(f.end) * i) / 4))).split(",")[0] : "Today"}</text>`).join("")}</svg>`;
}
function freshness(a) {
  return (
    esc(
      a.failed ||
        (a.empty
          ? "No supported accounts"
          : a.partial
            ? "Partial history"
            : stale(a)
              ? "Stale"
              : "Updated"),
    ) +
    " · " +
    stamp(a.updated)
  );
}
function renameButton(account) {
  return btn("rename", "Rename", account.id, "link");
}

function renameAccount(action, id) {
  const connection = action === "renameConnection";
  const records = connection ? s.items : [...s.banks, ...s.savings, ...s.cards];
  const record = records.find(a => a.id === id);
  if (!record) return;
  const revision = s.revision;
  modal.innerHTML = `<form><h2>Rename ${connection ? "connection" : "account"}</h2>
    <label>Display name<input name="nickname" maxlength="80" required autocomplete="off"></label>
    <p>Only the name in LedgerAhead changes. Your bank connection stays active.</p>
    <div class="actions">${record.originalName ? '<button type="button" id="original">Use bank name</button>' : ""}
    <button type="button" id="close">Cancel</button><button class="primary">Save</button></div></form>`;
  const input = modal.querySelector("input");
  input.value = record.name;
  if ($("#original")) $("#original").onclick = () => { input.value = record.originalName; };
  $("#close").onclick = () => modal.close();
  modal.querySelector("form").onsubmit = async (event) => {
    event.preventDefault();
    s = await api(action, {id, revision, name: input.value.trim()});
    modal.close();
    render();
  };
  modal.showModal();
  input.select();
}

function depositAccounts() { return [...s.banks, ...s.savings]; }

function savingsSection() {
  if (!s.savings.length) return "";
  return `<section><h2>Savings</h2><p>Card payments come from checking. Use Savings plan to see what to transfer.</p>${s.savings.map((a) =>
    row(esc(a.name) + "<small>" + freshness(a) + "</small>",
      money(a.available ?? a.current) + "<small>" +
      (a.available != null ? "Available" : a.current != null ? "Current balance" : "Balance unavailable") + "</small>" + renameButton(a))
  ).join("")}</section>`;
}

function coverageNotice(f) {
  if (!f.incomplete) return "";
  const lines = [];
  for (const item of s.items.filter(incompleteItem)) {
    const action = item.failed ? "Connection failed. Check Accounts." :
      item.empty ? "No supported accounts shared. Choose accounts in Accounts." :
      item.partial ? "Transaction history incomplete. Refresh again later." : "Refresh in Accounts.";
    lines.push(esc(item.name) + " · " + action);
  }
  if (!f.bank) lines.push("Choose a checking account in Accounts.");
  else if (stale(f.bank) || f.bank.available == null) lines.push("Update the available checking balance.");
  if (!s.cards.length) lines.push("Add a card.");
  for (const c of s.cards) {
    const issues = cardIssues(c, today);
    if (issues.length) lines.push(esc(c.name) + " · " + issues.join(" ") + " " +
      btn("cards", c.linked ? "Verify" : "Edit", c.id, "link"));
  }
  return `<section class="alert"><b>Check these details before relying on your forecast</b>${lines.map(line => "<div>" + line + "</div>").join("")}</section>`;
}

function cardDetails(c, field) {
  const payments = !c.issue ? "Cannot detect payments without a statement closing date." :
    c.partial ? "Payment history is incomplete." :
    "Detected payments since " + date(c.issue) + " · " + money(c.paid);
  return `<p><b>${esc(c.name)}</b><br>
    ${c.statement == null ? "Plaid did not return a statement balance." : "Statement balance · " + money(c.statement)}<br>
    ${c.manualDue || !c.due ? "Plaid did not return a due date." : "Due · " + date(c.due)}<br>
    ${payments}</p>` + (!c.due || c.manualDue ?
    field("due", "Next payment due date", "date") +
    `<label><input name="monthlyDue" type="checkbox" ${c.dueDay || !c.due ? "checked" : ""}> Repeat monthly${c.dueDay ? " (day " + c.dueDay + ")" : ""}</label>
     <p>Choose the date on your statement. Short months use their last day. A date from your bank takes priority. If statement details are missing, confirm the previous payment before advancing.</p>`
    : "");
}

function showPayments(id) {
  const log = paymentLog(s);
  const cards = s.cards.filter(c => c.linked);
  modal.innerHTML = `<div class="payment-log">
    <div class="row"><h2>Payment history</h2><button id="close">Close</button></div>
    <label>Show<select id="payment-scope">
      <option value="">All linked cards</option>
      ${cards.map(c => `<option value="${esc(c.id)}">${esc(c.name)}</option>`).join("")}
      <option value="checking">Checking withdrawals</option>
    </select></label>
    <p id="payment-info"></p><div id="payment-rows"></div>
    <small>Possible matches have a unique amount and posting dates within five days. History never changes your forecast.</small>
  </div>`;
  const scope = $("#payment-scope");
  scope.value = id || (cards.length ? "" : "checking");
  function draw() {
    const bank = scope.value === "checking";
    const rows = log.filter(p => bank ? !p.card : p.card && (!scope.value || p.account === scope.value));
    const recent = rows.find(p => !p.reversal);
    const info = bank ? "Checking entries can also appear on a card. Unmatched withdrawals are kept separate."
      : "Posted payments reported by the card. Switch to checking withdrawals to review the other side.";
    $("#payment-info").textContent = info + (s.items.some(incompleteItem) ? " History may be incomplete. Refresh in Accounts." : "");
    $("#payment-rows").innerHTML = (recent ?
      `<div class="payment-latest"><small>Last posted ${bank ? "withdrawal" : "payment"} · ${date(recent.date)}</small><strong>${money(recent.amount)}</strong> · ${esc(recent.name)}</div>` : "") +
      (rows.map(p => `<div class="row payment-record">
        <div><b>${date(p.date)}</b> · ${esc(p.name)}
          <small>${esc(p.description || "Card payment")}</small>
          ${p.possible ? `<small>Possible match · ${esc(p.possible.name)} · ${date(p.possible.date)}</small>` : ""}
        </div><div>${money(p.amount)}<small>${p.reversal ? "Possible reversal" : bank ? "Withdrawal" : "Payment"}</small></div>
      </div>`).join("") || "<p>No posted card payments identified in this import. Try Refresh in Accounts or check the other source.</p>");
  }
  scope.onchange = draw;
  $("#close").onclick = () => modal.close();
  draw();
  modal.showModal();
}

function planSummary() {
  if (!s.plan) return "";
  const p = savingsProjection(s, s.plan, today);
  const detail = p.unavailable ? "Check funding accounts" :
    (p.gap || p.warnings.length ? "Needs review · " : "") +
    money(p.left) + " of upcoming pay left after listed bills and contributions";
  return `<section class="row"><div><h2>${esc(s.plan.destination)} · Savings plan</h2><small>${detail}</small></div>${btn("plan", "View plan ↗")}</section>`;
}

function plan() {
  const bank = s.banks.find(b => b.id === s.selected);
  const heading = title("Savings plan", "Next 30 days · Forecast only", btn("accounts", "Manage paychecks"));
  if (!bank) return heading + "<section>Select a checking account in Accounts to start planning.</section>";
  const p = s.plan || {source:s.savings[0]?.id || "", destination:"Savings goal", amount:0, other:0, date:shift(today,1)};
  const missing = p.source && !s.savings.some(a => a.id === p.source);
  return heading + `<section><form id="goal">
    <div class="row"><h2>Monthly contribution</h2><small>Cards paid from ${esc(bank.name)}</small></div>
    <div class="fields">
      <label>Fund transfers from<select name="source" required>
      ${missing ? '<option value="" selected disabled>Choose a new funding account</option>' : ""}
      ${s.savings.map(a => `<option value="${esc(a.id)}" ${a.id === p.source ? "selected" : ""}>${esc(a.name)} · Savings</option>`).join("")}
      <option value=":checking" ${!p.source ? "selected" : ""}>Checking only · ${esc(bank.name)}</option></select></label>
      <label>Destination or goal<input name="destination" required maxlength="80" value="${esc(p.destination)}"></label>
      <label>Monthly amount ($)<input name="amount" required type="number" min="0" max="999999999" step=".01" placeholder="0.00" value="${p.amount / 100}"></label>
      <label>First transfer date<input name="date" required type="date" min="1900-01-01" max="2100-12-31" value="${esc(p.date)}"></label>
      <label>Other bills to reserve now ($)<input name="other" type="number" min="0" max="999999999" step=".01" value="${p.other / 100}"></label>
    </div>
    <p>Enter only bills outside your card statements. Today’s pay and contributions are assumed to be in your balances. Monthly transfers repeat on the chosen day or the last day of a shorter month.</p>
    <div class="actions"><button class="primary">Save plan</button>${s.plan ? '<button type="button" id="clear-plan">Remove plan</button>' : ""}<small id="plan-status"></small></div>
  </form></section><div id="projection" aria-live="polite"></div>`;
}

function project(p) {
  const f = savingsProjection(s, p, today);
  if (f.unavailable) return '<p class="alert">Select accounts with known balances to see your projection.</p>';
  const sign = f.left < 0 ? "More than upcoming pay" : "Pay left after bills and savings";
  const warnings = [...f.warnings];
  if (f.gap) warnings.unshift(`Projected ${f.gap.account} shortfall of ${money(f.gap.amount)} on ${date(f.gap.date)}. Later deposits cannot cover an earlier shortfall.`);
  const stat = (label, n) => `<div><div class="label">${label}</div><strong>${money(n)}</strong></div>`;
  return `${warnings.length ? '<section class="alert"><b>Estimate needs review</b>' + warnings.map(w => "<div>" + esc(w) + "</div>").join("") + "</section>" : ""}
    <section class="stats">${stat("Expected pay", f.pay)}${stat("Cards + other bills", f.cards + p.other)}${stat("Contributions", f.invested)}${stat(sign, Math.abs(f.left))}</section>
    <section><h2>Projected cash through ${date(f.end)}</h2>
    ${row(esc(f.bank.name) + " · Checking", money(f.checking))}
    ${f.source ? row(esc(f.source.name) + " · Savings", money(f.savings)) : ""}
    ${row("Combined cash including starting balances", money(f.cash))}
    <p>Only listed payments, paychecks and reserves count. Future statements and everyday purchases are excluded. No money moves automatically.</p></section>
    <section class="cards"><div class="row"><h2>Transfer checklist &amp; cash flow</h2></div>
    <div class="table"><table><thead><tr><th>Date</th><th>Activity</th><th>Amount</th><th>Checking</th>${f.source ? "<th>Savings" : ""}</tr></thead>
    <tbody>${f.steps.map(e => `<tr><td>${date(e.date)}</td><td>${esc(e.name)}<small>${e.kind === "move" ? "Transfer manually before payment" : e.kind === "goal" ? "Planned contribution" : e.kind === "pay" ? "Pay → " + (e.toSavings ? "savings" : "checking") : "Bill from checking"}</small></td><td>${money(e.value)}</td><td>${money(e.checking)}</td>${f.source ? "<td>" + money(e.savings) + "</td>" : ""}</tr>`).join("")}</tbody></table></div>
    <p>Transfer enough to cover each checking shortfall before the bill is due. Bills and contributions come before same-day pay. Internal transfers are counted once between accounts.</p></section>`;
}

function bindPlan() {
  const form = $("#goal");
  const inputs = form.elements;
  function readPlan() {
    return {source:inputs.source.value === ":checking" ? "" : inputs.source.value,
      destination:inputs.destination.value.trim(), date:inputs.date.value,
      amount:Math.round(inputs.amount.valueAsNumber * 100),
      other:Math.round(Number(inputs.other.value) * 100)};
  }
  function preview() {
    $("#projection").innerHTML = form.checkValidity() ? project(readPlan()) : "<p>Complete the plan to see your projection.</p>";
  }
  form.oninput = () => { $("#plan-status").textContent = "Unsaved preview"; preview(); };
  form.onsubmit = async event => {
    event.preventDefault();
    s = await api("savePlan", {plan:readPlan(), revision:s.revision});
    render();
    note("Plan saved. No transfers scheduled.");
  };
  if ($("#clear-plan")) $("#clear-plan").onclick = async () => {
    if (!(await approve("Remove this plan? Your accounts and paychecks will stay in place.", "Remove plan"))) return;
    s = await api("savePlan", {plan:null, revision:s.revision});
    render();
  };
  $("#plan-status").textContent = s.plan ? "Saved" : "Preview only";
  preview();
}

function overview() {
  if (!s.banks.length && !s.cards.length && !s.items.length) {
    return (
      title("Payment overview", date(today) + " · Private workspace") +
      `<section class="dark welcome"><h1>Plan your next card payment</h1><p>Add your available checking balance and a card statement to see how much cash you’ll have after each bill.</p><div class="actions">${btn("banks", "+ Add checking")}${btn("cards", "+ Add card")}</div></section>
      <section class="row"><div><h2>Import balances and posted transactions</h2><small>Connect through Plaid or keep entering amounts by hand. LedgerAhead never sends payments.</small></div>${btn("accounts", s.link ? "Finish setup" : "Manage accounts ↗")}</section>`
    );
  }
  const f = forecast(s),
    total = f.confirmed + f.estimated;
  const stat = (label, value, sub) =>
    `<div><div class="label">${label}</div><strong>${value}</strong><small>${sub}</small></div>`;
  const status =
    f.low < 0 ? "Shortfall" : f.incomplete ? "Needs review" : "Covered";
  return (
    title(
      "Payment overview",
      "Read-only planner · " + date(today),
      (s.banks.length
        ? btn("income", "+ Paycheck")
        : btn("banks", "+ Add checking")) +
        btn("cards", "+ Add card", "", "primary"),
    ) +
    `<section class="stats">${stat("Checking available", money(f.bank?.available), btn("accounts", esc(f.bank?.name || "Choose checking") + " ↗", "", "link"))}
 ${stat("Known payments", s.cards.some((c) => amount(c) != null) ? money(total) : "Unknown", money(f.confirmed) + " confirmed · " + money(f.estimated) + " estimated")}
 ${stat("Current debt", s.cards.some((c) => c.current != null) ? money(f.debt) : "Unknown", s.cards.filter((c) => c.current == null).length + " unknown balances")}
 ${stat("Lowest projected cash", money(f.low), tag(status, status === "Covered" ? "good" : "warn"))}</section>
 ${coverageNotice(f)}
 ${planSummary()}
 ${savingsSection()}
 <div class="split"><section class="dark"><div class="row"><h2>Checking forecast</h2><span>Through ${date(f.end)}</span></div>${graph(f)}<small>Checking only, before manual transfers. See Savings plan for pay deposited into savings.</small></section>
 <section class="schedule"><div class="row"><h2>Upcoming activity</h2>${btn("accounts", "Manage ↗", "", "link")}</div><div class="scroll">${f.events.map((e) => `<div class="event"><b class="${e.value > 0 ? "plus" : "minus"}">${e.value > 0 ? "↙" : "↗"}</b><div>${esc(e.name)}<small>${date(e.date)}</small></div><div>${e.value > 0 ? "+" : ""}${money(e.value)}<small>After ${money(e.balance)}</small></div></div>`).join("") || "<p>No dated payments or deposits yet.</p>"}</div></section></div>
 <section class="cards"><div class="row"><h2>Credit cards <span>${s.cards.length}</span></h2><div class="actions">${s.items.length ? btn("payments", "Payment history") : ""}${btn("accounts", "Manage accounts ↗", "", "link")}</div></div>
 <div class="table"><table><thead><tr>${["Card", "Due date", "Current balance", "Statement", "Minimum", "Remaining", ""].map((t) => "<th>" + t + "</th>").join("")}</tr></thead><tbody>
 ${[...s.cards]
   .sort((a, b) => (a.due || "z").localeCompare(b.due || "z"))
   .map(
     (c, i) =>
       `<tr><td><div class="identity"><i class="card c${i % 4}"></i><div>${esc(c.name)}<small>${freshness(c)}</small>${c.linked ? btn("payments", "Payment history", c.id, "link") : ""}</div></div></td><td>${date(c.due)}${c.manualDue && c.due ? "<small>" + (c.dueDay ? "Monthly estimate" : "Entered manually") + "</small>" : ""}${c.overdue || (c.due < today && amount(c) !== 0) ? tag("Check overdue", "warn") : ""}</td><td>${money(c.current)}</td><td>${money(c.statement)}</td><td>${money(c.minimum)}</td><td><b>${money(amount(c))}</b><small>${c.confirmed != null ? (c.checked === today ? "Confirmed " : "Recheck · ") + date(c.checked) : amount(c) == null ? "Verify with issuer" : "Estimated"}</small></td><td>${btn("cards", c.linked ? "Verify" : "Edit", c.id, "link")}</td></tr>`,
   )
   .join(
     "",
   )}</tbody></table></div>${s.cards.length ? "" : "<p>Add your first statement or connect a bank in Accounts.</p>"}</section>
 <p>Verify estimates with your issuer, especially for carried balances, installments or cash advances. LedgerAhead never sends payments.</p>`
  );
}
const repeats = { once: "Once", 14: "Every two weeks", monthly: "Monthly" };
function pendingLogin() {
  if (!s.link) return "";
  const isNew = s.linkKind === "new";
  const title = isNew ? "Connect a new bank" : s.linkKind === "select" ? "Choose accounts" : "Update connection";
  const hint = isNew
    ? "Search for the bank in Plaid and sign in."
    : "This login only updates the existing bank. To link a different institution, use Connect another bank.";
  return `<section><h2>${title} · ${esc(s.linkName || "Pending login")}</h2>
    <p>${hint} If you already signed in, select Finish connection below.</p>
    <div class="actions">${btn("open", isNew ? "Open bank search in Plaid ↗" : "Resume bank login ↗")}
    ${btn("finish", "Finish connection", "", "primary")} ${btn("cancel", "Dismiss login")}</div>
    <small>Dismissing this login leaves linked accounts connected.</small></section>`;
}

function replaceLogin() {
  return !s.link || approve(
    "Replace the unfinished login for " + (s.linkName || "this bank") +
    "? If you already signed in, cancel and select Finish connection first. Existing accounts will stay linked.",
    "Replace login",
  );
}

function accounts() {
  const offers = payroll(s, today);
  return (
    title(
      "Accounts & income",
      "Plaid · " +
        esc(s.env) +
        (s.refreshOnOpen
          ? " · Refresh on launch enabled."
          : " · Refresh manually for new data."),
      btn("settings", "Settings") +
        (s.items.some((i) => i.id !== s.pendingDisconnect)
          ? btn("sync", "↻ Refresh")
          : "") +
        (s.ready
          ? btn("connect", s.items.length ? "Connect another bank" : "Connect bank", "", "primary")
          : ""),
    ) +
    "<small>Press Ctrl+L to lock LedgerAhead. Change the inactivity timer in Settings. The default is 15 minutes.</small>" +
    (!s.ready
      ? '<p class="alert">To connect a bank, enter Plaid credentials in Settings. You can add accounts and statements manually at any time.</p>'
      : "") +
    pendingLogin() +
    (s.items.length
      ? `<section class="row"><div><h2>Refresh on launch</h2><small>Fetch linked accounts if the last update was at least 12 hours ago.</small></div>${btn("refreshPreference", s.refreshOnOpen ? "Disable automatic refresh" : "Enable automatic refresh")}</section>`
      : "") +
    s.items
      .map(
        (i) =>
          `<section class="row"><div>${esc(i.name)}<small>${freshness(i)}</small></div><div class="actions">${btn("renameConnection", "Rename", i.id, "link")}${i.id === s.pendingDisconnect ? "" : btn("chooseAccounts", "Choose accounts", i.id) + btn("repair", "Repair login", i.id)}${s.pendingDisconnect ? "" : btn("disconnect", "Disconnect", i.id, "danger")}</div></section>`,
      )
      .join("") +
    `<section><div class="row"><h2>Checking accounts</h2>${btn("banks", "+ Add checking")}</div><p>Choose one account to fund every bill. Use the balance available to spend today.</p>
 ${s.banks.map((b) => row(esc(b.name) + "<small>" + freshness(b) + "</small>", money(b.available) + " " + (b.id === s.selected ? tag("Selected", "good") : btn("select", "Select", b.id)) + (b.linked ? renameButton(b) : btn("banks", "Edit", b.id, "link")))).join("")}</section>
 ${savingsSection()}
 <section><div class="row"><h2>Expected paychecks</h2>${btn("income", "+ Paycheck")}</div><p>For twice-monthly pay, add two monthly entries. Choose the account that receives your pay. Today’s deposits should already be in its balance.</p>
 ${s.income.map((p) => row(esc(p.name) + " · " + esc(depositAccounts().find((b) => b.id === p.bank)?.name || "Account unavailable") + "<small>From " + date(p.date) + " · " + repeats[p.repeat] + "</small>", money(p.value) + btn("income", "Edit", p.id, "link"))).join("")}</section>
 ${offers.length ? `<section><h2>Possible paychecks</h2><p>Based on the dates and median amount of three similar deposits. Review the schedule before saving it to your forecast.</p>${offers.map((p, i) => row(esc(p.name) + " · " + esc(depositAccounts().find((b) => b.id === p.bank).name) + "<small>" + repeats[p.repeat] + " · Next " + date(upcoming(p, today)) + "</small>", money(p.value) + btn("suggest", "Review", i, "link"))).join("")}</section>` : ""}
 <section><div class="row"><h2>Credit cards</h2>${btn("cards", "+ Add card")}</div>
 ${s.cards.map((c) => row(esc(c.name) + "<small>" + freshness(c) + "</small>", money(c.current) + (c.linked ? btn("payments", "Payment history", c.id, "link") + renameButton(c) : "") + btn("cards", c.linked ? "Verify" : "Edit", c.id, "link"))).join("")}</section>`
  );
}
const category = (v) => esc(v.toLowerCase().replaceAll("_", " "));
function expenseButton(t) {
  return btn("classify", t.required ? esc(t.rule.kind) + " · Edit" : "Mark required",
    JSON.stringify([t.account, t.id]), "link");
}

function classify(id) {
  const [account, tx] = JSON.parse(id);
  const t = transactions(s).find(x => x.account === account && x.id === tx);
  if (!t) return;
  const kinds = ["Rent", "Utilities", "Insurance", "Other required", "Flexible"];
  modal.innerHTML = `<form><h2>Required expense</h2><p>${esc(t.name)} · ${money(t.value)} · ${esc(t.accountName)}</p>
    <div class="fields"><label>Expense type<select name="kind">${kinds.map(k =>
      `<option ${t.rule?.kind === k || (!t.rule && k === "Other required") ? "selected" : ""}>${k}</option>`).join("")}</select></label>
    <label>Apply to<select name="scope"><option value="one">This transaction</option>
    <option value="all" ${t.rule?.merchant ? "selected" : ""}>This merchant on this account</option></select></label>
    <label>Review again (optional)<input type="date" name="review" value="${esc(t.rule?.review)}"></label></div>
    <p>Merchant rules cover past and future charges under this name. Required expenses stay in totals. You’ll still see possible duplicates and recurring price increases. Choose Flexible to restore ordinary suggestions.</p>
    <div class="actions"><button type="button" id="close">Cancel</button><button class="primary">Save</button></div></form>`;
  $("#close").onclick = () => modal.close();
  modal.querySelector("form").onsubmit = async event => {
    event.preventDefault();
    const fields = event.target.elements;
    const search = $("#search").value;
    s = await api("markExpense", {account, id:tx, revision:s.revision,
      all:fields.scope.value === "all", kind:fields.kind.value, review:fields.review.value});
    modal.close();
    render();
    $("#search").value = search;
    ledger();
    note("Expense preference saved.");
  };
  modal.showModal();
}

function requiredSection(report) {
  if (!report.required.length) return "";
  const total = report.required.reduce((sum, t) => sum + t.value, 0);
  return `<details class="required"><summary>Required expenses · ${money(total)} included in spending</summary>
    <p>Review these costs when a lease or contract renews. Marking them here does not add bills to your forecast.</p>
    ${report.required.map(t => row(esc(t.name) + "<small>" + date(t.date) + " · " + esc(t.accountName) +
      (t.rule.review ? " · Review " + date(t.rule.review) : "") + "</small>", money(t.value) + expenseButton(t))).join("")}</details>`;
}

function ledger(limit = 50) {
  const rows = transactions(s, $("#search").value).filter(t => !reviewAccount || t.account === reviewAccount);
  $("#resultCount").textContent = rows.length;
  $("#ledger").innerHTML = rows.length
    ? `<table><thead><tr><th>Merchant</th><th>Posted</th><th>Category</th><th>Account</th><th>Amount</th><th></th></tr></thead><tbody>
    ${rows
      .slice(0, limit)
      .map(
        (t) =>
          `<tr><td>${esc(t.name)}</td><td>${date(t.date)}</td><td class="capitalize">${category(t.category)}</td><td>${esc(t.accountName)}</td><td>${money(t.value)}</td><td>${expenseButton(t)}${t.manual ? btn("manualExpenses", "Edit", t.id, "link") : ""}</td></tr>`,
      )
      .join("")}
    </tbody></table>${rows.length > limit ? btn("more", "Show more", limit + 50) : ""}`
    : "<p>No matching transactions.</p>";
}
let reviewAccount = "";
function reviewPanel(report, accounts) {
  const {duplicates, increases, unusual, medians, savings, recurring} = report;
  const findings = [];
  function finding(label, text, entries) {
    findings.push(`<details><summary><b>${label}</b> · ${esc(entries[0].name)}
      <small>${text}</small></summary>${entries.map(t => row(
        esc(t.accountName) + "<small>" + date(t.date) + " · " + category(t.category) + "</small>",
        money(t.value) + expenseButton(t))).join("")}</details>`);
  }
  for (const {entries, extra} of duplicates) {
    finding("Possible duplicate", `${entries.length} charges of ${money(entries[0].value)} within two days. Check receipts for ${money(extra)} in repeat charges.`, entries);
  }
  for (const {entries, change} of increases) {
    finding("Monthly charge increased", `Up ${money(change)} from ${money(entries[1].value)} after two equal charges. Check the renewal price.`, entries);
  }
  for (const t of unusual) {
    finding("Unusually large purchase", `${money(t.value)} against a prior 30-day median of ${money(medians.get(t.category))} for ${category(t.category)}.`, [t]);
  }
  const reminders = new Set();
  for (const t of report.reminders) {
    if (reminders.has(t.rule)) continue;
    reminders.add(t.rule);
    finding("Review due", esc(t.rule.kind) + " · Check renewal terms or set a new review date.", [t]);
  }
  const flags = findings.length;
  for (const {entries, total, average} of savings.slice(0, 3)) {
    finding("One fewer visit", `${money(total)} across ${entries.length} purchases. Skipping one average purchase could save ${money(average)} over 30 days.`, entries);
  }
  for (const t of recurring) {
    finding("Possible monthly payment", `${money(t.value)} per month would cost ${money(t.value * 12)} a year. Check whether you still use it.`, report.cycles.get(t));
  }
  return `<section class="review"><div class="row"><h2>Spending review</h2>
    <label>Review scope<select id="review-account"><option value="">All accounts</option>
    ${accounts.map(a => `<option value="${esc(a.id)}" ${a.id === reviewAccount ? "selected" : ""}>${esc(a.name)}</option>`).join("")}</select></label></div>
    <p>${flags ? flags + (flags === 1 ? " flag" : " flags") + " to check." : "No unusual charges flagged in the available data."}
    ${findings.length ? "Expand an item to see its transactions." : "More history can reveal patterns."} This review runs on your device.</p>
    ${findings.slice(0, flags).join("")}
    ${findings.length > flags ? "<h2>Ways to save</h2>" + findings.slice(flags).join("") : ""}
    ${requiredSection(report)}
    <small>Matching charges can be intentional. Savings examples can overlap. No changes are made to your accounts or forecast.</small></section>`;
}

function insights() {
  const accounts = [...s.banks, ...s.cards];
  if (!accounts.some(a => a.id === reviewAccount)) reviewAccount = "";
  const purchases = transactions(s);
  const report = reviewSpending(purchases.filter(t => !reviewAccount || t.account === reviewAccount), today);
  const { groups } = report;
  const {previous, large, frequent} = report.flexible;
  const total = groups.reduce((n, g) => n + g[1], 0);
  const delta = report.flexible.groups
    .filter(([k, v]) => previous[k] && v > previous[k])
    .sort(([a, x], [b, y]) => y - previous[b] - x + previous[a])[0];
  const charges = (list) =>
    list
      .map((t) =>
        row(
          esc(t.name) +
            "<small>" +
            date(t.date) +
            " · " +
            category(t.category) +
            "</small>",
          money(t.value),
        ),
      )
      .join("");
  const manual = s.cards.some((c) => !c.linked);
  return (
    title(
      "Spending",
      "Last 30 days · Posted purchases and manual expenses",
      manual
        ? btn("manualExpenses", "+ Add expense", "", "primary")
        : btn("cards", "+ Add manual card"),
    ) +
    (s.items.some(incompleteItem)
      ? `<p class="alert">Some transaction history is stale or incomplete. ${btn("accounts", "Review accounts ↗", "", "link")}</p>`
      : "") +
    reviewPanel(report, accounts) +
    (!groups.length
      ? `<section><h2>No expenses in this scope in the last 30 days</h2><p>Connect an account in Accounts or ${manual ? "add an expense for an unlinked card." : "add a manual card to record expenses."}</p>${btn("accounts", "Manage accounts")}</section>`
      : `<div class="split insights"><section><h2>${money(total)} in spending</h2>
    ${groups.map(([k, v]) => `<div class="category">${row(category(k), money(v))}<div style="width:${(100 * v) / groups[0][1]}%"></div></div>`).join("")}
    ${large.length ? "<h2>Largest flexible charges</h2>" + charges(large.slice(0, 3)) : ""}
  </section>
  <section><h2>Flexible spending</h2>
    <p>${delta ? "Spending on " + category(delta[0]) + " rose " + money(delta[1] - previous[delta[0]]) + " versus the prior 30 days." : !Object.keys(previous).length ? "No prior spending to compare yet." : "No increases in categories seen in both periods."}</p>
    ${
      frequent.length
        ? "<h2>Frequent merchants</h2>" +
          frequent
            .slice(0, 3)
            .map((m) =>
              row(
                esc(m.name) + "<small>" + m.count + " purchases</small>",
                money(m.total),
              ),
            )
            .join("")
        : ""
    }
  </section></div>`) +
    (s.expenses.length || s.manualExpenses.length
      ? `<section class="cards"><div class="row"><h2>Posted transactions <span id="resultCount"></span></h2><input id="search" type="search" aria-label="Search transactions" placeholder="Search merchant, account, category, date or amount"></div><div class="table" id="ledger"></div></section>`
      : "") +
    "<p>Search covers all available history in the selected scope. Totals exclude pending charges, uncategorized activity, income, transfers and loan payments. Refunds are not deducted. Limited history can distort comparisons.</p>"
  );
}
function render() {
  today = day();
  for (const card of s.cards) applyDueDay(card, today);
  $("#toast").hidden = true;
  $("#mode").textContent = s.env === "production" ? "Production" : "Sandbox";
  for (const el of document.querySelectorAll("nav button"))
    el.classList.toggle("active", el.dataset.do === tab);
  main.innerHTML = { overview, accounts, insights, plan }[tab]();
  if (s.pendingDisconnect) {
    const item = s.items.find((i) => i.id === s.pendingDisconnect);
    main.insertAdjacentHTML(
      "afterbegin",
      `<section class="row alert" role="alert"><div>Disconnect pending for ${esc(item?.name || "a bank")}. Retry to finish removing its linked data. Balances may be out of date.</div>${btn("disconnect", "Retry disconnect", s.pendingDisconnect, "danger")}</section>`,
    );
  }
  if ($("#goal")) bindPlan();
  if ($("#review-account")) {
    $("#review-account").onchange = (event) => {
      reviewAccount = event.target.value;
      render();
      $("#review-account").focus({preventScroll: true});
    };
  }
  if ($("#search")) {
    ledger();
    $("#search").oninput = () => ledger();
  }
}
function edit(type, id, suggestion) {
  if (type === "income" && !depositAccounts().length) {
    tab = "accounts";
    render();
    return note("Add checking first.");
  }
  const c =
    s[type]?.find((x) => x.id === id) ||
    suggestion ||
    (type === "manualExpenses" ? { date: today } : {});
  const field = (key, label, kind = "number", required = false) =>
    `<label>${label}<input name="${key}" type="${kind}" ${required ? "required" : ""} ${kind === "number" ? 'step=".01" max="999999999" ' + (["available", "current"].includes(key) ? "" : key === "value" ? 'min=".01"' : 'min="0"') : kind === "date" ? `min="1900-01-01" max="${type === "manualExpenses" ? today : "2100-12-31"}"` : 'maxlength="80" pattern=".*\\S.*"'} value="${esc(kind === "number" && c[key] != null ? c[key] / 100 : c[key])}"></label>`;
  const select = (key, label, options, val = c[key]) =>
    `<label>${label}<select name="${key}">${options.map(([v, t]) => `<option value="${esc(v)}" ${val === v ? "selected" : ""}>${esc(t)}</option>`).join("")}</select></label>`;
  const names = {
    cards: "card",
    banks: "checking",
    income: "paycheck",
    connect: "bank",
    manualExpenses: "expense",
  };
  modal.innerHTML = `<form><h2>${c.linked ? "Verify" : id ? "Edit" : type === "connect" ? "Connect" : "Add"} ${names[type]}</h2><div class="fields">${c.linked ? "" : field("name", type === "connect" ? "Connection nickname" : type === "manualExpenses" ? "Merchant" : "Name", "text", true)}
 ${type === "cards" ? (c.linked ? cardDetails(c, field) : field("due", "Payment due", "date") + field("current", "Current balance") + field("statement", "Statement balance") + field("minimum", "Minimum due") + field("paid", "Posted payments") + field("credits", "Eligible credits") + field("reversed", "Reversals") + '<label><input type="checkbox" name="review" ' + (c.review ? "checked" : "") + "> Incomplete or special terms</label>") + field("confirmed", "Remaining statement balance ($)") + "<p>Enter what your issuer says is still unpaid on the last statement after posted payments. The current balance can include newer purchases. Leave blank if unsure. Save updates the forecast only.</p>" : ""}
 ${
   type === "manualExpenses"
     ? select(
         "account",
         "Card",
         s.cards
           .filter((card) => !card.linked)
           .map((card) => [card.id, card.name]),
       ) +
       field("value", "Amount", "number", true) +
       field("date", "Posted date", "date", true) +
       select(
         "category",
         "Category",
         [
           "FOOD_AND_DRINK",
           "GENERAL_MERCHANDISE",
           "TRANSPORTATION",
           "TRAVEL",
           "ENTERTAINMENT",
           "HOME_IMPROVEMENT",
           "MEDICAL",
           "PERSONAL_CARE",
           "GENERAL_SERVICES",
           "GOVERNMENT_AND_NON_PROFIT",
           "RENT_AND_UTILITIES",
           "BANK_FEES",
           "OTHER",
         ].map((k) => [k, k.replaceAll("_", " ").toLowerCase()]),
       ) +
       "<p>For spending totals only. Update the card statement separately to change your forecast.</p>"
     : ""
 }
 ${type === "banks" ? field("available", "Available balance", "number", true) : ""}
 ${
   type === "income"
     ? field("value", "Net deposit", "number", true) +
       field("date", "First payday", "date", true) +
       (suggestion && c.date <= today
         ? "<p>The first payday sets the monthly schedule. Only future deposits count, starting " +
           date(upcoming(c, today)) +
           ".</p>"
         : "") +
       select("repeat", "Repeat", [
         ["14", "Every two weeks"],
         ["monthly", "Monthly"],
         ["once", "Once"],
       ]) +
       select(
         "bank",
         "Deposit into",
         depositAccounts().map((b) => [b.id, b.name + (s.savings.includes(b) ? " · Savings" : " · Checking")]),
         c.bank || s.plan?.source || s.selected,
       )
     : ""
 }
 ${
   type === "connect"
     ? select("product", "Account access", [
         ["cards", "Cards, checking and savings"],
         ["checking", "Checking and savings"],
       ]) +
       "<p>Use one connection per login. Repair existing logins to avoid duplicates. Continue through Plaid in your browser, then return here to finish.</p>"
     : ""
 }</div>
 <div class="actions">${id && !c.linked ? '<button type="button" id="remove">Delete</button>' : ""}<button type="button" id="close">Cancel</button><button class="primary">${type === "connect" ? "Continue" : "Save"}</button></div></form>`;
  $("#close").onclick = () => modal.close();
  if ($("#remove"))
    $("#remove").onclick = async () => {
      if (
        !(await approve(
          "Delete this entry" +
            (type === "banks"
              ? " and its paychecks"
              : type === "cards"
                ? " and its manual expenses"
                : "") +
            "?",
          "Delete",
        ))
      )
        return;
      const data = structuredClone(s);
      data[type] = data[type].filter((x) => x.id !== id);
      if (type === "cards")
        data.manualExpenses = data.manualExpenses.filter(
          (t) => t.account !== id,
        );
      if (type === "banks") {
        data.income = data.income.filter((x) => x.bank !== id);
        if (data.selected === id) data.selected = null;
      }
      await save(data);
    };
  modal.querySelector("form").onsubmit = async (e) => {
    e.preventDefault();
    const data = structuredClone(s),
      obj = {
        ...c,
        id:
          id ||
          Array.from(crypto.getRandomValues(new Uint8Array(16)), (n) =>
            n.toString(16).padStart(2, "0"),
          ).join(""),
        updated: c.linked ? c.updated : Date.now(),
      };
    for (const input of e.target.elements)
      if (input.name)
        obj[input.name] =
          input.type === "checkbox"
            ? input.checked
            : input.type === "number"
              ? input.value === ""
                ? null
                : Math.round(input.value * 100)
              : input.value.trim();
    if (type === "connect") {
      if (!(await replaceLogin())) return;
      s = await api("link", {
        replacePending: !!s.link,
        name: obj.name,
        checking: obj.product === "checking",
      });
      modal.close();
      render();
      return;
    }
    if (type === "cards") {
      if (c.linked && c.due && obj.due !== c.due && c.confirmed != null && obj.confirmed === c.confirmed &&
          !(await approve("Does the same remaining balance apply to the new due date?", "Use amount"))) return;
      if (
        !c.linked &&
        ["due", "statement", "paid", "credits", "reversed"].some(
          (k) => (c[k] ?? "") !== (obj[k] ?? ""),
        ) &&
        c.confirmed != null &&
        obj.confirmed === c.confirmed &&
        !(await approve(
          "Use the same confirmed amount after changing statement details?",
          "Use amount",
        ))
      )
        return;
      obj.checked = obj.confirmed == null ? null : today;
    }
    if (type === "banks" && !data.selected) data.selected = obj.id;
    if (id) data[type][data[type].findIndex((x) => x.id === id)] = obj;
    else data[type].push(obj);
    const { issue, due, paid, confirmed, checked } = obj;
    const manualDue = !!(c.linked && (!c.due || c.manualDue));
    await save(
      data,
      c.linked
        ? {
            id,
            issue,
            due,
            paid,
            confirmed,
            checked,
            manualDue,
            dueDay: manualDue
              ? (obj.monthlyDue && due ? (due === c.due && c.dueDay || Number(due.slice(-2))) : null)
              : c.dueDay,
            statement: c.statement,
          }
        : undefined,
    );
  };
  modal.showModal();
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("[data-do]");
  if (!b) return;
  const { do: a, id } = b.dataset;
  if (a === "lock") return api("lock");
  if (a === "retry") return init();
  if (!s) return;
  if (["cards", "banks", "income", "connect", "manualExpenses"].includes(a))
    return edit(a, id);
  if (a === "classify") return classify(id);
  if (a === "payments") return showPayments(id);
  if (a === "rename" || a === "renameConnection") return renameAccount(a, id);
  if (a === "suggest") return edit("income", "", payroll(s, today)[id]);
  if (a === "more") return ledger(Number(id));
  if (a === "open") return api("open");
  if (a === "refreshPreference") {
    s = await api(a, { enabled: !s.refreshOnOpen });
    return render();
  }
  if (a === "disconnect") {
    const item = s.items.find((i) => i.id === id);
    if (
      id !== s.pendingDisconnect &&
      !(await approve(
        "Disconnect " +
          item.name +
          "? This removes its linked accounts, transactions, confirmations, paychecks, checking selection and pending repair.",
        "Disconnect",
      ))
    )
      return;
    try {
      s = await api("disconnect", { id });
    } catch (error) {
      s = await api("get");
      render();
      return note(error.message);
    }
  } else if (a === "select") return save({ ...s, selected: id });
  else if (a === "chooseAccounts") {
    if (!(await approve("Keep your existing accounts selected and add any missing accounts in Plaid. Deselecting accounts can remove them from your forecast.", "Continue"))) return;
    if (!(await replaceLogin())) return;
    s = await api("link", { id, selectAccounts: true, replacePending: !!s.link });
  } else if (a === "repair") {
    if (!(await replaceLogin())) return;
    s = await api("link", { id, replacePending: !!s.link });
  }
  else if (a === "settings") s = await api("settings");
  else if (a === "cancel") {
    if (!(await approve("Dismiss this unfinished login? If you already signed in, go back and finish the connection instead. Linked accounts stay connected.", "Dismiss login"))) return;
    s = await api(a);
  }
  else if (["sync", "finish"].includes(a)) s = await api(a);
  else tab = a;
  render();
});
window.addEventListener("unhandledrejection", (e) => {
  e.preventDefault();
  if (modal.open) {
    let p = $("dialog .error");
    if (!p) {
      p = document.createElement("p");
      p.className = "error";
      $("form").prepend(p);
    }
    p.textContent = e.reason.message;
  } else note(e.reason.message);
});
modal.addEventListener("close", () => {
  if (!modal.open) modal.replaceChildren();
});
function checkDate() {
  if (s && today !== day() && !modal.open && !attention.open) render();
}
window.addEventListener("focus", checkDate);
function scheduleMidnight() {
  const midnight = new Date();
  midnight.setHours(24, 0, 1, 0);
  setTimeout(() => {
    checkDate();
    scheduleMidnight();
  }, midnight - Date.now());
}
scheduleMidnight();
document.addEventListener("keydown", (e) => {
  if (
    !e.ctrlKey ||
    e.altKey ||
    modal.open ||
    attention.open ||
    document.body.classList.contains("busy")
  )
    return;
  const destination = { 1: "overview", 2: "accounts", 3: "insights", 4: "plan" }[e.key];
  if (destination) {
    e.preventDefault();
    document.querySelector('nav [data-do="' + destination + '"]').click();
  }
});
init();
