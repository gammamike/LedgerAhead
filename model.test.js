import test from "node:test";
import assert from "node:assert/strict";
import {
  amount,
  forecast,
  shift,
  spending,
  payroll,
  transactions,
} from "./public/model.js";
const updated = Date.now(),
  today = "2026-01-30";
const state = {
  banks: [{ available: 10000, updated, id: "a" }],
  selected: "a",
  cards: [{ statement: 15000, due: "2026-01-31", updated }],
  income: [
    {
      name: "Job",
      date: "2026-01-31",
      value: 20000,
      bank: "a",
      repeat: "monthly",
    },
  ],
};
test("statement, credits, reversal and manual confirmation", () => {
  assert.equal(
    amount({ statement: 200000, current: 220000, paid: 50000 }),
    150000,
  );
  assert.equal(
    amount({ statement: 200000, paid: 50000, credits: 500, reversed: 200 }),
    149700,
  );
  assert.equal(amount({ statement: 100, paid: 101 }), 0);
  assert.equal(amount({ current: 100 }), null);
  assert.equal(amount({ statement: 100, review: true }), null);
  assert.equal(amount({ confirmed: 0, review: true }), 0);
});
test("same day shortfall survives later income and short months clamp", () => {
  const f = forecast(state, today);
  assert.equal(f.low, -5000);
  assert.equal(f.events[2].date, "2026-02-28");
  assert.equal(f.incomplete, false);
});
test("missing and stale data prevent coverage, unselected pay ignored", () => {
  const f = forecast(
    {
      ...state,
      cards: [
        { updated: 0, statement: 10 },
        { updated, due: today },
      ],
      selected: "b",
    },
    today,
  );
  assert.equal(f.low, null);
  assert.equal(f.incomplete, true);
  assert.equal(f.events.length, 0);
  assert.equal(f.missing.length, 2);
});
test("biweekly income excludes today", () => {
  const f = forecast(
    {
      ...state,
      income: [{ date: today, value: 100, repeat: "14", bank: "a" }],
    },
    today,
  );
  assert.deepEqual(
    f.events.slice(1).map((x) => x.date),
    ["2026-02-13", "2026-02-27"],
  );
});
test("spending windows", () => {
  assert.deepEqual(
    spending(
      [0, -29, -30, -60].map((n) => ({
        date: shift(today, n),
        value: 10,
        category: "Food",
      })),
      today,
    ).groups,
    [["Food", 20]],
  );
});
test("a newly linked failed item prevents an all-clear", () => {
  assert.equal(
    forecast({ ...state, items: [{ failed: "Sync failed" }] }, today)
      .incomplete,
    true,
  );
});
test("partial history and outdated confirmations flag the forecast", () => {
  assert.equal(
    forecast({ ...state, items: [{ partial: true, updated }] }, today)
      .incomplete,
    true,
  );
  const cards = [{ ...state.cards[0], confirmed: 0, checked: "2026-01-29" }];
  assert.equal(forecast({ ...state, cards }, today).incomplete, true);
});
const deposits = [-18, -4, -32].map((n, i) => ({
  bank: "a",
  name: "Payroll",
  date: shift(today, n),
  value: [11000, 9900, 10000][i],
}));
test("a recurring deposit needs confirmation and never double counts", () => {
  const s = { ...state, income: [], deposits };
  const income = payroll(s, today);
  assert.deepEqual(income, [
    {
      name: "Payroll",
      bank: "a",
      date: "2026-02-09",
      repeat: "14",
      value: 10000,
    },
  ]);
  assert.equal(forecast(s, today).events.length, 1);
  assert.equal(forecast({ ...s, income }, today).events.length, 3);
  assert.deepEqual(payroll({ ...s, income }, today), []);
});
test("payroll ignores irregular, stale and mixed-account deposits", () => {
  for (const change of [
    { date: today },
    { bank: "b" },
    { value: 50000 },
    { name: "Bonus" },
  ]) {
    assert.deepEqual(
      payroll(
        {
          ...state,
          deposits: [...deposits.slice(1), { ...deposits[0], ...change }],
        },
        today,
      ),
      [],
    );
  }
  assert.deepEqual(payroll({ ...state, deposits }, "2026-02-15"), []);
});
test("monthly payroll uses the last day of a short month", () => {
  const rows = ["2025-11-30", "2025-12-31", "2026-01-31"].map((date) => ({
    ...deposits[0],
    date,
  }));
  const income = payroll({ ...state, deposits: rows }, "2026-02-01");
  const saved = { ...state, cards: [], income };
  assert.equal(forecast(saved, "2026-02-01").events[0].date, "2026-02-28");
  assert.equal(forecast(saved, "2026-03-01").events[0].date, "2026-03-31");
});
test("manual and linked transactions are searchable across account, date, category and merchant", () => {
  const purchase = {
    name: "Blue Cafe",
    date: today,
    category: "FOOD_AND_DRINK",
    value: 1299,
  };
  const s = {
    banks: [],
    cards: [{ id: "c", name: "Apple Card" }],
    expenses: [{ ...purchase, name: "Store", account: "b" }],
    manualExpenses: [{ ...purchase, account: "c" }],
  };
  assert.equal(transactions(s, "apple FOOD drink cafe 2026-01")[0].value, 1299);
  assert.equal(transactions(s, "store").length, 1);
  assert.equal(transactions(s, "missing").length, 0);
  assert.deepEqual(spending(transactions(s), today).groups, [
    ["FOOD_AND_DRINK", 2598],
  ]);
});
test("compare with the prior category median, never a different category", () => {
  const entry = { name: "Cafe", category: "Dining", date: today };
  const rows = [100, 200, 400, 500].map((value) => ({
    ...entry,
    date: shift(today, -31),
    value,
  }));
  const result = spending(
    [
      ...rows,
      ...[900, 901, 10].map((value) => ({ ...entry, value })),
      { ...entry, category: "Travel", value: 5000 },
    ],
    today,
  );
  assert.deepEqual(
    result.unusual.map((t) => t.value),
    [901],
  );
  assert.deepEqual(result.frequent, [{ name: "Cafe", count: 4, total: 6811 }]);
  assert.equal(result.previous.Dining, 1200);
});
test("monthly charges require similar amounts at the same merchant on the same account", () => {
  const rows = [0, -30, -61].map((n) => ({
    name: "Membership",
    account: "one",
    date: shift(today, n),
    value: 1500,
    category: "Entertainment",
  }));
  assert.equal(spending(rows, today).recurring[0].value, 1500);
  assert.deepEqual(
    spending([...rows.slice(1), { ...rows[0], account: "other" }], today)
      .recurring,
    [],
  );
  assert.deepEqual(
    spending([...rows.slice(1), { ...rows[0], value: 2500 }], today).recurring,
    [],
  );
});
