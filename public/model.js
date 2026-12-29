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
    if (!s.banks.some((b) => b.id === bank && !stale(b))) continue;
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
    if (
      n == null ||
      !c.due ||
      stale(c) ||
      (c.confirmed != null && c.checked !== today) ||
      c.overdue ||
      (c.due < today && n > 0)
    )
      missing.push(c.name);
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
  const terms = query.trim().toLowerCase().split(/\s+/);
  return [
    ...s.manualExpenses.map((t) => ({ ...t, manual: true })),
    ...s.expenses,
  ]
    .map((t) => ({
      ...t,
      accountName: accounts.get(t.account) || "Linked account",
    }))
    .filter((t) => {
      const text = [
        t.name,
        t.category.replaceAll("_", " "),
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
