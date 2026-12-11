import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const k = await lib("kvcols");

test("detail rows go into two columns only when the widest row fits in half the width", () => {
  // 460 px wide block: half = (460 - 22) / 2 = 219
  assert.equal(k.wantsTwo(180, 460, 4, false), true);
  assert.equal(k.wantsTwo(215, 460, 4, false), false, "a margin before switching to two columns");
  assert.equal(k.wantsTwo(215, 460, 4, true), true, "...but two columns stay while the row still fits");
  assert.equal(k.wantsTwo(225, 460, 4, true), false, "a row that grows past half goes back to one column");
  assert.equal(k.wantsTwo(100, 460, 1, false), false, "a single row has nothing to pair with");
  assert.equal(k.wantsTwo(100, 280, 4, false), false, "a narrow tile keeps one column");
});

test("rows that wrap span both columns; the grid gap matches the measurement", () => {
  assert.match(read("src/lib/Kv.svelte"), /class="kv-row" class:span=\{wrap\}/);
  const css = read("src/app.css");
  assert.match(css, /\.kv\.two \{[^}]*column-gap: 22px;/);
  assert.equal(k.COLUMN_GAP, 22);
  assert.match(css, /\.kv\.two > \.span,\n\.kv\.two > :not\(\.kv-row\) \{\n  grid-column: 1 \/ -1;/);
});

test("a detail row does not repeat what the header badge already says", () => {
  const disk = read("src/lib/tiles/DiskTile.svelte");
  assert.match(disk, /activeRow = \$derived\(show\("active"\) && !\(adv && badgeKind === "active"\)\)/);
  assert.match(disk, /tempRow = \$derived\(!!hottest && show\("temp"\) && !\(adv && badgeKind === "temp"\)\)/);
  assert.match(read("src/lib/tiles/CpuTile.svelte"), /show\("temp"\) && !tempBadge/);
  assert.match(read("src/lib/tiles/CpuTile.svelte"), /show\("power"\) && badgeKind !== "power"/);
  const gpu = read("src/lib/tiles/GpuTile.svelte");
  assert.match(gpu, /show\("usage"\) && badgeShows\(gpu\) !== "usage"/);
  assert.match(gpu, /show\("temp"\) && badgeShows\(gpu\) !== "temp"/);
  assert.match(read("src/lib/tiles/MemoryTile.svelte"), /show\("commit"\) && m\.commitLimit && badgeKind !== "commit"/);
  assert.match(read("src/lib/tiles/NetworkTile.svelte"), /show\("linkSpeed"\) && badgeKind !== "link"/);
  assert.match(read("src/lib/tiles/SystemTile.svelte"), /show\("uptime"\) && settings\.badgeOf\("system"\) === "none"/);
});

test("the standalone detail blocks measure themselves for two columns (not the ones beside a donut)", () => {
  for (const f of ["DiskTile", "MemoryTile", "NetworkTile", "SystemTile", "GpuTile"]) {
    assert.match(read(`src/lib/tiles/${f}.svelte`), /<div class="kv" use:twoCols>/, f);
  }
  assert.doesNotMatch(read("src/lib/tiles/CpuTile.svelte"), /use:twoCols/, "beside the donut there is no room");
});
