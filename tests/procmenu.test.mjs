import test from "node:test";
import assert from "node:assert/strict";
import { read } from "./load.mjs";

/** src/lib/procmenu.svelte.ts compiled with real runes, exactly as the app gets it: a plain object in place of
 *  `$state` would hide the very mistake these tests are about (an answer that never finds its menu). */
async function load() {
  const { compileModule } = await import("svelte/compiler");
  const { stripTypeScriptTypes } = await import("node:module");
  const src = stripTypeScriptTypes(read("src/lib/procmenu.svelte.ts"));
  let { code } = compileModule(src, { generate: "client", filename: "procmenu.svelte.js" }).js;
  code = code.replace(/(from\s+)(["'])([^"']+)\2/g, (_, from, q, spec) => {
    const url = spec.startsWith("./") ? new URL(`../src/lib/${spec.slice(2)}.ts`, import.meta.url).href : import.meta.resolve(spec);
    return `${from}${q}${url}${q}`;
  });
  return import(`data:text/javascript,${encodeURIComponent(code)}`);
}

const { ProcMenu } = await load();
const claude = { name: "claude.exe", pids: [10, 11, 12], count: 3 };
const reading = {
  priority: "normal",
  cores: [0, 1, 2, 3].map((index) => ({ index, on: index !== 2 })),
  coreCount: 4,
  multiGroup: false,
  readable: true,
  why: null,
};

test("the backend's reading reaches the menu it was asked for, and the picker starts from the app's own cores", () => {
  const m = new ProcMenu();
  const { id } = m.open(claude, 5, 6);
  assert.equal(m.cur.info, null, "nothing known yet");
  m.answer(id, reading);
  assert.deepEqual(m.cur.info, reading);
  assert.deepEqual(m.cur.sel, [0, 1, 3]);
  // the same when the submenu was opened before the answer came
  const next = m.open(claude, 5, 6).id;
  m.openSub("cores");
  m.answer(next, reading);
  assert.equal(m.cur.sub, "cores");
  assert.deepEqual(m.cur.sel, [0, 1, 3]);
});

test("an answer for a menu that was closed or replaced is dropped", () => {
  const m = new ProcMenu();
  const old = m.open(claude, 0, 0).id;
  const now = m.open(claude, 0, 0).id; // the same app again: still another menu
  m.answer(old, reading);
  assert.equal(m.cur.info, null);
  assert.equal(m.say(old, "Done", false), false);
  assert.equal(m.cur.msg, "");
  m.close();
  m.answer(now, reading);
  assert.equal(m.cur, null, "a late answer does not bring the menu back");
});

test("choosing cores: toggle, all, and leaving the submenu forgets the choice", () => {
  const m = new ProcMenu();
  m.answer(m.open(claude, 0, 0).id, reading);
  m.openSub("cores");
  m.toggleCore(2);
  assert.deepEqual([...m.cur.sel].sort(), [0, 1, 2, 3]);
  m.toggleCore(0);
  m.toggleCore(1);
  assert.deepEqual([...m.cur.sel].sort(), [2, 3]);
  m.allCores();
  assert.deepEqual(m.cur.sel, [0, 1, 2, 3], "all of them light up");
  m.toggleCore(3);
  m.back();
  m.openSub("cores");
  assert.deepEqual(m.cur.sel, [0, 1, 3], "back to what the app really uses");
});

test("the outcome takes the menu's place", () => {
  const m = new ProcMenu();
  const { id } = m.open(claude, 0, 0);
  m.openSub("priority");
  assert.equal(m.say(id, "Applied", false), true);
  assert.deepEqual([m.cur.msg, m.cur.bad, m.cur.sub, m.cur.confirm], ["Applied", false, null, false]);
});
