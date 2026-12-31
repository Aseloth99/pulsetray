import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const h = await lib("hudorder");

test("the mini gauge offers the new values: VRAM, ping, battery, clock", () => {
  assert.deepEqual([...h.HUD_ITEMS], ["fps", "cpu", "ram", "gpu", "vram", "net", "disk", "ping", "battery", "clock"]);
  // Rust keeps the same list (an unknown name would be dropped there)
  assert.match(read("src-tauri/src/hud.rs"), /ITEMS: \[&str; 10\] = \["fps", "cpu", "ram", "gpu", "vram", "net", "disk", "ping", "battery", "clock"\]/);
});

test("a value turned on goes to the end; the last one can't be turned off", () => {
  assert.deepEqual(h.toggleHudItem(["cpu", "ram"], "clock"), ["cpu", "ram", "clock"]);
  assert.deepEqual(h.toggleHudItem(["cpu", "ram"], "cpu"), ["ram"]);
  assert.deepEqual(h.toggleHudItem(["cpu"], "cpu"), ["cpu"]);
});

test("rows move one place at a time; FPS keeps its place on top", () => {
  assert.deepEqual(h.moveHudItem(["fps", "cpu", "ram", "net"], "net", -1), ["fps", "cpu", "net", "ram"]);
  assert.deepEqual(h.moveHudItem(["cpu", "ram", "net"], "cpu", 1), ["ram", "cpu", "net"]);
  assert.deepEqual(h.moveHudItem(["fps", "cpu", "ram"], "cpu", -1), ["fps", "cpu", "ram"], "already first: no change");
  assert.deepEqual(h.moveHudItem(["cpu", "ram"], "ram", 1), ["cpu", "ram"], "already last: no change");
  assert.deepEqual(h.moveHudItem(["ram", "fps", "cpu"], "cpu", -1), ["fps", "cpu", "ram"], "an older list with FPS in between");
});

test("a stored list keeps the user's order, drops unknown names and repeats", () => {
  const base = ["cpu", "ram", "gpu", "net"];
  assert.deepEqual(h.cleanHudItems(["net", "bogus", "cpu", "net", "clock"], base), ["net", "cpu", "clock"]);
  assert.deepEqual(h.cleanHudItems(["bogus"], base), base);
  assert.deepEqual(h.cleanHudItems(undefined, base), base);
});

test("the gauge shows its rows in the chosen order and only what it can read", () => {
  const hud = read("src/routes/hud/+page.svelte");
  assert.match(hud, /cfg\.items\.filter\(\(k\) => k !== "fps" && HUD_ITEMS\.includes\(k\)\)/);
  assert.match(hud, /if \(!ping\) continue; \/\/ only while a ping test runs/);
  assert.match(hud, /if \(!m\.battery\.present\) continue;/);
  assert.match(hud, /if \(share == null\) continue;/);
  assert.match(hud, /listen<.*>\("ping"/);
  const page = read("src/routes/+page.svelte");
  assert.match(page, /class="hud-order"/);
  assert.match(page, /moveHud\(id, -1\)/);
});

test("the app list's Disk tab shows read and write apart", () => {
  const tile = read("src/lib/tiles/ProcessesTile.svelte");
  assert.match(tile, /sort === "disk" && split\(p\)/);
  assert.match(tile, /↓ \{rd\}<\/span><span class="rw">↑ \{wr\}/);
  const rs = read("src-tauri/src/metrics.rs");
  assert.match(rs, /e\.disk_read \+= p\.read;/);
  assert.match(rs, /e\.disk_write \+= p\.write;/);
});

test("every gauge row has a label colour in both themes", () => {
  const hud = read("src/routes/hud/+page.svelte");
  const light = hud.slice(hud.indexOf("  .card {\n    --k-fps"), hud.indexOf(':global(:root[data-theme="dark"]) .card'));
  for (const id of ["fps", "cpu", "ram", "gpu", "vram", "net", "disk", "ping", "battery", "clock"]) {
    assert.match(light, new RegExp(`--k-${id}:`), id);
  }
});

test("Apps > Disk: a narrow row shows the total on one line (same row height on every tab, the name keeps its room)", () => {
  const p = read("src/lib/tiles/ProcessesTile.svelte");
  assert.match(p, /container: approw \/ inline-size;/);
  assert.match(p, /<span class="rw">↓ \{rd\}<\/span><span class="rw">↑ \{wr\}<\/span><span class="sum">\{amount\(p\)\}<\/span>/);
  assert.match(p, /@container approw \(max-width: 270px\) \{\s*b\.io \.rw \{\s*display: none;\s*\}\s*b\.io \.sum \{\s*display: inline;/);
  assert.doesNotMatch(p, /flex-direction: column;\s*gap: 0;\s*line-height: 1\.25/);
});

test("gauge: VRAM keeps the GPU counters on; the latency row follows live samples and never shows an old number", () => {
  assert.match(read("src-tauri/src/lib.rs"), /hud_shown && \(hud_cfg\.shows\("gpu"\) \|\| hud_cfg\.shows\("vram"\)\)/);
  const hud = read("src/routes/hud/+page.svelte");
  assert.match(hud, /const PING_STALE_MS = 4000;/);
  assert.match(hud, /samples\.find\(\(x\) => x\.target !== GATEWAY\)/, "the router's ~1 ms is not the connection's latency");
  assert.match(hud, /onMetrics\(e\.payload\);\s*dropStalePing\(\);/);
  assert.doesNotMatch(hud, /if \(!running\) \{\s*ping = null;\s*return;/, "continuous mode (running: false) counts too");
});

test("the net row keeps its arrows and units in place; the disk row has the system drive's free space", () => {
  const hud = read("src/routes/hud/+page.svelte");
  assert.match(hud, /\["↓", \.\.\.rateParts\(m\.netDown\)\],\s*\["↑", \.\.\.rateParts\(m\.netUp\)\]/);
  assert.match(hud, /\.half \{\s*display: grid;\s*grid-template-columns: 10px 26px 34px;/);
  assert.match(hud, /const d = m\.sysDrive;/);
  // the window opens as wide as the card
  const width = /\.card \{[^}]*?width: (\d+)px/s.exec(hud)[1];
  assert.equal(JSON.parse(read("src-tauri/tauri.conf.json")).app.windows.find((w) => w.label === "hud").width, Number(width));
  // Rust reads it only for the gauge
  assert.match(read("src-tauri/src/lib.rs"), /if hud_shown && hud_cfg\.shows\("disk"\) \{\s*m\.sys_drive = metrics::system_drive_space\(\);/);
});
