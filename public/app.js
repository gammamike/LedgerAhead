import {
  day,
  shift,
  forecast,
  amount,
  spending,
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
function sample() {
  const updated = Date.now();
  return {
    selected: "primary",
    items: [],
    banks: [
      { id: "primary", name: "Southern Energy CU", available: 426085, updated },
      { id: "other", name: "Schwab Checking", available: 81000, updated },
    ],
    cards: [
      ["American Express", 125820, 98520, 4, 3500],
      ["Chase Sapphire", 192445, 145000, 11, 4500],
      ["Apple Card", 63840, 41290, 18, 2500],
      ["Southern Energy CU", 49000, 31550, 24, 2500],
    ].map(([name, current, statement, d, minimum], i) => ({
      id: String(i),
      name,
      current,
      statement,
      minimum,
      due: after(d),
      issue: after(d - 26),
      updated,
      ...(i % 2 ? {} : { confirmed: statement, checked: today }),
    })),
    income: [
      {
        id: "pay",
        bank: "primary",
        name: "Paycheck",
        date: after(7),
        value: 215000,
        repeat: "14",
      },
    ],
    deposits: [5, 19, 33].map((d) => ({
      bank: "other",
      name: "Design studio",
      date: after(-d),
      value: 56000,
    })),
    manualExpenses: [],
    expenses: [
      "Groceries",
      "Dining",
      "Travel",
      "Shopping",
      "Transport",
    ].flatMap((category, i) =>
      Array.from({ length: 12 }, (_, j) => ({
        id: `${i}-${j}`,
        account: String(i % 4),
        category,
        name: ["Market", "Cafe", "Rail ticket", "Home goods", "Fuel"][i],
        date: after(-j * 5),
        value: Math.round(
          18000 / (i + 1) + (j % 3) * 760 + (i === 2 && j === 1 ? 28500 : 0),
        ),
      })),
    ),
  };
}
let demo = false,
  demoData,
  s,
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
    $("#mode").textContent = "View demo";
    main.innerHTML = `<section class="welcome"><h1>Couldn’t open your workspace</h1><p>${esc(error.message)}</p>${btn("retry", "Try again", "", "primary")}</section>`;
  }
}
async function save(data, override) {
  if (demo) {
    demoData = data;
    s = data;
  } else {
    const { cards, banks, income, manualExpenses, selected, revision } = data;
    s = await api("save", {
      data: { cards, banks, income, manualExpenses, selected, revision },
      override,
    });
  }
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
      demo
        ? "Sample data · Changes last until you close LedgerAhead."
        : "Read-only planner · " + date(today),
      (s.banks.length
        ? btn("income", "+ Paycheck")
        : btn("banks", "+ Add checking")) +
        btn("cards", "+ Add card", "", "primary"),
    ) +
    `<section class="stats">${stat("Checking available", money(f.bank?.available), btn("accounts", esc(f.bank?.name || "Choose checking") + " ↗", "", "link"))}
 ${stat("Known payments", s.cards.some((c) => amount(c) != null) ? money(total) : "Unknown", money(f.confirmed) + " confirmed · " + money(f.estimated) + " estimated")}
 ${stat("Current debt", s.cards.some((c) => c.current != null) ? money(f.debt) : "Unknown", s.cards.filter((c) => c.current == null).length + " unknown balances")}
 ${stat("Lowest projected cash", money(f.low), tag(status, status === "Covered" ? "good" : "warn"))}</section>
 ${f.incomplete ? `<p class="alert">Coverage is incomplete. ${s.items.some(incompleteItem) ? "Check connections in Accounts. " : ""}${!f.bank ? "Choose a checking account in Accounts. " : stale(f.bank) ? "Update the checking balance. " : ""}${!s.cards.length ? "Add a card. " : ""}${f.missing.length ? "Check amounts, dates or freshness for " + esc(f.missing.join(", ")) + ". " : ""}Review the selected checking balance and any missing bills before relying on totals.</p>` : ""}
 <div class="split"><section class="dark"><div class="row"><h2>Cash forecast</h2><span>Through ${date(f.end)}</span></div>${graph(f)}<small>Only listed bills and future paychecks count. Bills come first on payday.</small></section>
 <section class="schedule"><div class="row"><h2>Upcoming activity</h2>${btn("accounts", "Manage ↗", "", "link")}</div><div class="scroll">${f.events.map((e) => `<div class="event"><b class="${e.value > 0 ? "plus" : "minus"}">${e.value > 0 ? "↙" : "↗"}</b><div>${esc(e.name)}<small>${date(e.date)}</small></div><div>${e.value > 0 ? "+" : ""}${money(e.value)}<small>After ${money(e.balance)}</small></div></div>`).join("") || "<p>No dated payments or deposits yet.</p>"}</div></section></div>
 <section class="cards"><div class="row"><h2>Credit cards <span>${s.cards.length}</span></h2>${btn("accounts", "Manage accounts ↗", "", "link")}</div>
 <div class="table"><table><thead><tr>${["Card", "Due date", "Current balance", "Statement", "Minimum", "Remaining", ""].map((t) => "<th>" + t + "</th>").join("")}</tr></thead><tbody>
 ${[...s.cards]
   .sort((a, b) => (a.due || "z").localeCompare(b.due || "z"))
   .map(
     (c, i) =>
       `<tr><td><div class="identity"><i class="card c${i % 4}"></i><div>${esc(c.name)}<small>${freshness(c)}</small></div></div></td><td>${date(c.due)}${c.overdue || (c.due < today && amount(c) !== 0) ? tag("Check overdue", "warn") : ""}</td><td>${money(c.current)}</td><td>${money(c.statement)}</td><td>${money(c.minimum)}</td><td><b>${money(amount(c))}</b><small>${c.confirmed != null ? (c.checked === today ? "Confirmed " : "Recheck · ") + date(c.checked) : amount(c) == null ? "Verify with issuer" : "Estimated"}</small></td><td>${btn("cards", c.linked ? "Verify" : "Edit", c.id, "link")}</td></tr>`,
   )
   .join(
     "",
   )}</tbody></table></div>${s.cards.length ? "" : "<p>Add your first statement or connect a bank in Accounts.</p>"}</section>
 <p>Verify estimates with your issuer, especially for carried balances, installments or cash advances. LedgerAhead never sends payments.</p>`
  );
}
const repeats = { once: "Once", 14: "Every two weeks", monthly: "Monthly" };
function accounts() {
  const offers = payroll(s, today);
  return (
    title(
      "Accounts & income",
      demo
        ? "Explore with fictional accounts. Switch to your private workspace for Plaid."
        : "Plaid · " +
            esc(s.env) +
            (s.refreshOnOpen
              ? " · Refresh on launch enabled."
              : " · Refresh manually for new data."),
      demo
        ? btn("switch", "Use my accounts", "", "primary")
        : btn("settings", "Settings") +
            (s.items.some((i) => i.id !== s.pendingDisconnect)
              ? btn("sync", "↻ Refresh")
              : "") +
            (s.ready && !s.link
              ? btn("connect", "Connect bank", "", "primary")
              : ""),
    ) +
    (!demo
      ? "<small>Press Ctrl+L to lock LedgerAhead. Change the inactivity timer in Settings. The default is 15 minutes.</small>"
      : "") +
    (!demo && !s.ready
      ? '<p class="alert">To connect a bank, enter Plaid credentials in Settings. You can add accounts and statements manually at any time.</p>'
      : "") +
    (s.link
      ? `<section><h2>Connect through Plaid</h2><p>Sign in through your browser. If LedgerAhead locks, unlock it and return to Accounts to finish.</p><div class="actions">${btn("open", "Open Plaid login ↗")} ${btn("finish", "Finish connection", "", "primary")} ${btn("cancel", "Dismiss")}</div></section>`
      : "") +
    (s.items.length
      ? `<section class="row"><div><h2>Refresh on launch</h2><small>Fetch linked accounts if the last update was at least 12 hours ago.</small></div>${btn("refreshPreference", s.refreshOnOpen ? "Disable automatic refresh" : "Enable automatic refresh")}</section>`
      : "") +
    s.items
      .map(
        (i) =>
          `<section class="row"><div>${esc(i.name)}<small>${freshness(i)}</small></div><div class="actions">${s.link || i.id === s.pendingDisconnect ? "" : btn("repair", "Repair login", i.id)}${s.pendingDisconnect ? "" : btn("disconnect", "Disconnect", i.id, "danger")}</div></section>`,
      )
      .join("") +
    `<section><div class="row"><h2>Checking accounts</h2>${btn("banks", "+ Add checking")}</div><p>Choose one account to fund every bill. Use the balance available to spend today.</p>
 ${s.banks.map((b) => row(esc(b.name) + "<small>" + freshness(b) + "</small>", money(b.available) + " " + (b.id === s.selected ? tag("Selected", "good") : btn("select", "Select", b.id)) + (b.linked ? "" : btn("banks", "Edit", b.id, "link")))).join("")}</section>
 <section><div class="row"><h2>Expected paychecks</h2>${btn("income", "+ Paycheck")}</div><p>For twice-monthly pay, add two monthly entries. Today’s deposits should already be in checking.</p>
 ${s.income.map((p) => row(esc(p.name) + " · " + esc(s.banks.find((b) => b.id === p.bank)?.name) + "<small>From " + date(p.date) + " · " + repeats[p.repeat] + "</small>", money(p.value) + btn("income", "Edit", p.id, "link"))).join("")}</section>
 ${offers.length ? `<section><h2>Possible paychecks</h2><p>Based on the dates and median amount of three similar deposits. Review the schedule before saving it to your forecast.</p>${offers.map((p, i) => row(esc(p.name) + " · " + esc(s.banks.find((b) => b.id === p.bank).name) + "<small>" + repeats[p.repeat] + " · Next " + date(upcoming(p, today)) + "</small>", money(p.value) + btn("suggest", "Review", i, "link"))).join("")}</section>` : ""}
 <section><div class="row"><h2>Credit cards</h2>${btn("cards", "+ Add card")}</div>
 ${s.cards.map((c) => row(esc(c.name) + "<small>" + freshness(c) + "</small>", money(c.current) + btn("cards", c.linked ? "Verify" : "Edit", c.id, "link"))).join("")}</section>`
  );
}
const category = (v) => esc(v.toLowerCase().replaceAll("_", " "));
function ledger(limit = 50) {
  const rows = transactions(s, $("#search").value);
  $("#resultCount").textContent = rows.length;
  $("#ledger").innerHTML = rows.length
    ? `<table><thead><tr><th>Merchant</th><th>Posted</th><th>Category</th><th>Account</th><th>Amount</th><th></th></tr></thead><tbody>
    ${rows
      .slice(0, limit)
      .map(
        (t) =>
          `<tr><td>${esc(t.name)}</td><td>${date(t.date)}</td><td class="capitalize">${category(t.category)}</td><td>${esc(t.accountName)}</td><td>${money(t.value)}</td><td>${t.manual ? btn("manualExpenses", "Edit", t.id, "link") : ""}</td></tr>`,
      )
      .join("")}
    </tbody></table>${rows.length > limit ? btn("more", "Show more", limit + 50) : ""}`
    : "<p>No matching transactions.</p>";
}
function insights() {
  const { groups, previous, large, unusual, frequent, recurring } = spending(
    [...s.expenses, ...s.manualExpenses],
    today,
  );
  const total = groups.reduce((n, g) => n + g[1], 0);
  const delta = groups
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
    (!groups.length
      ? `<section><h2>No expenses in the last 30 days</h2><p>Connect an account in Accounts or ${manual ? "add an expense for an unlinked card." : "add a manual card to record expenses."}</p>${btn("accounts", "Manage accounts")}</section>`
      : `<div class="split insights"><section><h2>${money(total)} in spending</h2>
    ${groups.map(([k, v]) => `<div class="category">${row(category(k), money(v))}<div style="width:${(100 * v) / groups[0][1]}%"></div></div>`).join("")}
    <h2>Largest charges</h2>${charges(large.slice(0, 3))}
  </section>
  <section><h2>Worth reviewing</h2>
    <p>${delta ? "Spending on " + category(delta[0]) + " rose " + money(delta[1] - previous[delta[0]]) + " versus the prior 30 days." : !Object.keys(previous).length ? "No prior spending to compare yet." : "No increases in categories seen in both periods."}</p>
    <p class="saving">Cutting ${category(groups[0][0])} by 10% would save <b>${money(Math.round(groups[0][1] / 10))}</b> over 30 days.</p>
    ${recurring.length ? "<h2>Possible monthly charges</h2><p>Three similar charges about a month apart. At the latest prices, these would cost " + money(recurring.reduce((sum, t) => sum + t.value, 0) * 12) + " per year. Check which ones you still use.</p>" + charges(recurring) : ""}
    ${unusual.length ? "<h2>Over 3× the prior category median</h2>" + charges(unusual.slice(0, 3)) : ""}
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
    "<p>Search covers all available history. Totals exclude pending charges, uncategorized activity, income, transfers and loan payments. Refunds are not deducted. Limited history can distort comparisons.</p>"
  );
}
function render() {
  today = day();
  $("#toast").hidden = true;
  $("#mode").textContent = demo
    ? "Demo · Use my accounts →"
    : s.env + " · View demo";
  for (const el of document.querySelectorAll("nav button"))
    el.classList.toggle("active", el.dataset.do === tab);
  main.innerHTML = { overview, accounts, insights }[tab]();
  if (s.pendingDisconnect) {
    const item = s.items.find((i) => i.id === s.pendingDisconnect);
    main.insertAdjacentHTML(
      "afterbegin",
      `<section class="row alert" role="alert"><div>Disconnect pending for ${esc(item?.name || "a bank")}. Retry to finish removing its linked data. Balances may be out of date.</div>${btn("disconnect", "Retry disconnect", s.pendingDisconnect, "danger")}</section>`,
    );
  }
  if ($("#search")) {
    ledger();
    $("#search").oninput = () => ledger();
  }
}
function edit(type, id, suggestion) {
  if (type === "income" && !s.banks.length) {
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
 ${type === "cards" ? (c.linked ? "<p>" + esc(c.name) + " · Statement " + money(c.statement) + " · Due " + date(c.due) + " · Net detected payments " + money(c.paid) + "</p>" + (!c.due || c.manualDue ? field("due", "Issuer due date", "date") : "") : field("due", "Payment due", "date") + field("current", "Current balance") + field("statement", "Statement balance") + field("minimum", "Minimum due") + field("paid", "Posted payments") + field("credits", "Eligible credits") + field("reversed", "Reversals") + '<label><input type="checkbox" name="review" ' + (c.review ? "checked" : "") + "> Incomplete or special terms</label>") + field("confirmed", "Issuer-confirmed remaining") + "<p>Enter the remaining amount shown by your issuer today, or leave blank for an estimate when available. Update after payments. Blank balances stay unknown.</p>" : ""}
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
         s.banks.map((b) => [b.id, b.name]),
         c.bank || s.selected,
       )
     : ""
 }
 ${
   type === "connect"
     ? select("product", "Account access", [
         ["cards", "Cards and checking"],
         ["checking", "Checking only"],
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
      if (type === "cards" && demo)
        data.expenses = data.expenses.filter((t) => t.account !== id);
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
      s = await api("link", {
        name: obj.name,
        checking: obj.product === "checking",
      });
      modal.close();
      render();
      return;
    }
    if (type === "cards") {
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
  if (a === "switch") {
    const next = demo ? await api("get") : (demoData ||= sample());
    demo = !demo;
    s = next;
    tab = demo ? "overview" : "accounts";
    render();
    return;
  }
  if (!s) return;
  if (["cards", "banks", "income", "connect", "manualExpenses"].includes(a))
    return edit(a, id);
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
  else if (a === "repair") s = await api("link", { id });
  else if (a === "settings") s = await api("settings");
  else if (["sync", "finish", "cancel"].includes(a)) s = await api(a);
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
  const destination = { 1: "overview", 2: "accounts", 3: "insights" }[e.key];
  if (destination) {
    e.preventDefault();
    document.querySelector('nav [data-do="' + destination + '"]').click();
  }
});
init();
