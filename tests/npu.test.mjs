import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const order = await lib("tileorder");
const g = await lib("gpus");
const d = await lib("tiledetail");
const { dict } = await lib("i18n");

const GIB = 1024 ** 3;
const ALL = ["cpu", "memory", "gpu", "npu", "sensors", "network", "disk", "battery", "ping", "processes", "wifi", "system"];
const entry = (id, visible = true) => ({ id, visible });

test("an existing tile list gets the NPU right after the GPU, the user's order kept", () => {
  const stored = ["system", "gpu", "cpu", "memory", "sensors", "network", "disk", "battery", "ping", "processes", "wifi"].map((id) =>
    entry(id),
  );
  const out = order.placeMissing(stored, ALL.map((id) => entry(id)), ALL);
  assert.deepEqual(
    out.map((x) => x.id),
    ["system", "gpu", "npu", "cpu", "memory", "sensors", "network", "disk", "battery", "ping", "processes", "wifi"],
  );
  assert.equal(out.find((x) => x.id === "npu").visible, true, "shown by default (only where there is an NPU)");
});

test("a new tile whose neighbour isn't in the list goes to the end; nothing is duplicated", () => {
  const out = order.placeMissing([entry("cpu"), entry("disk")], [entry("cpu"), entry("gpu"), entry("npu"), entry("disk")], [
    "cpu",
    "gpu",
    "npu",
    "disk",
  ]);
  // gpu follows cpu; npu then follows gpu
  assert.deepEqual(out.map((x) => x.id), ["cpu", "gpu", "npu", "disk"]);
  const first = order.placeMissing([entry("disk")], [entry("cpu"), entry("disk")], ["cpu", "disk"]);
  assert.deepEqual(first.map((x) => x.id), ["disk", "cpu"], "the first tile of the order has no neighbour: at the end");
  const same = order.placeMissing([entry("cpu", false)], [entry("cpu")], ["cpu"]);
  assert.deepEqual(same, [entry("cpu", false)], "a stored tile keeps its visibility");
});

test("an NPU works from shared memory unless it has a real amount of its own", () => {
  const shared = { dedicatedUsed: 0, dedicatedTotal: 0, sharedUsed: 2 * GIB, sharedTotal: 16 * GIB };
  assert.deepEqual(g.npuMem(shared), { shared: true, used: 2 * GIB, total: 16 * GIB });
  // a token dedicated pool (some drivers report a few MB) is not the memory it works from
  const tiny = { ...shared, dedicatedUsed: 1, dedicatedTotal: 128 * 1024 ** 2 };
  assert.equal(g.npuMem(tiny).shared, true);
  const own = { dedicatedUsed: GIB, dedicatedTotal: 4 * GIB, sharedUsed: 0, sharedTotal: 16 * GIB };
  assert.deepEqual(g.npuMem(own), { shared: false, used: GIB, total: 4 * GIB });
});

test("the NPU tile can draw every chart it offers and names them in both languages", () => {
  const tile = read("src/lib/tiles/NpuTile.svelte");
  assert.match(tile, /<ChartStack tile="npu"/);
  for (const [id] of d.DETAIL.npu.charts) {
    if (id === "none") continue;
    assert.match(tile, new RegExp(`\\b${id}:\\s*\\{`), `the NPU tile can draw "${id}"`);
  }
  for (const [, key] of [...d.DETAIL.npu.rows, ...d.DETAIL.npu.badges, ...d.DETAIL.npu.charts]) {
    assert.ok(dict.en[key] && dict.tr[key], `"${key}" is translated`);
  }
  for (const key of ["npu", "npuTip", "npuShared", "npuDedicated", "npuApps", "npuIdle"]) {
    assert.ok(dict.en[key] && dict.tr[key], `"${key}" is translated`);
  }
  // the chart keys are the ones the store and the backend history write
  assert.match(tile, /series: `npu\.\$\{n\.luid\}\.usage`/);
  assert.match(tile, /series: `npu\.\$\{n\.luid\}\.mem`/);
  assert.match(read("src/lib/metrics.svelte.ts"), /put\(`npu\.\$\{n\.luid\}\.usage`, n\.usage\);/);
  assert.match(read("src/lib/metrics.svelte.ts"), /put\(`npu\.\$\{n\.luid\}\.mem`, share\(mm\.used, mm\.total\)\);/);
  const hist = read("src-tauri/src/history.rs");
  assert.match(hist, /format!\("npu\.\{luid\}\.usage"\)/);
  assert.match(hist, /format!\("npu\.\{luid\}\.mem"\)/);
});

test("without an NPU the tile is neither shown nor listed in Settings", () => {
  const page = read("src/routes/+page.svelte");
  // main view: only with the hardware there
  assert.match(page, /x\.id === "npu"\) return present\[x\.id\]/);
  assert.match(page, /npu: \(cur\.npus\?\.length \?\? 0\) > 0/);
  // Settings > Modules leaves the row out, and the move buttons step over it
  assert.match(page, /const unlisted = \(id: TileId\) => id === "npu" && !present\.npu;/);
  assert.match(page, /\{#if !unlisted\(tile\.id\)\}/);
  assert.match(page, /settings\.move\(modTab, i, -1, unlisted\)/);
  assert.match(page, /settings\.move\(modTab, i, 1, unlisted\)/);
  assert.match(page, /disabled=\{tile\.id === listed\[0\]\}/);
  // it is measured only while it is on screen (it shares the GPU counters)
  assert.match(page, /npu: on\("npu"\),/);
  assert.match(read("src-tauri/src/lib.rs"), /Features \{ processes, gpu, npu, battery, wifi, ping, alerts: false \}/);
  // the tile renders nothing without one (the Customize preview too)
  const tile = read("src/lib/tiles/NpuTile.svelte");
  assert.match(tile, /\{#if npu\}/);
  assert.doesNotMatch(tile, /<(button|span|div|p|b)[^>]*\stitle=/, "tooltips go through use:tip, never title=");
  assert.match(read("src/lib/Icon.svelte"), /\n\s+npu: '</, "Settings > Modules draws the icon named like the tile");
  for (const css of ["src/app.css", "src/glass.css"]) assert.equal(read(css).match(/--npu: #/g)?.length, 2, css + ": light and dark");
});

test("a hidden NPU row is stepped over when moving a module", () => {
  const src = read("src/lib/settings.svelte.ts");
  const move = src.slice(src.indexOf("  move(mode"), src.indexOf("  // ---- per-tile customisation"));
  assert.match(move, /while \(j >= 0 && j < list\.length && skip\?\.\(list\[j\]\.id\)\) j \+= delta;/);
  assert.match(src, /"gpu",\n  "npu",\n  "sensors",/, "the NPU follows the GPU in the default order");
  assert.doesNotMatch(src.match(/const HIDDEN_BY_DEFAULT[^;]*;/)[0], /npu/, "on by default: it only shows where there is one");
});
