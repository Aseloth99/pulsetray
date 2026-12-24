import test from "node:test";
import assert from "node:assert/strict";
import { lib } from "./load.mjs";

const {
  PRIORITIES,
  SORTS,
  blockedKey,
  coresBlockedKey,
  coresForApply,
  fallbackSort,
  priorityKey,
  resultKey,
  toggleCoreIndex,
  visibleSorts,
} = await lib("proccontrol");
const { dict } = await lib("i18n");

test("the menu offers five priorities, low to high, and never REALTIME", () => {
  assert.deepEqual(
    PRIORITIES.map(([id]) => id),
    ["idle", "below", "normal", "above", "high"],
  );
  assert.ok(!PRIORITIES.some(([id]) => id === "realtime"), "REALTIME is never offered (it can lock up the machine)");
  // Every priority label exists in both languages.
  for (const [, key] of PRIORITIES) {
    assert.ok(key in dict.en && key in dict.tr, key);
  }
});

test("priorityKey maps ids to labels; a real-time process is shown but not offered", () => {
  assert.equal(priorityKey("normal"), "prioNormal");
  assert.equal(priorityKey("high"), "prioHigh");
  assert.equal(priorityKey("realtime"), "prioRealtime", "a process already in real-time is labelled, not hidden");
  assert.equal(priorityKey("bogus"), null);
  assert.equal(priorityKey(null), null);
});

test("the result message reflects what happened, with access-denied taking priority", () => {
  assert.deepEqual(resultKey({ done: 2, denied: 0, failed: 0, own: 0, system: 0 }), { key: "ctrlDone", bad: false });
  assert.deepEqual(resultKey({ done: 0, denied: 1, failed: 0, own: 0, system: 0 }), { key: "ctrlDenied", bad: true });
  // Even a partial success that hit an access-denied asks for admin rights.
  assert.deepEqual(resultKey({ done: 1, denied: 1, failed: 0, own: 0, system: 0 }), { key: "ctrlDenied", bad: true });
  assert.deepEqual(resultKey({ done: 0, denied: 0, failed: 0, own: 2, system: 0 }), { key: "ctrlOwn", bad: true });
  assert.deepEqual(resultKey({ done: 0, denied: 0, failed: 3, own: 0, system: 0 }), { key: "ctrlFailed", bad: true });
  for (const r of [
    { done: 2, denied: 0, failed: 0, own: 0, system: 0 },
    { done: 0, denied: 1, failed: 0, own: 0, system: 0 },
    { done: 0, denied: 0, failed: 0, own: 2, system: 0 },
    { done: 0, denied: 0, failed: 3, own: 0, system: 0 },
  ]) {
    assert.ok(resultKey(r).key in dict.en && resultKey(r).key in dict.tr, resultKey(r).key);
  }
});

test("an app that has closed, or a part of Windows, is told apart from a plain failure", () => {
  const none = { done: 0, denied: 0, failed: 0, own: 0, system: 0 };
  assert.deepEqual(resultKey(none), { key: "ctrlGone", bad: true }, "not one of its processes is left");
  assert.deepEqual(resultKey({ ...none, system: 1 }), { key: "ctrlSystem", bad: true });
});

test("the submenus say why an app can't be changed, and nothing while the answer is on its way", () => {
  const info = { priority: null, cores: [], coreCount: 0, multiGroup: false, readable: false, why: null };
  const said = { gone: "ctrlGone", denied: "ctrlDenied", own: "ctrlOwn", system: "ctrlSystem" };
  for (const [why, key] of Object.entries(said)) {
    assert.equal(blockedKey({ ...info, why }), key);
    assert.equal(coresBlockedKey({ ...info, why }), key);
    assert.ok(dict.en[key] && dict.tr[key], key);
  }
  assert.equal(blockedKey(info), "ctrlUnavailable", "an unknown reason still says something");
  assert.equal(blockedKey(null), null);
  assert.equal(coresBlockedKey(null), null);
  const ok = { ...info, readable: true, priority: "normal", coreCount: 1, cores: [{ index: 0, on: true }] };
  assert.equal(coresBlockedKey(ok), null);
  assert.equal(coresBlockedKey({ ...ok, cores: [] }), "ctrlUnavailable", "priority known, cores not");
  assert.equal(blockedKey({ ...ok, cores: [] }), null, "the priority can still be set");
});

test("toggling a core adds it, toggling again removes it", () => {
  assert.deepEqual(toggleCoreIndex([0, 2], 1), [0, 2, 1]);
  assert.deepEqual(toggleCoreIndex([0, 2, 1], 2), [0, 1]);
  assert.deepEqual(toggleCoreIndex([], 5), [5]);
});

test("Apply sends 'all cores' (an empty list) when every core is chosen or when none is, never a subset-of-none", () => {
  assert.deepEqual(coresForApply([0, 1, 2, 3], 4), [], "all cores chosen = reset to all (empty)");
  assert.deepEqual(coresForApply([], 4), [], "nothing chosen = all cores, never pinned to no core");
  assert.deepEqual(coresForApply([2, 0], 4), [0, 2], "a real subset is sent sorted");
  assert.deepEqual(coresForApply([1], 0), [1], "no core count known yet: send what was chosen");
});

test("disk monitoring off takes the Disk sort tab away and never leaves the list stuck on it", () => {
  assert.deepEqual(SORTS, ["cpu", "mem", "disk", "gpu"]);
  assert.deepEqual(visibleSorts(true), ["cpu", "mem", "disk", "gpu"]);
  assert.deepEqual(visibleSorts(false), ["cpu", "mem", "gpu"], "no Disk tab when disk monitoring is off");
  assert.equal(fallbackSort("disk", false), "cpu", "a list sorted by disk falls back to CPU when it is turned off");
  assert.equal(fallbackSort("disk", true), "disk");
  assert.equal(fallbackSort("gpu", false), "gpu", "other sorts are untouched");
});

test("the new control and disk-monitoring strings exist in both languages", () => {
  const keys = [
    "appPriority", "appCores", "coresAll", "coresApply", "coreNum", "coresGroupNote",
    "ctrlDenied", "ctrlDone", "ctrlFailed", "ctrlOwn", "ctrlGone", "ctrlSystem", "ctrlReading", "ctrlUnavailable",
    "prioRealtime",
    "diskMonitor", "diskMonitorHint",
  ];
  for (const k of keys) {
    assert.ok(k in dict.en && k in dict.tr, `missing ${k}`);
    assert.ok(dict.en[k].trim() && dict.tr[k].trim(), `empty ${k}`);
  }
  // The access-denied message names that admin rights are needed, in both languages.
  assert.match(dict.en.ctrlDenied, /admin/i);
  assert.match(dict.tr.ctrlDenied, /yönetici/i);
  // coreNum carries the {n} placeholder in both languages.
  assert.ok(dict.en.coreNum.includes("{n}") && dict.tr.coreNum.includes("{n}"));
});
