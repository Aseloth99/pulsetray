import { readFileSync } from "node:fs";
import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const { popupShortcut } = await lib("shortcuts");

const press = (key, code, mods = {}) => ({ key, code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, repeat: false, ...mods });
const ctrl = (key, code, mods = {}) => press(key, code, { ctrlKey: true, ...mods });

test("Ctrl+, opens Settings and Ctrl+Q exits", () => {
  assert.equal(popupShortcut(ctrl(",", "Comma")), "settings");
  assert.equal(popupShortcut(ctrl("q", "KeyQ")), "quit");
  assert.equal(popupShortcut(ctrl("Q", "KeyQ")), "quit", "Caps Lock on");
});

test("the plain keys and other combinations do nothing", () => {
  assert.equal(popupShortcut(press(",", "Comma")), null);
  assert.equal(popupShortcut(press("q", "KeyQ")), null);
  assert.equal(popupShortcut(ctrl("w", "KeyW")), null);
  assert.equal(popupShortcut(ctrl(".", "Period")), null);
  assert.equal(popupShortcut(ctrl("Control", "ControlLeft")), null);
  assert.equal(popupShortcut(ctrl("q", "KeyQ", { shiftKey: true })), null);
  assert.equal(popupShortcut(ctrl(",", "Comma", { shiftKey: true })), null);
  assert.equal(popupShortcut(ctrl("q", "KeyQ", { metaKey: true })), null);
});

test("AltGr (Ctrl+Alt on Windows) never exits: AltGr+Q types @ on a Turkish keyboard", () => {
  assert.equal(popupShortcut(ctrl("@", "KeyQ", { altKey: true })), null);
  assert.equal(popupShortcut(ctrl("q", "KeyQ", { altKey: true })), null);
  assert.equal(popupShortcut(ctrl(",", "Comma", { altKey: true })), null);
});

test("a held key counts once", () => {
  // it is still the shortcut (the webview must not get a held Ctrl+F); the page acts on the first press only
  assert.equal(popupShortcut(ctrl("f", "KeyF", { repeat: true })), "apps");
  const page = readFileSync(new URL("../src/routes/+page.svelte", import.meta.url), "utf8");
  assert.match(page, /if \(shortcut\) \{\s*e\.preventDefault\(\);\s*if \(e\.repeat\) return;/);
});

test("the letter the key types decides, the position only where the layout has no Latin letter", () => {
  // Turkish F layout: the Q position types "f", and "q" sits elsewhere
  assert.equal(popupShortcut(ctrl("f", "KeyQ")), "apps", "what is typed decides");
  assert.equal(popupShortcut(ctrl("a", "KeyF")), null, "the F position of a Turkish F keyboard types a");
  assert.equal(popupShortcut(ctrl("q", "KeyE")), "quit");
  // Turkish Q layout: the comma is the key next to Enter, and the US comma position types "ö"
  assert.equal(popupShortcut(ctrl(",", "Backslash")), "settings");
  assert.equal(popupShortcut(ctrl("ö", "Comma")), null);
  // a Cyrillic layout: no Latin letter on the key, so its position counts
  assert.equal(popupShortcut(ctrl("й", "KeyQ")), "quit");
  assert.equal(popupShortcut(ctrl("а", "KeyF")), "apps");
  assert.equal(popupShortcut(ctrl("р", "KeyH")), "history");
  // the comma by position too (layouts where Ctrl changes what the key reports)
  assert.equal(popupShortcut(ctrl("б", "Comma")), "settings");
});

test("the popup page uses them: Settings opens, Exit goes through quit_app like the tray menu", () => {
  const page = read("src/routes/+page.svelte");
  assert.match(page, /popupShortcut\(e\)/);
  assert.match(page, /shortcut === "quit"[\s\S]{0,120}invoke\("quit_app"\)/);
  assert.match(page, /shortcut === "settings"[\s\S]{0,120}view = "settings"/);
  // the two pages for everyday use: Ctrl+F searches (also when the page is open already), Ctrl+H opens the history
  assert.match(page, /shortcut === "history"[\s\S]{0,120}view = "history"/);
  assert.match(page, /view === "apps"\) appsView\?\.focusSearch\(\)/);
  // the tray menu's Exit is the same call in Rust
  const rust = read("src-tauri/src/lib.rs");
  assert.match(rust, /fn quit_app\(app: AppHandle\) \{\s*app\.exit\(0\);\s*\}/);
  assert.match(rust, /"quit" => app\.exit\(0\),/);
});
