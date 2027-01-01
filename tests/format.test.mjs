import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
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
  assert.match(trts, /export const pc = \(v: number\): string => F\.percent\(v, settings\.lang\);/);
  assert.match(trts, /export const pcText = .*F\.pctText\(value, settings\.lang\);/);
  // the big number in the ring: the sign leads in Turkish
  assert.match(read("src/lib/Donut.svelte"), /settings\.lang === "tr"\}<small class="lead">%<\/small>/);
});

test("numbers are written the language's way: 47,3 MB/sn in Turkish, 47.3 MB/s in English", async () => {
  const f = await lib("format");
  const MB = 1024 ** 2;
  const GB = 1024 ** 3;
  const both = [
    [(l) => f.rate(47.3 * MB, l), "47,3 MB/sn", "47.3 MB/s"],
    [(l) => f.bytes(1.5 * GB, 1, l), "1,5 GB", "1.5 GB"],
    [(l) => f.bytes(16 * GB, 0, l), "16 GB", "16 GB"],
    [(l) => f.rateParts(2457, l).join(" "), "2,4 KB/sn", "2.4 KB/s"],
    [(l) => f.pairBytes(5.6 * GB, 7.2 * GB, false, l), "5,6 / 7,2 GB", "5.6 / 7.2 GB"],
    [(l) => f.size(4.5 * GB, l), "4,5 GB", "4.5 GB"],
    [(l) => f.sizePair(1.77 * 1024 * GB, 1.82 * 1024 * GB, l), "1,77 / 1,82 TB", "1.77 / 1.82 TB"],
    [(l) => f.ghz(3850, l), "3,85 GHz", "3.85 GHz"],
    [(l) => f.cacheSize(1536, l), "1,5 MB", "1.5 MB"],
    [(l) => f.wh(48200, l), "48,2 Wh", "48.2 Wh"],
    [(l) => f.watts(-12340, l), "12,3 W", "12.3 W"],
    [(l) => f.wattsNum(8.25, l), "8,3 W", "8.3 W"],
  ];
  for (const [say, tr, en] of both) assert.deepEqual([say("tr"), say("en")], [tr, en]);
});

test("components take the numbers from tr.ts, which knows the language, never straight from format.ts", () => {
  const { readdirSync } = fs;
  const root = new URL("../src/", import.meta.url);
  const files = readdirSync(root, { recursive: true }).filter((f) => f.endsWith(".svelte"));
  assert.ok(files.length > 20);
  for (const f of files) {
    const src = read(`src/${f.replaceAll("\\", "/")}`);
    const names = /import \{ ([^}]*) \} from "[^"]*format(?:\.ts)?"/.exec(src)?.[1].split(", ") ?? [];
    for (const n of names) assert.ok(!["num", "bytes", "rate", "rateParts", "pairBytes", "size", "sizePair", "ghz", "cacheSize", "wh", "watts", "wattsNum"].includes(n), `${f}: ${n}`);
    // a decimal written by hand would keep its point in Turkish (a point of an SVG line stays one)
    const text = src.split("\n").filter((l) => /toFixed\([1-9]/.test(l) && !/\b[xy]\(|[\w\]]\.[xy]\b|points\(/.test(l));
    assert.deepEqual(text, [], f);
  }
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

test("a narrow chart header drops whole values, never half of one: the peak stays", () => {
  const spark = read("src/lib/Spark.svelte");
  const main = spark.match(/\.read\.wrap \.main \{([^}]*)\}/)?.[1] ?? "";
  // the average wraps BELOW the peak and is clipped there. Above it, as before 1.4.5, the header still lined its parts
  // up by the hidden average, and the peak slipped down onto the chart
  assert.match(main, /flex-flow: row-reverse wrap;/);
  assert.doesNotMatch(main, /align-content/);
  assert.match(spark, /\.read\.wrap \.avg \{\s*order: 1;/);
  assert.match(main, /height: 1\.3em;/);
  assert.match(spark, /<span class="avg">[\s\S]*?\{SEP\}<\/span>\{\/if\}<span class="top"/, "each value a box of its own");
  // a plain space at the edge of such a box is dropped ("tepe %100· 3 dk")
  assert.match(spark, /const SEP = "\\u00a0·\\u00a0";/);
  assert.match(spark, /<span class="ago">\{SEP\}/);
});

test("a rate for a fixed place never has more than four characters", async () => {
  const { rateParts } = await lib("format");
  const cases = [[0, "0 B/s"], [-5, "0 B/s"], [999, "999 B/s"], [1000, "1.0 KB/s"], [2457, "2.4 KB/s"], [20070, "19.6 KB/s"], [102300, "99.9 KB/s"], [102349, "100 KB/s"], [102400, "100 KB/s"], [1023 * 1024, "1.0 MB/s"], [128 * 1048576, "128 MB/s"], [1.2 * 1073741824, "1.2 GB/s"]];
  for (const [n, want] of cases) assert.equal(rateParts(n).join(" "), want, String(n));
  for (let n = 1; n < 1e13; n *= 1.037) {
    const [num, unit] = rateParts(n);
    assert.ok(num.length <= 4 && unit.length <= 4, `${n}: ${num} ${unit}`);
    assert.ok(rateParts(n, "tr")[1].length <= 5, "KB/sn");
  }
});

test("a drive is short of space under a tenth and under 50 GB", async () => {
  const { spaceLow } = await lib("format");
  const GB = 1024 ** 3;
  assert.equal(spaceLow(170 * GB, 1860 * GB), false);
  assert.equal(spaceLow(45 * GB, 1860 * GB), true);
  assert.equal(spaceLow(45 * GB, 240 * GB), false);
  assert.equal(spaceLow(20 * GB, 240 * GB), true);
});
