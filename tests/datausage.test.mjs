import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const D = await lib("datausage");
const { dict } = await lib("i18n");
const en = (k) => dict.en[k];
const trk = (k) => dict.tr[k];

const day = (date, rx, tx = 0, src = "own") => ({ date, rx, tx, src });

test("today, this month and the last 30 days add up the right days", () => {
  // 31 days: Nov 18 .. Dec 18
  const days = [];
  for (let i = 0; i < 31; i++) {
    const d = new Date(2026, 10, 18 + i, 12);
    const date = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    days.push(day(date, 100, 10));
  }
  assert.equal(days[30].date, "2026-12-18");
  const t = D.totals(days);
  assert.deepEqual(t.today, { rx: 100, tx: 10 });
  assert.deepEqual(t.month, { rx: 1800, tx: 180 }, "December 1..18");
  assert.deepEqual(t.last30, { rx: 3000, tx: 300 }, "30 days, today included (not 31)");
  assert.deepEqual(D.totals([]).month, { rx: 0, tx: 0 });
  // the first of the month: this month is today alone
  assert.deepEqual(D.totals([day("2026-11-30", 5), day("2026-12-01", 7)]).month, { rx: 7, tx: 0 });
});

test("dates are local calendar days", () => {
  const d = D.dayDate("2026-03-29");
  assert.equal(d.getFullYear(), 2026);
  assert.equal(d.getMonth(), 2);
  assert.equal(d.getDate(), 29);
  assert.equal(d.getHours(), 12, "noon: a daylight-saving change can't move it to the day before");
});

test("app rows are named, and the ones without an app say why", () => {
  const t = (k) => en(k);
  const a = { name: "chrome", kind: "app", id: "\\device\\x\\chrome.exe", path: "C:\\x\\chrome.exe", icon: null, rx: 1, tx: 1 };
  assert.equal(D.appName(a, t), "chrome");
  assert.equal(D.appTip(a, t), "C:\\x\\chrome.exe");
  assert.equal(D.appTip({ ...a, path: null }, t), "\\device\\x\\chrome.exe", "no file: what Windows calls it");
  assert.equal(D.appName({ ...a, kind: "system", name: "SMB" }, t), "System (SMB)");
  assert.equal(D.appName({ ...a, kind: "system", name: "" }, (k) => trk(k)), "Sistem");
  const none = { ...a, kind: "unattributed", name: "", id: "" };
  assert.equal(D.appName(none, t), en("dataUnattributed"));
  assert.match(D.appTip(none, t), /virtual machine/);
  assert.match(D.appTip(none, (k) => trk(k)), /sanal makine/);
});

test("a day without any record is counted, not guessed", () => {
  const days = [day("2026-12-16", 0, 0, ""), day("2026-12-17", 50, 1, "windows"), day("2026-12-18", 9)];
  assert.equal(D.missingDays(days), 1);
  assert.equal(D.missingDays([]), 0);
});

test("the ranges and the words exist in both languages, and match the backend", () => {
  assert.deepEqual([...D.DATA_RANGES], ["hour", "today", "month"]);
  for (const r of D.DATA_RANGES) assert.ok(D.RANGE_KEY[r] in dict.en && D.RANGE_KEY[r] in dict.tr, r);
  for (const k of Object.keys(dict.en).filter((k) => k.startsWith("data"))) {
    assert.ok(k in dict.tr, k);
    assert.ok(!/</.test(dict.tr[k]) && !/</.test(dict.en[k]), k);
  }
  const rs = read("src-tauri/src/datausage.rs");
  for (const r of ["\"hour\"", "\"month\"", "\"week\""]) assert.ok(rs.includes(r), r);
  // the kinds the backend sends (serde camelCase of the enum)
  for (const k of ["App", "Store", "System", "Unattributed"]) assert.match(rs, new RegExp(`\\n    ${k},`), k);
  // the page is reached from the Network tile, and the backend commands exist
  const page = read("src/routes/+page.svelte");
  assert.match(page, /onHistory\("data"\)/);
  const libRs = read("src-tauri/src/lib.rs");
  assert.match(libRs, /data_usage_days,\n\s+data_usage_apps,/);
  assert.match(libRs, /"data-usage"/);
  assert.match(read("src/lib/DataUsage.svelte"), /listen\("data-usage"/);
  // off the UI's thread, and the listener is there before the first list is asked for
  assert.match(libRs, /async fn data_usage_days\(app: AppHandle\)/);
  const mount = read("src/lib/DataUsage.svelte").split("onMount(() => {")[1];
  assert.ok(mount.indexOf('listen("data-usage"') < mount.indexOf("loadDays()"), "listen first");
  assert.match(mount, /off\.then\(first, first\)/);
});
