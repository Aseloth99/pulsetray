import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const d = await lib("tiledetail");
const { dict } = await lib("i18n");

const rowsOf = (tile) => d.DETAIL[tile].rows.map(([id]) => id);
const badgesOf = (tile) => (d.DETAIL[tile].badges ?? []).map(([id]) => id);

test("the badge -> row mapping only names a tile's own badges and rows", () => {
  for (const [tile, def] of Object.entries(d.DETAIL)) {
    for (const [badge, row] of Object.entries(def.badgeRows ?? {})) {
      assert.ok(badgesOf(tile).includes(badge), `${tile}: badge ${badge}`);
      assert.ok(rowsOf(tile).includes(row), `${tile}: row ${row}`);
      assert.notEqual(badge, "none");
    }
    for (const [row, by] of Object.entries(def.coveredBy ?? {})) {
      assert.ok(rowsOf(tile).includes(row) && rowsOf(tile).includes(by) && row !== by, `${tile}: ${row} covered by ${by}`);
    }
    for (const [row, key] of Object.entries(def.rowTips ?? {})) {
      assert.ok(rowsOf(tile).includes(row), `${tile}: tip for ${row}`);
      assert.ok(key in dict.en && key in dict.tr, `${tile}: ${key}`);
    }
  }
});

test("the mapping is what the tiles did before it existed", () => {
  const map = Object.fromEntries(Object.entries(d.DETAIL).map(([t, def]) => [t, def.badgeRows ?? {}]));
  assert.deepEqual(map, {
    cpu: { temp: "temp", power: "power" },
    memory: { commit: "commit" },
    gpu: { usage: "usage", temp: "temp", power: "power" },
    npu: { usage: "usage" },
    network: { link: "linkSpeed" },
    disk: { active: "active", temp: "temp" },
    battery: {},
    wifi: {},
    ping: {},
    processes: {},
    system: { uptime: "uptime" },
  });
  assert.deepEqual(d.DETAIL.disk.coveredBy, { temp: "health", throttle: "health" }, "the health list names temperatures and slowdowns");
  // badges that don't hide anything: the CPU's clock row also names the base clock, the GPU's VRAM row is elsewhere
  assert.equal(d.badgeRow("cpu", "clock"), undefined);
  assert.equal(d.badgeRow("gpu", "vram"), undefined);
  assert.equal(d.badgeRow("memory", "ram"), undefined);
  assert.equal(d.badgeRow("nope", "temp"), undefined);
});

test("inBadge: the row the badge shows, unless the row says more", () => {
  assert.equal(d.inBadge("disk", "temp", "temp"), true);
  assert.equal(d.inBadge("disk", "active", "temp"), false, "the badge shows something else: the row is on the card");
  assert.equal(d.inBadge("disk", "none", "active"), false);
  assert.equal(d.inBadge("gpu", "power", "power"), true);
  assert.equal(d.inBadge("gpu", "power", "power", true), false, "a power row with the card's limit stays");
  assert.equal(d.inBadge("network", "link", "linkSpeed"), true);
  assert.equal(d.inBadge("system", "uptime", "uptime"), true);
  assert.equal(d.inBadge("system", "none", "uptime"), false);
  assert.equal(d.coveredBy("disk", "temp"), "health");
  assert.equal(d.coveredBy("disk", "active"), undefined);
});

/** A Customize panel's state: `hidden` rows switched off, `missing` options this PC can't measure. */
const ctx = ({ badge, hidden = [], missing = [], saysMore = [] }) => ({
  why: (o) => (missing.includes(o) ? "capNotReported" : undefined),
  shown: (r) => !hidden.includes(r),
  badge,
  saysMore: (r) => saysMore.includes(r),
});

test("the user's question: Disk, temperature row on, badge on temperature -> the chip says the badge shows it", () => {
  assert.equal(d.rowChip("disk", "temp", ctx({ badge: "temp", hidden: ["health"] })), "badge");
  // the badge goes back to Active: the row appears on the card, and the chip looks plainly on
  assert.equal(d.rowChip("disk", "temp", ctx({ badge: "active", hidden: ["health"] })), "on");
  // with the health list on, the temperature is there: the chip says so instead
  assert.equal(d.rowChip("disk", "temp", ctx({ badge: "active" })), "covered");
  // the badge comes first (it is the more visible one)
  assert.equal(d.rowChip("disk", "temp", ctx({ badge: "temp" })), "badge");
  // ... and Active is left out while the badge shows the activity (the default)
  assert.equal(d.rowChip("disk", "active", ctx({ badge: "active" })), "badge");
});

test("chip states: off and can't-be-measured win over everything; a covering row that is off or missing covers nothing", () => {
  assert.equal(d.rowChip("disk", "temp", ctx({ badge: "temp", hidden: ["temp"] })), "off");
  assert.equal(d.rowChip("disk", "temp", ctx({ badge: "temp", missing: ["temp"] })), "missing");
  assert.equal(d.rowChip("disk", "temp", ctx({ badge: "active", missing: ["health"] })), "on", "no health list on this PC");
  assert.equal(d.rowChip("disk", "throttle", ctx({ badge: "active" })), "covered");
  assert.equal(d.rowChip("disk", "throttle", ctx({ badge: "active", hidden: ["health"] })), "on");
  assert.equal(d.rowChip("cpu", "temp", ctx({ badge: "clock" })), "on");
  assert.equal(d.rowChip("cpu", "power", ctx({ badge: "power" })), "badge");
  assert.equal(d.rowChip("cpu", "clock", ctx({ badge: "clock" })), "on", "the clock row names the base clock too");
  assert.equal(d.rowChip("gpu", "power", ctx({ badge: "power" })), "badge");
  assert.equal(d.rowChip("gpu", "power", ctx({ badge: "power", saysMore: ["power"] })), "on", "the card has a power limit");
  assert.equal(d.rowChip("gpu", "usage", ctx({ badge: "usage" })), "badge");
  assert.equal(d.rowChip("wifi", "signal", ctx({ badge: "signal" })), "on", "the Wi-Fi signal row stays under its badge");
  // no saysMore given: same as false
  assert.equal(d.rowChip("gpu", "power", { why: () => undefined, shown: () => true, badge: "power" }), "badge");
});

test("the new rows: CPU and GPU limits, the drives' heat slowdown, on by default", () => {
  assert.ok(rowsOf("cpu").includes("limit"));
  assert.ok(rowsOf("gpu").includes("limit"));
  assert.ok(rowsOf("disk").includes("throttle"));
  assert.deepEqual(d.cleanDetails({ cpu: { hide: ["limit"] } }).cpu.hide, ["limit"], "it can be turned off and stays off");
  assert.deepEqual(d.cleanDetails({}), {}, "nothing stored: every row on");
  assert.equal(d.DETAIL.cpu.rowTips.limit, "limitRowCpuTip");
  assert.equal(d.DETAIL.disk.rowTips.throttle, "throttleRowTip");
});

test("Customize shows the state of every row chip, with a tooltip and a note for the marks", () => {
  const page = read("src/routes/+page.svelte");
  assert.match(page, /\{@const state = caps\.rowChip\(tile\.id, id\)\}/);
  assert.match(page, /class:elsewhere=\{state === "badge" \|\| state === "covered"\}/);
  assert.match(page, /use:tip=\{rowChipTip\(tile\.id, id, state\)\}/);
  assert.match(page, /if \(state === "badge"\) return tr\("rowInBadgeTip"\);/);
  assert.match(page, /return tr\("rowCoveredTip"\)\.replace\("\{n\}", key \? tr\(key\) : ""\);/);
  assert.match(page, /rowStates\.includes\("badge"\)[\s\S]*tr\("rowInBadgeNote"\)/);
  assert.match(page, /rowStates\.includes\("covered"\)[\s\S]*tr\("rowCoveredNote"\)/);
  assert.match(page, /\.chip\.on\.elsewhere \{/);
  // its own class: the page's ".mark" is the absolutely placed resize corner (the marks ended up there once)
  assert.match(page, /<i class="where pill" aria-hidden="true"><\/i>/);
  assert.match(page, /\n  \.where \{\n    display: inline-block;/);
  assert.doesNotMatch(page, /class="mark (pill|list)"/);
  const caps = read("src/lib/caps.svelte.ts");
  assert.match(caps, /rowChip\(tile: TileId, row: string\): RowChip \{/);
  assert.match(caps, /const badge = this\.badge\(tile\);/, "the badge the tile shows (what this PC can measure)");
  // the GPU: the card the tile shows (its tab), with the tile's own rules (gpus.ts)
  assert.match(caps, /const gpu = tile === "gpu" \? shownGpu\(store\.data\?\.gpus \?\? \[\], store\.gpuTab\) : undefined;/);
  assert.match(caps, /badge: gpu \? gpuBadgeShows\(badge, gpu\.sensors\) : badge,/);
  assert.match(caps, /saysMore: \(r\) => !!gpu && r === "power" && gpuPowerSaysMore\(gpu\.sensors\)/);
  const tile = read("src/lib/tiles/GpuTile.svelte");
  assert.match(tile, /const gpu = \$derived\(shownGpu\(m\.gpus, store\.gpuTab\)\);/);
  assert.match(tile, /onclick=\{\(\) => \(store\.gpuTab = g\.luid\)\}/);
  assert.doesNotMatch(tile, /let chosen|function badgeShows/, "no second copy of the rules");
});

test("the chip tooltips are formal Turkish and say how to get rid of the row", () => {
  assert.match(dict.tr.rowInBadgeTip, /^Başlık rozetinde gösteriliyor/);
  assert.match(dict.tr.rowInBadgeTip, /Rozet başka bir şeye geçerse kartta görünür\./);
  assert.match(dict.tr.rowInBadgeTip, /Hiç görünmesin istiyorsanız kapatın\.$/);
  assert.match(dict.en.rowInBadgeTip, /header badge/);
  assert.match(dict.en.rowInBadgeTip, /Turn it off if you never want it\.$/);
  assert.match(dict.tr.rowCoveredTip, /\{n\}/);
  assert.match(dict.en.rowCoveredTip, /\{n\}/);
});

test("the memory tile lists the modified page list as its own row (Task Manager keeps it out of 'in use')", () => {
  const rows = rowsOf("memory");
  assert.equal(rows.indexOf("modified"), rows.indexOf("cached") + 1);
  for (const lang of ["en", "tr"]) {
    assert.ok(dict[lang].modifiedMem && dict[lang].modifiedMemTip, lang);
  }
  assert.match(
    read("src/lib/tiles/MemoryTile.svelte"),
    /show\("modified"\) && m\.memModified && \[tr\("modifiedMem"\), bytes\(m\.memModified\), tr\("modifiedMemTip"\)\]/,
  );
});
