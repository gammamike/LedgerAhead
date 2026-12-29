import test from "node:test";
import assert from "node:assert/strict";
import {
  amount,
  cardIssues,
  applyDueDay,
  paymentLog,
  forecast,
  savingsProjection,
  shift,
  spending,
  reviewSpending,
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
    cards: [{ id: "c", name: "Travel Card" }],
    expenses: [{ ...purchase, name: "Store", account: "b" }],
    manualExpenses: [{ ...purchase, account: "c" }],
  };
  assert.equal(transactions(s, "travel FOOD drink cafe 2026-01")[0].value, 1299);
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

test("missing card fields explain coverage until confirmed", () => {
  const card = { linked: true, updated, review: true, paid: 0 };
  assert.deepEqual(cardIssues(card, today), ["Due date missing.", "Statement balance missing."]);
  assert.equal(amount(card), null);
  const verified = { ...card, due: "2026-02-05", confirmed: 1500, checked: today };
  assert.deepEqual(cardIssues(verified, today), []);
  assert.equal(forecast({...state, savings:[{available:90000}], cards:[verified], income:[]}, today).low, 8500);
});

test("monthly due dates clamp to month end and keep unpaid dates visible", () => {
  const c = { manualDue:true, dueDay:31, due:"2026-01-31", confirmed:400 };
  applyDueDay(c, "2026-02-05");
  assert.equal(c.due, "2026-01-31");
  c.issue = "2026-02-04";
  applyDueDay(c, "2026-02-05");
  assert.equal(c.due, "2026-02-28");
  assert.equal(amount(c), null);
  c.issue = "2026-03-04";
  applyDueDay(c, "2026-03-05");
  assert.equal(c.due, "2026-03-31");
  const bank = {due:"2026-03-25", dueDay:31, issue:"2026-04-02"};
  applyDueDay(bank, "2026-04-03");
  assert.equal(bank.due,"2026-03-25");
});

test("a paid cycle advances once without copying its zero into the next bill", () => {
  const card = {
    manualDue: true, dueDay: 15, due: "2026-12-15",
    confirmed: 0, checked: "2026-12-10", statement: 20000,
  };
  applyDueDay(card, "2026-12-16");
  assert.equal(card.due, "2027-01-15");
  assert.equal(amount(card), null);
  applyDueDay(card, "2027-01-16");
  assert.equal(card.due, "2027-01-15");
  assert.ok(cardIssues(card, "2027-01-16").includes("Check overdue payment."));
});

test("payment history pairs posted entries once and keeps reversals separate", () => {
  const card = {account:"c", date:"2026-02-01", amount:5512, card:true, reversal:false};
  const debit = {...card, account:"b", date:"2026-02-06", card:false};
  const data = {cards:[{id:"c",name:"Travel"}], banks:[{id:"b",name:"Daily"}],
    payments:[card, debit, {...card, reversal:true, date:"2026-02-07"}]};
  const rows = paymentLog(data);
  assert.equal(rows[0].reversal, true);
  assert.equal(rows[0].possible, undefined);
  assert.equal(rows[2].possible.name, "Daily");
  assert.equal(rows[1].possible.name, "Travel");
  assert.equal(rows.filter(p => p.card && !p.reversal).length, 1);
  assert.equal(card.possible, undefined);
  debit.date = "2026-02-08";
  assert.ok(paymentLog(data).every(p => !p.possible));
});

test("a checking payment with two plausible cards is never assigned", () => {
  const p = {account:"a", amount:1234, card:true, reversal:false, date:"2026-03-01"};
  const rows = paymentLog({cards:[{id:"a",name:"A"},{id:"b",name:"B"}],
    banks:[{id:"c",name:"C"}], payments:[p,{...p,account:"b"},{...p,card:false,account:"c"}]});
  assert.ok(rows.every(r => !r.possible));
});

test("review groups repeat charges across accounts and ignores non-purchases", () => {
  const t = {date:today, name:"Blue Cafe", category:"FOOD_AND_DRINK", value:725, account:"one"};
  const rows = [t, {...t, name:" BLUE   cafe ", date:shift(today,-2), account:"two"},
    {...t, value:726}, {...t, date:shift(today,-3)}, {...t, pending:true},
    {...t, date:shift(today,1)}, {...t, value:-725}, {...t, category:"TRANSFER_OUT"},
    {...t, category:"LOAN_PAYMENTS"}, {...t, category:"INCOME"}];
  const report = reviewSpending(rows, today);
  assert.equal(report.duplicates.length, 1);
  assert.deepEqual(report.duplicates[0].entries, rows.slice(0,2));
  assert.equal(report.duplicates[0].extra, 725);
  assert.equal(report.savings.length, 0);
  assert.equal(report.large.length, 4);
  assert.equal(reviewSpending(rows.filter(t => t.account === "two"), today).duplicates.length, 0);
});
test("review explains a monthly price increase with three postings from the same account", () => {
  const rows = [0,-30,-61].map(n => ({date:shift(today,n), account:"a", name:"Stream",
    category:"ENTERTAINMENT", value:n ? 1000 : 1450}));
  assert.equal(reviewSpending(rows,today).increases[0].change,450);
  assert.equal(reviewSpending([{...rows[0],account:"b"},...rows.slice(1)],today).increases.length,0);
  const steady = reviewSpending([{...rows[0],value:1000},...rows.slice(1)],today);
  assert.equal(steady.cycles.get(steady.recurring[0]).length,3);
});
test("savings examples use the actual merchant average and exclude repeats", () => {
  const rows = [0,-4,-8].map(n=>({date:shift(today,n),name:"Cafe",category:"FOOD_AND_DRINK",value:1000+n}));
  const report = reviewSpending(rows,today);
  assert.equal(report.savings[0].average,996);
  assert.equal(report.savings[0].total,2988);
  assert.equal(reviewSpending([...rows,rows[0]],today).savings.length,0);
  assert.equal(reviewSpending(rows.map(t=>({...t,category:"MEDICAL"})),today).savings.length,0);
});

const savingsState = {
  banks:[{id:"checking", available:30000, updated}], selected:"checking",
  savings:[{id:"save", available:100000, updated}],
  cards:[{name:"Test Card", statement:130000, due:"2026-02-15", updated}],
  income:[{name:"Work",bank:"save",value:250000,date:"2026-02-05",repeat:"14"}]
};
const goal = {source:"save", destination:"Savings goal", amount:200000, date:"2026-01-31", other:20000};
test("two paychecks in savings fund card shortfall and a monthly investment once", () => {
  const p = savingsProjection(savingsState, goal, "2026-02-01");
  assert.equal(p.pay,500000);
  assert.equal(p.left,150000);
  assert.equal(p.cash,280000);
  assert.equal(p.checking,0);
  assert.equal(p.savings,280000);
  assert.equal(p.steps.find(e=>e.kind==="move").value,120000);
  assert.equal(p.steps.find(e=>e.kind==="goal").date,"2026-02-28");
  assert.equal(p.gap,null);
  assert.equal(forecast(savingsState, "2026-02-01").low,-100000);
});
test("a later deposit cannot erase an earlier shortfall", () => {
  const p = savingsProjection(savingsState,{...goal,date:"2026-02-05"},"2026-02-01");
  assert.equal(p.cash,280000);
  assert.deepEqual(p.gap,{account:"savings",date:"2026-02-05",amount:100000});
  assert.ok(savingsProjection(savingsState,{...goal,source:"gone"}, today).unavailable);
});
test("savings payroll can be suggested without being credited to checking", () => {
  const input = {...savingsState, income:[], deposits:deposits.map(d=>({...d,bank:"save"}))};
  assert.equal(payroll(input,today)[0].bank,"save");
});
test("required charges remain in totals but skip routine suggestions and keep important flags", () => {
  const bill = {name:"Property Co", account:"a", value:150000, category:"RENT_AND_UTILITIES"};
  const data = {banks:[],cards:[],manualExpenses:[],expenses:[0,-30,-60].map((n,i)=>({...bill,id:"t"+i,date:shift(today,n)})),
    expenseRules:[{account:"a",merchant:"property co",kind:"Rent",review:"2026-08-01"}]};
  const run = () => reviewSpending(transactions(data), today);
  assert.equal(run().required.length,1);
  assert.equal(run().recurring.length,0);
  assert.equal(run().groups[0][1],150000);
  assert.equal(run().flexible.groups.length,0);
  data.expenses[0].value = 155000;
  assert.equal(run().increases.length,1);
  data.expenses.push({...data.expenses[0],id:"copy", account:"b"});
  assert.equal(run().duplicates.length,1);
  assert.equal(run().required.length,1);
  data.expenseRules.push({account:"a",id:"t0",kind:"Flexible"});
  assert.equal(run().required.length,0);
});

test("review dates can bring back a lease outside the rolling spending window", () => {
  const t = {id:"rent",account:"c",date:"2025-03-01",category:"GENERAL_SERVICES",name:"Lease",value:140000};
  const rule = {account:"c",id:"rent",kind:"Rent",review:today};
  const data = {banks:[],cards:[],expenses:[t],manualExpenses:[],expenseRules:[rule]};
  const rows = transactions(data);
  assert.equal(rows[0].category,"Rent");
  assert.equal(reviewSpending(rows,shift(today,-1)).reminders.length,0);
  assert.equal(reviewSpending(rows,today).reminders.length,1);
  assert.equal(reviewSpending(rows,today).groups.length,0);
});
