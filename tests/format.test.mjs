import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const { mean, percent, pctText } = await lib("format");

test("a percentage is written the language's way: 41% in English, %41 in Turkish", () => {
  assert.equal(percent(41, "en"), "41%");
  assert.equal(percent(41, "tr"), "%41");
  assert.equal(percent(41.6, "tr"), "%42", "whole numbers");
  assert.equal(percent(0, "tr"), "%0");
  assert.equal(percent(100, "tr"), "%100");
  assert.equal(percent(41), "41%", "English unless told otherwise");
  assert.equal(pctText("12.3", "tr"), "%12.3");
  assert.equal(pctText("12.3", "en"), "12.3%");
  assert.equal(pctText(80, "tr"), "%80");
  assert.equal(pctText(80), "80%");
});

test("no tile, chart, gauge or dialog writes its own percent sign", () => {
  // Everything goes through pc / pcText (tr.ts), which know the language. What stays: CSS values (width:{..}%),
  // comments, and the i18n texts (they carry the sign in the right place per language).
  const files = [
    "src/lib/tiles/BatteryTile.svelte",
    "src/lib/tiles/CpuTile.svelte",
    "src/lib/tiles/DiskTile.svelte",
    "src/lib/tiles/GpuTile.svelte",
    "src/lib/tiles/MemoryTile.svelte",
    "src/lib/tiles/NetworkTile.svelte",
    "src/lib/tiles/PingTile.svelte",
    "src/lib/tiles/ProcessesTile.svelte",
    "src/lib/SensorOffer.svelte",
    "src/lib/tiles/SystemTile.svelte",
    "src/lib/tiles/WifiTile.svelte",
    "src/lib/Spark.svelte",
    "src/lib/BatteryHistory.svelte",
    "src/lib/UpdateView.svelte",
    "src/lib/Kv.svelte",
    "src/lib/Tile.svelte",
    "src/lib/AppsView.svelte",
    "src/lib/AppDetail.svelte",
    "src/lib/ConnectionList.svelte",
    "src/lib/HistoryView.svelte",
    "src/lib/LongChart.svelte",
    "src/routes/+page.svelte",
    "src/routes/hud/+page.svelte",
  ];
  for (const f of files) {
    const src = read(f);
    const script = src.replace(/<style[\s\S]*?<\/style>/g, "");
    for (const line of script.split("\n")) {
      const code = line.replace(/\/\/.*$/, "").replace(/<!--.*?-->/g, "");
      if (/^\s*(\*|\/\*)/.test(code)) continue; // a comment block
      if (/style(:[\w-]+)?=/.test(code)) continue; // CSS percentages in a style attribute
      assert.doesNotMatch(code, /\}%|\)\}?%[`"<]|toFixed\(\d?\)\}?%/, `${f}: ${line.trim()}`);
      assert.doesNotMatch(code, /`%\$\{|"%\{/, `${f}: ${line.trim()}`);
    }
  }
  // the helpers themselves
  const trts = read("src/lib/tr.ts");
  assert.match(trts, /export const pc = \(v: number\): string => percent\(v, settings\.lang\);/);
  assert.match(trts, /export const pcText = .*pctText\(value, settings\.lang\);/);
  // the big number in the ring: the sign leads in Turkish
  assert.match(read("src/lib/Donut.svelte"), /settings\.lang === "tr"\}<small class="lead">%<\/small>/);
});

test("mean averages the readings and skips missing ones", () => {
  assert.equal(mean([10, 20, 30]), 20);
  assert.equal(mean([10, null, 30, null]), 20, "gaps are not zeros");
  assert.equal(mean([0, 0, 100]), 100 / 3);
  assert.equal(mean([5]), 5);
});

test("mean of nothing is null, not 0 or NaN", () => {
  assert.equal(mean([]), null);
  assert.equal(mean([null, null]), null);
  assert.equal(mean([Number.NaN, Infinity]), null);
});

test("the chart header shows the average before the peak, in both languages", () => {
  const spark = read("src/lib/Spark.svelte");
  assert.match(spark, /tr\("avgShort"\)[\s\S]*tr\("peak"\)/);
  const i18n = read("src/lib/i18n.ts");
  assert.match(i18n, /avgShort: "avg"/);
  assert.match(i18n, /avgShort: "ort"/);
});
