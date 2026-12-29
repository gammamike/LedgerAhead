export function day(d = new Date()) {
  return [
    d.getFullYear(),
    String(d.getMonth() + 1).padStart(2, "0"),
    String(d.getDate()).padStart(2, "0"),
  ].join("-");
}
export function shift(date, n) {
  const d = new Date(date + "T12:00:00");
  d.setDate(d.getDate() + n);
  return day(d);
}
export function amount(c) {
  if (c.confirmed != null) return c.confirmed;
  if (c.review || c.statement == null) return null;
  return Math.max(
    0,
    c.statement - (c.paid || 0) - (c.credits || 0) + (c.reversed || 0),
  );
}
export function stale(a) {
  return !!a.failed || !a.updated || Date.now() - a.updated > 36 * 3600000;
}
export function incompleteItem(i) {
  return stale(i) || !!i.empty || !!i.partial;
}
function nextMonth(date, targetDay) {
  const d = new Date(date + "T12:00:00");
  d.setMonth(d.getMonth() + 2, 0);
  d.setDate(Math.min(d.getDate(), targetDay));
  return day(d);
}
// Advance only when a new statement or a confirmed zero indicates a new cycle.
export function applyDueDay(card, today) {
  if (!card.manualDue || !card.due || !card.dueDay) return;
  let due = card.due;
  if (card.issue && card.issue >= due && card.issue <= today) {
    const month = card.issue.slice(0, 7);
    due = nextMonth(shift(month + "-01", -1), card.dueDay);
    if (due <= card.issue) due = nextMonth(due, card.dueDay);
  } else if (due < today && card.confirmed === 0 && card.checked) {
    due = nextMonth(due, card.dueDay);
  }
  if (due !== card.due) {
    card.due = due;
    card.confirmed = null;
    card.checked = null;
    card.review = true;
  }
}
function nextPayday(p, date) {
  if (p.repeat === "once") return null;
  return p.repeat === "14"
    ? shift(date, 14)
    : nextMonth(date, Number(p.date.slice(-2)));
}
export function upcoming(p, today) {
  let date = p.date;
  while (date && date <= today) date = nextPayday(p, date);
  return date;
}
export function payroll(s, today = day()) {
  const sources = new Map();
  for (const d of s.deposits) {
    if (d.date > today || d.value <= 0 || !d.name.trim()) continue;
    const key = JSON.stringify([d.bank, d.name.trim().toLowerCase()]);
    if (!sources.has(key)) sources.set(key, []);
    sources.get(key).push(d);
  }
  const offers = [];
  for (const deposits of sources.values()) {
    if (deposits.length < 3) continue;
    const last = deposits
      .sort((a, b) => b.date.localeCompare(a.date))
      .slice(0, 3);
    const { bank, name } = last[0];
    if (![...s.banks, ...(s.savings || [])].some((b) => b.id === bank && !stale(b))) continue;
    const values = last.map((d) => d.value).sort((a, b) => a - b);
    const value = values[1];
    if (values[2] - values[0] > value * 0.25) continue;
    const gaps = last
      .slice(1)
      .map(
        (d, i) => (Date.parse(last[i].date) - Date.parse(d.date)) / 86400000,
      );
    let date, repeat, anchor;
    if (gaps.every((n) => n >= 13 && n <= 15)) {
      date = shift(last[0].date, 14);
      repeat = "14";
    } else if (gaps.every((n) => n >= 27 && n <= 32)) {
      const target = Math.max(...last.map((d) => Number(d.date.slice(-2))));
      date = nextMonth(last[0].date, target);
      // A February start on the 28th would shift later month-end checks.
      if (
        Number(date.slice(-2)) < target &&
        Number(last[0].date.slice(-2)) === target
      )
        anchor = last[0].date;
      repeat = "monthly";
    } else continue;
    if (date <= today) continue;
    if (
      s.income.some(
        (p) =>
          p.bank === bank &&
          (p.name.toLowerCase() === name.toLowerCase() ||
            (upcoming(p, today) === date &&
              Math.abs(p.value - value) <= value * 0.25)),
      )
    )
      continue;
    offers.push({
      bank,
      name: name.slice(0, 80),
      date: anchor || date,
      repeat,
      value,
    });
  }
  return offers;
}
export function cardIssues(c, today = day()) {
  const reasons = [];
  if (c.failed) reasons.push("Connection failed. Check Accounts.");
  else if (stale(c)) reasons.push(c.linked ? "Refresh in Accounts." : "Update this card.");
  if (!c.due) reasons.push("Due date missing.");
  if (amount(c) == null) {
    if (c.statement == null) reasons.push("Statement balance missing.");
    else if (c.partial) reasons.push("History incomplete. Refresh later.");
    else if (c.linked && !c.issue) reasons.push("Statement closing date missing.");
    else reasons.push("Check remaining balance with issuer.");
  }
  if (c.confirmed != null && c.checked !== today) reasons.push("Recheck remaining balance today.");
  if (c.overdue || (c.due && c.due < today && amount(c) !== 0)) reasons.push("Check overdue payment.");
  return reasons;
}

export function forecast(s, today = day()) {
  const bank = s.banks.find((b) => b.id === s.selected);
  const events = [],
    missing = [];
  let confirmed = 0,
    estimated = 0,
    debt = 0,
    end = shift(today, 30);
  for (const c of s.cards) {
    const n = amount(c);
    if (c.current != null) debt += Math.max(0, c.current);
    if (cardIssues(c, today).length) missing.push(c.name);
    if (n == null) continue;
    if (c.confirmed != null) confirmed += n;
    else estimated += n;
    if (n && c.due) {
      events.push({
        date: c.due < today ? today : c.due,
        name: c.name,
        value: -n,
      });
      if (c.due > end) end = c.due;
    }
  }
  for (const p of s.income.filter((p) => p.bank === s.selected)) {
    let date = upcoming(p, today);
    while (date && date <= end) {
      events.push({ date, name: p.name, value: p.value });
      date = nextPayday(p, date);
    }
  }
  events.sort((a, b) => a.date.localeCompare(b.date) || a.value - b.value);
  let balance = bank?.available ?? null,
    low = balance;
  for (const e of events) {
    if (balance != null) {
      balance += e.value;
      low = Math.min(low, balance);
    }
    e.balance = balance;
  }
  return {
    bank,
    events,
    missing,
    confirmed,
    estimated,
    debt,
    end,
    low,
    incomplete:
      !s.cards.length ||
      s.items?.some(incompleteItem) ||
      !!missing.length ||
      bank?.available == null ||
      stale(bank),
  };
}
export function transactions(s, query = "") {
  const accounts = new Map([...s.banks, ...s.cards].map((a) => [a.id, a.name]));
  const individual = new Map(), merchants = new Map();
  for (const rule of s.expenseRules || []) {
    const target = rule.id ? individual : merchants;
    target.set(JSON.stringify([rule.account, rule.id || rule.merchant]), rule);
  }
  const terms = query.trim().toLowerCase().split(/\s+/);
  return [
    ...s.manualExpenses.map((t) => ({ ...t, manual: true })),
    ...s.expenses,
  ]
    .map((t) => {
      const rule = individual.get(JSON.stringify([t.account, t.id])) ||
        merchants.get(JSON.stringify([t.account, t.name.trim().toLowerCase()]));
      const required = !!rule && rule.kind !== "Flexible";
      return {...t, rule, required, originalCategory:t.category,
        category: required ? rule.kind : t.category,
        accountName: accounts.get(t.account) || "Linked account"};
    })
    .filter((t) => {
      const text = [
        t.name,
        t.category.replaceAll("_", " "),
        t.originalCategory?.replaceAll("_", " "),
        t.date,
        t.accountName,
        (t.value / 100).toFixed(2),
      ]
        .join(" ")
        .toLowerCase();
      return terms.every((term) => text.includes(term));
    })
    .sort((a, b) => b.date.localeCompare(a.date));
}
export function spending(rows, today = day()) {
  const groups = Object.create(null),
    previous = Object.create(null);
  const large = [],
    peers = new Map(),
    merchants = new Map(),
    byMerchant = new Map();
  const start = shift(today, -30),
    prior = shift(today, -60),
    historyStart = shift(today, -100);
  for (const t of rows) {
    if (t.date > today || t.value <= 0) continue;
    if (t.name && t.date > historyStart) {
      const key = JSON.stringify([t.account, t.name.trim().toLowerCase()]);
      if (!byMerchant.has(key)) byMerchant.set(key, []);
      byMerchant.get(key).push(t);
    }
    if (t.date <= prior) continue;
    const target = t.date > start ? groups : previous;
    target[t.category] = (target[t.category] || 0) + t.value;
    if (target === previous) {
      if (!peers.has(t.category)) peers.set(t.category, []);
      peers.get(t.category).push(t.value);
    } else {
      large.push(t);
      if (!t.name) continue;
      const key = t.name.toLowerCase();
      const m = merchants.get(key) || { name: t.name, count: 0, total: 0 };
      m.count++;
      m.total += t.value;
      merchants.set(key, m);
    }
  }
  const recurring = [];
  const cycles = new Map();
  for (const history of byMerchant.values()) {
    if (history.length < 3) continue;
    const [last, middle, first] = history.sort((a, b) =>
      b.date.localeCompare(a.date),
    );
    if (last.date <= start) continue;
    const gaps = [
      Date.parse(last.date) - Date.parse(middle.date),
      Date.parse(middle.date) - Date.parse(first.date),
    ];
    if (
      gaps.every((ms) => ms >= 26 * 86400000 && ms <= 35 * 86400000) &&
      [middle, first].every(
        (t) => Math.abs(t.value - last.value) <= last.value * 0.1,
      )
    ) {
      recurring.push(last);
      cycles.set(last, [last, middle, first]);
    }
  }
  const medians = new Map();
  for (const [k, values] of peers) {
    if (values.length < 3) continue;
    values.sort((a, b) => a - b);
    const mid = Math.floor(values.length / 2);
    medians.set(
      k,
      values.length % 2 ? values[mid] : (values[mid - 1] + values[mid]) / 2,
    );
  }
  large.sort((a, b) => b.value - a.value);
  return {
    groups: Object.entries(groups).sort((a, b) => b[1] - a[1]),
    previous,
    medians,
    cycles,
    large,
    unusual: large.filter(
      (t) => medians.has(t.category) && t.value > medians.get(t.category) * 3,
    ),
    recurring: recurring.sort((a, b) => b.value - a.value),
    frequent: [...merchants.values()]
      .filter((m) => m.count >= 3)
      .sort((a, b) => b.total - a.total),
  };
}

// A checking withdrawal is supporting evidence only. Require a unique candidate
// on both sides, even when the UI is filtered to a single card.
export function paymentLog(s) {
  const accounts = new Map([...s.cards, ...s.banks].map(a => [a.id, a.name]));
  const records = (s.payments || []).map(p => ({
    ...p, name: accounts.get(p.account), time: Date.parse(p.date),
  })).sort((a, b) => b.time - a.time || a.name.localeCompare(b.name));
  const groups = new Map();
  for (const p of records) {
    const key = p.amount + ":" + p.reversal;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(p);
  }
  for (const group of groups.values()) {
    const candidates = new Map();
    for (let i = 0; i < group.length; i++) {
      const a = group[i];
      for (let j = i + 1; j < group.length; j++) {
        const b = group[j];
        if (a.time - b.time > 5 * 86400000) break;
        if (a.card === b.card) continue;
        candidates.set(a, candidates.has(a) ? null : b);
        candidates.set(b, candidates.has(b) ? null : a);
      }
    }
    for (const [entry, match] of candidates) {
      if (match && candidates.get(match) === entry) {
        entry.possible = {name: match.name, date: match.date};
      }
    }
  }
  return records;
}

// Only purchase rows enter the review. Keep the evidence for each flag so the
// user can check the individual postings without exposing the vault or keys.
export function reviewSpending(rows, today = day()) {
  const start = shift(today, -30);
  const history = shift(today, -105);
  const duplicateStart = shift(start, -2);
  const byAmount = new Map(), byAccount = new Map(), byMerchant = new Map();
  const duplicates = [], increases = [], savings = [];
  function append(map, key, row) {
    if (!map.has(key)) map.set(key, []);
    map.get(key).push(row);
  }
  const purchases = rows.filter(t => t.value > 0 && !t.pending && t.date <= today &&
    t.date > history && !/^(TRANSFER(_IN|_OUT)?|INCOME|LOAN_PAYMENTS)$/.test(t.category))
    .sort((a, b) => b.date.localeCompare(a.date));
  const summary = spending(purchases, today);
  for (const t of purchases) {
    const name = t.name?.trim().toLowerCase().replace(/\s+/g, " ");
    if (!name || ["transaction", "unknown", "purchase", "debit card purchase"].includes(name)) continue;
    append(byAccount, JSON.stringify([t.account, name]), t);
    if (t.date > start) append(byMerchant, name, t);
    if (t.date > duplicateStart) append(byAmount, JSON.stringify([name, t.value]), t);
  }
  const flagged = new Set();
  for (const charges of byAmount.values()) {
    for (let i = 0; i < charges.length;) {
      const first = charges[i];
      if (first.date <= start) break;
      let end = i + 1;
      const cutoff = shift(first.date, -2);
      while (end < charges.length && charges[end].date >= cutoff) end++;
      if (end > i + 1) {
        const entries = charges.slice(i, end);
        entries.forEach(t => flagged.add(t));
        duplicates.push({entries, extra: (entries.length - 1) * first.value});
      }
      i = end;
    }
  }
  for (const charges of byAccount.values()) {
    const [latest, prior, older] = charges;
    if (!older || latest.date <= start) continue;
    const monthly = (a, b) => a.date >= shift(b.date, 26) && a.date <= shift(b.date, 35);
    if (monthly(latest, prior) && monthly(prior, older) &&
        prior.value === older.value && latest.value > prior.value) {
      increases.push({entries: [latest, prior, older], change: latest.value - prior.value});
    }
  }
  for (const charges of byMerchant.values()) {
    const entries = charges.filter(t => !t.required && !flagged.has(t) &&
      ["FOOD_AND_DRINK", "ENTERTAINMENT", "GENERAL_MERCHANDISE", "PERSONAL_CARE"].includes(t.category));
    if (new Set(entries.map(t => t.date)).size < 3) continue;
    const total = entries.reduce((n, t) => n + t.value, 0);
    savings.push({entries, total, average: Math.round(total / entries.length)});
  }
  return {
    ...summary,
    flexible: spending(purchases.filter(t => !t.required), today),
    required: summary.large.filter(t => t.required),
    reminders: rows.filter(t => t.required && t.date <= today && t.rule?.review && t.rule.review <= today),
    unusual: summary.unusual.filter(t => !t.required),
    recurring: summary.recurring.filter(t => !t.required),
    duplicates: duplicates.sort((a,b) => b.extra - a.extra),
    increases: increases.sort((a,b) => b.change - a.change),
    savings: savings.sort((a,b) => b.average - a.average),
  };
}

// Keep the actual checking forecast separate from this hypothetical transfer schedule.
export function savingsProjection(s, plan, today = day()) {
  const bank = s.banks.find(b => b.id === s.selected);
  const source = s.savings?.find(b => b.id === plan.source);
  const end = shift(today, 30);
  const warnings = [];
  if (bank?.available == null || (plan.source && !source) ||
      (source && source.available == null && source.current == null))
    return {unavailable: true, end};
  if (stale(bank) || (source && stale(source)) || s.items?.some(incompleteItem))
    warnings.push("Refresh your accounts. Some balances or history may be outdated.");
  if (source && source.available == null)
    warnings.push("Using the current savings balance. Confirm how much is available to transfer.");
  const events = [];
  let pay = 0, cards = 0, invested = 0;
  for (const c of s.cards) {
    if (cardIssues(c, today).length) warnings.push("Verify " + c.name + " before relying on this estimate.");
    const cost = amount(c);
    if (!cost || !c.due || c.due > end) continue;
    cards += cost;
    events.push({date: c.due < today ? today : c.due, kind: "bill", name: c.name, value: cost});
  }
  if (plan.other) events.push({date: today, kind:"bill", name:"Other bills reserved", value:plan.other});
  for (const p of s.income) {
    if (p.bank !== bank.id && (!source || p.bank !== source.id)) continue;
    for (let d = upcoming(p, today); d && d <= end; d = nextPayday(p,d)) {
      pay += p.value;
      events.push({date:d, kind:"pay", name:p.name, value:p.value, toSavings:p.bank === source?.id});
    }
  }
  if (!pay) warnings.push("No upcoming paychecks for these accounts. Add or edit a paycheck in Accounts.");
  const schedule = {date:plan.date, repeat:"monthly"};
  for (let d = upcoming(schedule, today); plan.amount && d && d <= end; d = nextPayday(schedule,d)) {
    invested += plan.amount;
    events.push({date:d, kind:"goal", name:plan.destination, value:plan.amount});
  }
  const order = {bill:0, goal:1, pay:2};
  events.sort((a,b) => a.date.localeCompare(b.date) || order[a.kind] - order[b.kind]);
  let checking = bank.available, savings = source ? source.available ?? source.current : 0;
  const steps = [];
  const record = e => steps.push({...e, checking, savings});
  let gap = null;
  for (const e of events) {
    if (e.kind === "bill") {
      const needed = Math.max(0, e.value - checking);
      if (needed && source) {
        checking += needed;
        savings -= needed;
        record({date:e.date, kind:"move", name:"Savings → checking", value:needed});
      }
      checking -= e.value;
    } else if (e.kind === "goal") {
      if (source) savings -= e.value;
      else checking -= e.value;
    } else if (e.toSavings) savings += e.value;
    else checking += e.value;
    record(e);
    if (!gap && Math.min(checking,savings) < 0)
      gap = {date:e.date, account:savings < 0 ? "savings" : "checking", amount:-Math.min(checking,savings)};
  }
  return {end, bank, source, pay, cards, invested, checking, savings, steps, warnings, gap,
    left:pay - cards - plan.other - invested, cash:checking + savings};
}
