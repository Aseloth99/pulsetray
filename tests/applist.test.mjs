import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const A = await lib("applist");
const app = (name, over = {}) => ({ name, cpu: 0, mem: 0, disk: 0, diskRead: 0, diskWrite: 0, gpu: 0, count: 1, pids: [1], ...over });
const names = (l) => l.map((a) => a.name);

test("numbers sort from the highest, names from A to Z, ties do not swap places", () => {
  const list = [app("b.exe", { cpu: 1, mem: 5 }), app("A.exe", { cpu: 9 }), app("c.exe", { cpu: 1, mem: 9 }), app("d.exe", { cpu: 1, mem: 5 })];
  assert.deepEqual(names(A.sortApps(list, "cpu")), ["A.exe", "c.exe", "b.exe", "d.exe"]);
  assert.deepEqual(names(A.sortApps(list, "name")), ["A.exe", "b.exe", "c.exe", "d.exe"]);
  assert.deepEqual(names(A.sortApps(list, "name", true)), ["d.exe", "c.exe", "b.exe", "A.exe"]);
  assert.deepEqual(names(list), ["b.exe", "A.exe", "c.exe", "d.exe"], "the list itself is left alone");
});

test("under the pointer the order stays: new apps join at the end, ended ones leave", () => {
  const next = A.sortApps([app("a", { cpu: 1 }), app("b", { cpu: 50 }), app("new", { cpu: 99 })], "cpu");
  assert.deepEqual(names(A.holdOrder(next, ["a", "gone", "b"])), ["a", "b", "new"]);
});

test("search: every word, the folder too, and a process id", () => {
  const list = [app("chrome.exe", { pids: [120, 4321] }), app("Code.exe", { pids: [77] })];
  assert.deepEqual(names(A.findApps(list, "  CHR ")), ["chrome.exe"]);
  assert.deepEqual(names(A.findApps(list, "4321")), ["chrome.exe"]);
  assert.deepEqual(names(A.findApps(list, "microsoft code", (n) => (n === "Code.exe" ? "C:\\Microsoft VS Code\\Code.exe" : ""))), ["Code.exe"]);
  assert.deepEqual(names(A.findApps(list, "chrome code")), []);
  assert.equal(A.findApps(list, " ").length, 2);
});

test("the tint grows with the load and never passes its end", () => {
  assert.equal(A.heat("cpu", 0, 0), 0);
  assert.ok(A.heat("cpu", 5, 0) < A.heat("cpu", 50, 0));
  assert.equal(A.heat("cpu", 400, 0), 1);
  assert.equal(A.heat("mem", 8, 32), 0.5);
  assert.equal(A.heat("mem", 8, 0), 0, "no total yet");
  assert.equal(A.heat("disk", 1e12, 0), 1);
});

test("the short memory keeps its length, and an app that was gone starts afresh", () => {
  const t = new A.Trail(3);
  for (let i = 1; i <= 5; i++) t.push(i, [app("a", { cpu: i, mem: i * 10 }), ...(i === 4 ? [] : [app("b", { cpu: i })])]);
  assert.deepEqual(t.times, [3, 4, 5]);
  assert.deepEqual(t.of("a"), { cpu: [3, 4, 5], mem: [30, 40, 50] });
  assert.deepEqual(t.of("b").cpu, [5]);
  assert.deepEqual(t.of("nobody"), { cpu: [], mem: [] });
});

test("a command line loses its program's folder, nothing else", () => {
  for (const [cmd, short] of [
    ['"C:\\Program Files\\nodejs\\node.exe" --run "C:\\a b\\x.js"', 'node.exe --run "C:\\a b\\x.js"'],
    ["C:\\Windows\\system32\\svchost.exe -k netsvcs -p", "svchost.exe -k netsvcs -p"],
    ["C:\\Program Files\\App\\app.exe C:\\data\\other.exe", "app.exe C:\\data\\other.exe"],
    ['"node" "C:\\x.js"', 'node "C:\\x.js"'],
    ["python -m http.server", "python -m http.server"],
    ["\\??\\C:\\Windows\\system32\\conhost.exe 0x4", "conhost.exe 0x4"],
    ["", ""],
  ])
    assert.equal(A.shortCommand(cmd), short);
});

test("the page measures only while it is open", () => {
  const page = read("src/lib/AppsView.svelte");
  assert.match(page, /invoke\("apps_watch", \{ on: true \}\)/);
  assert.match(page, /return \(\) => \{\s*invoke\("apps_watch", \{ on: false \}\)/);
  assert.match(page, /listen<AppRow\[\]>\("apps-all"/);
  assert.match(read("src-tauri/src/lib.rs"), /"apps-all"/);
  for (const f of ["AppsView", "AppDetail", "ConnectionList", "AppMenu"]) assert.doesNotMatch(read(`src/lib/${f}.svelte`), /<(button|span|div|p|b)[^>]*\stitle=/, `${f}: tooltips go through use:tip`);
});
