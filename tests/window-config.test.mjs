import test from "node:test";
import assert from "node:assert/strict";
import { read } from "./load.mjs";

const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
const windows = conf.app.windows;

test("the popup, the menu and the mini gauge are all configured", () => {
  assert.deepEqual(windows.map((w) => w.label).sort(), ["hud", "main", "traymenu"]);
});

test("no window runs WebView2's GPU work in-process (the popup flickered and went see-through while resized)", () => {
  // Measured: with --in-process-gpu the whole popup vanished for a frame after most resize steps (and now and
  // then flashed white); without it, not a single frame in the same recording.
  for (const w of windows) {
    assert.ok(!/--in-process-gpu\b/.test(w.additionalBrowserArgs ?? ""), `${w.label} must not use --in-process-gpu`);
  }
});

test("all windows share one browser argument line (WebView2 runs them in one browser process only then)", () => {
  const args = new Set(windows.map((w) => w.additionalBrowserArgs));
  assert.equal(args.size, 1, `different arguments: ${[...args].join(" | ")}`);
});
