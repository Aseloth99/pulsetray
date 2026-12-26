import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const H = await lib("longhist");
const { dict } = await lib("i18n");

const view = (minutes, over = {}) => ({ start: new Date(2026, 11, 24, 10, 0).getTime(), step: 60_000, minutes, series: {}, tops: {}, peaks: {}, oldest: new Date(2026, 11, 24, 10, 0).getTime(), ...over });

test("a line is drawn per stretch of values, never across a hole", () => {
  assert.deepEqual(H.stretches([1, 2, null, 3, null, null, 4, 5]), [[0, 1], [3, 3], [6, 7]]);
  assert.deepEqual(H.stretches([]), []);
  assert.deepEqual(H.stretches([null, null]), []);
  assert.deepEqual(H.stretches([0, 0]), [[0, 1]], "zero is a value");
});

test("time without a recording is marked, but not the time before the first one ever", () => {
  // the history began inside the range: only the hole after it counts
  assert.deepEqual(H.blanks(view([0, 0, 1, 1, 0, 1, 0])), [[4, 4], [6, 6]]);
  // older recordings exist: the PC was off at the start of the range
  assert.deepEqual(H.blanks(view([0, 0, 1, 1], { oldest: new Date(2026, 11, 20).getTime() })), [[0, 1]]);
  assert.deepEqual(H.blanks(view([0, 0])), [], "nothing at all: the page says so in words");
  assert.equal(H.recorded(view([0, 5, 5, 3])), 13);
});

test("time labels sit on round local hours, or on midnights", () => {
  const start = new Date(2026, 11, 24, 10, 25).getTime();
  const six = H.ticks({ ...view(Array(360).fill(1)), start }, "6h");
  assert.deepEqual(six.map((t) => new Date(t.t).getHours()), [11, 12, 13, 14, 15, 16]);
  assert.ok(six.every((t) => new Date(t.t).getMinutes() === 0 && t.x > 0 && t.x < 1));
  assert.equal(six[0].x, 35 / 360);
  const dayStart = new Date(2026, 11, 23, 15, 0).getTime();
  const day = H.ticks({ ...view(Array(288).fill(1)), start: dayStart, step: 300_000 }, "24h");
  assert.deepEqual(day.map((t) => new Date(t.t).getHours()), [16, 20, 0, 4, 8, 12]);
  const week = H.ticks({ ...view(Array(336).fill(1)), start: new Date(2026, 11, 17, 15).getTime(), step: 1_800_000 }, "7d");
  assert.deepEqual(week.map((t) => new Date(t.t).getDate()), [18, 19, 20, 21, 22, 23, 24]);
  assert.ok(week.every((t) => new Date(t.t).getHours() === 0));
  const month = H.ticks({ ...view(Array(360).fill(1)), start: new Date(2026, 10, 24, 15).getTime(), step: 7_200_000 }, "30d");
  assert.deepEqual(month.map((t) => new Date(t.t).getDate()), [25, 30, 5, 10, 15, 20]);
});

test("labels keep their distance from each other and from the edges", () => {
  const at = (...xs) => xs.map((x) => ({ x }));
  assert.deepEqual(H.spaced(at(0.01, 0.1, 0.15, 0.3, 0.98), 0.1).map((t) => t.x), [0.1, 0.3]);
});

test("the pointer finds the nearest recorded slot, not a hole", () => {
  const v = view([1, 1, 0, 0, 0, 0, 0, 0, 0, 1]);
  assert.equal(H.slotAt(v, 0.05), 0);
  assert.equal(H.slotAt(v, 0.25), 1, "one slot into the hole: the last recorded one");
  assert.equal(H.slotAt(v, 0.55), null, "in the middle of it: none");
  assert.equal(H.slotAt(v, 1), 9);
  assert.equal(H.slotAt(v, -3), 0);
  assert.equal(H.slotAt(v, NaN), null);
  assert.equal(H.slotAt(view([]), 0.5), null);
});

test("the scale of a chart follows its highest value", () => {
  assert.equal(H.ceiling([1, null, 7], undefined, [3]), 7);
  assert.equal(H.ceiling([], undefined), 0);
});

test("the ranges and measures are the ones the backend knows", () => {
  const rust = read("src-tauri/src/longhist.rs");
  for (const r of H.HIST_RANGES) assert.ok(rust.includes(`"${r}" =>`), r);
  const page = read("src/lib/HistoryView.svelte");
  for (const [, key] of page.matchAll(/\{ key: "(\w+)"/g)) assert.ok(rust.includes(`"${key}"`), key);
  assert.match(page, /tr\("histBlank"\)/);
  assert.match(page, /offsetMin: -new Date\(\)\.getTimezoneOffset\(\)/, "getTimezoneOffset counts the other way round");
  assert.ok(dict.en.histRecorded.includes("{t}") && dict.tr.histRecorded.includes("{t}"));
});

test("the list of a moment: that of the clicked chart first, only what there is", () => {
  const app = [{ name: "a.exe", avg: 1, max: 2, at: 0, pids: [] }];
  const m = { minutes: 1, lists: { cpu: app, ram: app, gpu: [], disk: app }, firstOnly: false };
  assert.deepEqual(H.orderLists(m, "ram"), ["ram", "cpu", "disk"]);
  assert.deepEqual(H.orderLists(m, "net"), ["cpu", "ram", "disk"]);
  assert.deepEqual(H.orderLists(m, "gpu"), ["cpu", "ram", "disk"]);
  // the backend's lists have the same names
  assert.deepEqual(JSON.parse(read("src-tauri/src/longhist.rs").match(/const LISTS: \[&str; 4\] = (\[.*?\]);/)[1]), H.MOMENT_LISTS);
});

test("a picked moment keeps its place while the charts move on, and is let go when it leaves them", () => {
  const v = view([1, 1, 1, 1]);
  const t = v.start + 2 * v.step;
  assert.equal(H.slotOfTime(v, t), 2);
  assert.equal(H.slotOfTime({ ...v, start: v.start + v.step }, t), 1);
  assert.equal(H.slotOfTime({ ...v, start: v.start + 3 * v.step }, t), null);
  assert.equal(H.slotOfTime(v, v.start + 4 * v.step), null);
});
