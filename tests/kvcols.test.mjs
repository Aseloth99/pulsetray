import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const k = await lib("kvcols");

test("detail rows go into two columns only when the widest row fits in half the width", () => {
  // 460 px wide block: half = (460 - 22) / 2 = 219
  assert.equal(k.wantsTwo(180, 460, 4, false), true);
  assert.equal(k.wantsTwo(215, 460, 4, false), false, "a margin before switching to two columns");
  assert.equal(k.wantsTwo(215, 460, 4, true), true, "...but two columns stay while the row still fits");
  assert.equal(k.wantsTwo(219, 460, 4, true), false, "whole-pixel widths: 1 px of slack for fractional scaling");
  assert.equal(k.wantsTwo(225, 460, 4, true), false, "a row that grows past half goes back to one column");
  assert.equal(k.wantsTwo(100, 460, 1, false), false, "a single row has nothing to pair with");
  assert.equal(k.wantsTwo(100, 230, 4, false), false, "a narrow tile keeps one column");
  // 150 % display, three tile columns: the block is ~297 px; short rows (Disk "Active", "Temperature") still pair up
  assert.equal(k.wantsTwo(110, 297, 2, false), true, "a ~300 px block takes two columns when its rows are short");
  assert.equal(k.wantsTwo(160, 297, 3, false), false, "...but not with a long value (IP address)");
});

test("changing values can only raise the need until the width or the rows change", () => {
  assert.equal(k.nextPeak(0, 180, true), 180);
  assert.equal(k.nextPeak(230, 180, false), 230, "a value that shrank back does not switch to two columns again");
  assert.equal(k.nextPeak(180, 230, false), 230);
  assert.equal(k.nextPeak(230, 180, true), 180, "a new width or new rows start over");
  assert.equal(k.PEAK_HOLD_MS, 60000);
  assert.equal(k.peakExpired(1000, 61000), false);
  assert.equal(k.peakExpired(1000, 61001), true, "a minute after the peak rose, two columns may come back");
});

test("rows that wrap span both columns; the grid gap matches the measurement", () => {
  assert.match(read("src/lib/Kv.svelte"), /class="kv-row" class:span=\{wrap\}/);
  const css = read("src/app.css");
  assert.match(css, /\.kv\.two \{[^}]*column-gap: 22px;/);
  assert.equal(k.COLUMN_GAP, 22);
  assert.match(css, /\.kv\.two > \.span,\n\.kv\.two > :not\(\.kv-row\) \{\n  grid-column: 1 \/ -1;/);
});

test("a detail row does not repeat what the header badge already says", () => {
  // the rule is one mapping (tiledetail.ts badgeRows, tested in tiledetail.test.mjs); each tile goes by it with what
  // its badge really shows
  const disk = read("src/lib/tiles/DiskTile.svelte");
  assert.match(disk, /activeRow = \$derived\(show\("active"\) && !inBadge\("disk", badgeShows, "active"\)\)/);
  assert.match(disk, /tempRow = \$derived\(!!hottest && show\("temp"\) && !inBadge\("disk", badgeShows, "temp"\) && !covered\("temp"\)\)/);
  assert.match(disk, /badgeShows = \$derived\(!adv \? "none" : badgeKind === "temp" && !hottest \? "none" : badgeKind\)/, "no badge in the classic view");
  const cpu = read("src/lib/tiles/CpuTile.svelte");
  assert.match(cpu, /show\("temp"\) && !inBadge\("cpu", badgeShows, "temp"\)/);
  assert.match(cpu, /show\("power"\) && !inBadge\("cpu", badgeShows, "power"\)/);
  const gpu = read("src/lib/tiles/GpuTile.svelte");
  assert.match(gpu, /show\("usage"\) && !inBadge\("gpu", shows, "usage"\)/);
  assert.match(gpu, /show\("temp"\) && !inBadge\("gpu", shows, "temp"\)/);
  assert.match(gpu, /show\("power"\) && !inBadge\("gpu", shows, "power", gpuPowerSaysMore\(s\)\)/, "with a limit the power row says more");
  assert.match(gpu, /\{@const shows = gpuBadgeShows\(badgeKind, s\)\}/, "the same rule as the Customize chips (gpus.ts)");
  assert.match(read("src/lib/tiles/MemoryTile.svelte"), /show\("commit"\) && m\.commitLimit && !inBadge\("memory", shown, "commit"\)/);
  assert.match(read("src/lib/tiles/NpuTile.svelte"), /show\("usage"\) && !inBadge\("npu", badgeShows\(npu\), "usage"\)/);
  const net = read("src/lib/tiles/NetworkTile.svelte");
  assert.match(net, /linkRow = \$derived\(show\("linkSpeed"\) && !!info\?\.speed && !inBadge\("network", badgeKind, "linkSpeed"\)\)/);
  assert.match(net, /kvShown = \$derived\(info != null && \(show\("adapter"\) \|\| show\("ip"\) \|\| linkRow\)\)/, "no empty block when only that row was left");
  assert.match(read("src/lib/tiles/SystemTile.svelte"), /show\("uptime"\) && !inBadge\("system", settings\.badgeOf\("system"\), "uptime"\)/);
  // no tile decides it on its own any more
  for (const f of ["CpuTile", "GpuTile", "MemoryTile", "NpuTile", "NetworkTile", "DiskTile", "SystemTile"]) {
    const src = read(`src/lib/tiles/${f}.svelte`);
    assert.doesNotMatch(src, /show\("\w+"\)[^}\n]*(badgeKind !== |badgeShows\(gpu\) !== |&& !tempBadge|badgeOf\("system"\) === "none")/, f);
  }
});

test("the standalone detail blocks measure themselves for two columns (not the ones beside a donut)", () => {
  for (const f of ["DiskTile", "MemoryTile", "NetworkTile", "SystemTile", "GpuTile"]) {
    assert.match(read(`src/lib/tiles/${f}.svelte`), /<div class="kv( dense)?" use:twoCols>/, f);
  }
  assert.doesNotMatch(read("src/lib/tiles/CpuTile.svelte"), /use:twoCols/, "beside the donut there is no room");
});

test("Disk: read and write share one line in any width; the test notification button is gone", () => {
  const disk = read("src/lib/tiles/DiskTile.svelte");
  assert.match(disk, /\{#if show\("read"\) && show\("write"\)\}\s*<KvPair a=\{\[tr\("read"\), rate\(cur\.read\)\]\} b=\{\[tr\("write"\), rate\(cur\.write\)\]\}/);
  assert.match(disk, /<div class="kv dense" use:twoCols>/);
  const pair = read("src/lib/KvPair.svelte");
  assert.match(pair, /class="kv-row span pair"/, "spans both columns and is left out of the two-column measure");
  assert.match(pair, /column-gap: 22px/, "its halves line up with the columns");
  assert.match(read("src/app.css"), /\.kv\.two\.dense \{\s*grid-auto-flow: row dense;/);
  assert.doesNotMatch(read("src/routes/+page.svelte"), /alertTest|testAlert/);
  assert.doesNotMatch(read("src-tauri/src/lib.rs"), /alert_test/);
});
