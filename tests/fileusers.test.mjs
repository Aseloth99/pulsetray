import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const F = await lib("fileusers");
const { dict } = await lib("i18n");

const user = (over = {}) => ({ name: "winword.exe", pids: [10], files: ["a", "b", "c", "d", "e"], more: 0, window: null, ...over });

test("a pasted path is asked about at once, other text is not", () => {
  for (const yes of ["C:\\a.txt", ' "D:\\Bir Klasör\\x.docx"', "c:/a/b", "\\\\sunucu\\paylaşım\\x", "file:///C:/a.txt"]) assert.ok(F.looksLikePath(yes), yes);
  for (const no of ["rapor.docx", "https://macik.com.tr", "C:", "C:rapor", "\\\\.\\pipe\\x", "\\\\?\\C:\\x", "", "\\x"]) assert.ok(!F.looksLikePath(no), no);
});

test("every failure has words, a search that was replaced has none", () => {
  for (const code of ["path", "missing", "denied", "unsupported", "whatever"]) assert.ok(dict.en[F.failKey(code)] && dict.tr[F.failKey(code)], code);
  assert.equal(F.failKey("stopped"), null);
  // the codes are those of the backend
  const codes = [...read("src-tauri/src/fileusers.rs").matchAll(/Fail::\w+ => "(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(codes.sort(), ["denied", "failed", "missing", "path", "stopped", "unsupported"]);
});

test("a row names a few files, and never hides a single one behind a button", () => {
  assert.deepEqual(F.firstFiles(user(), false), ["a", "b", "c"]);
  assert.equal(F.restOf(user(), false), 2);
  assert.deepEqual(F.firstFiles(user({ files: ["a", "b", "c", "d"] }), false), ["a", "b", "c", "d"]);
  assert.equal(F.restOf(user({ more: 40 }), true), 40);
  assert.equal(F.restOf(user(), true), 0);
});

test("it asks again by itself only while that is cheap", () => {
  const got = (over) => ({ paths: ["x"], folder: false, apps: [], items: 1, unread: 0, away: 0, more: false, hurried: false, ...over });
  assert.ok(F.cheap(got()));
  assert.ok(!F.cheap(got({ items: 900, folder: true })) && !F.cheap(got({ more: true })));
  assert.ok(F.isWindows(user({ name: "System", pids: [4] })) && !F.isWindows(user()));
});

test("a pasted path on another computer waits for a click", () => {
  assert.deepEqual(F.pasted('"C:\\a.txt"\r\nD:\\b.txt\r\n'), { ask: ['"C:\\a.txt"', "D:\\b.txt"] });
  assert.deepEqual(F.pasted("\\\\sunucu\\paylaşım\\x"), { fill: "\\\\sunucu\\paylaşım\\x" });
  assert.deepEqual(F.pasted("C:\\a.txt\n\\\\sunucu\\x\\y"), { fill: "C:\\a.txt" }, "nor does one hide behind another line");
  // what the program would read as a network path although it does not look like one
  for (const evil of ["file://///evil/s/x", '""\\\\evil\\s\\x', "\u0085\\\\evil\\s\\x"]) assert.deepEqual(F.pasted("C:\\a.txt\n" + evil), { fill: "C:\\a.txt" }, evil);
  assert.equal(F.pasted("bir metin"), null);
  assert.equal(F.pasted(" \n"), null);
});

test("nobody found is no promise when not everything was looked at", () => {
  const got = (over) => ({ paths: ["x"], folder: true, apps: [], items: 9, unread: 0, away: 0, more: false, hurried: false, ...over });
  assert.ok(!F.partial(got()) && !F.partial(got({ away: 3 })));
  assert.ok(F.partial(got({ unread: 1 })) && F.partial(got({ more: true })) && F.partial(got({ hurried: true })));
});

test("the numbers of the questions only grow", () => {
  const n = [F.nextNumber(), F.nextNumber(), F.nextNumber()];
  assert.ok(n[0] < n[1] && n[1] < n[2] && Number.isSafeInteger(n[2]));
});
