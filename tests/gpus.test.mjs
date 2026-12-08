import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const g = await lib("gpus");
const card = (luid, name, vramTotal = 0) => ({ luid, name, vramTotal });
const rtx = card("luid_0x00000000_0x00012ab2", "NVIDIA GeForce RTX 4070", 12 * 2 ** 30);
const igpu = card("luid_0x00000000_0x000155b7", "AMD Radeon(TM) Graphics", 512 * 2 ** 20);

test("the tabs are named like the GPU tile's: short names, identical cards numbered", () => {
  assert.deepEqual(g.gpuLabels([rtx, igpu]), ["GeForce RTX 4070", "Radeon Graphics"]);
  const twin = [card("a", "NVIDIA GeForce RTX 3090"), card("b", "NVIDIA GeForce RTX 3090"), igpu];
  assert.deepEqual(g.gpuLabels(twin), ["GeForce RTX 3090 #1", "GeForce RTX 3090 #2", "Radeon Graphics"]);
  assert.deepEqual(g.gpuLabels([]), []);
});

test("the main GPU is the one with the most dedicated memory", () => {
  assert.equal(g.primaryGpu([igpu, rtx]), rtx);
  assert.equal(g.primaryGpu([igpu]), igpu);
  assert.equal(g.primaryGpu([]), undefined);
});

test("the chosen GPU is remembered by name, so it survives the new LUIDs of a restart", () => {
  assert.equal(g.gpuKey([rtx, igpu], igpu.luid), "AMD Radeon(TM) Graphics#1");
  assert.equal(g.gpuKey([rtx, igpu], "luid_gone"), null);
  const after = [card("luid_new_1", rtx.name, rtx.vramTotal), card("luid_new_2", igpu.name, igpu.vramTotal)];
  assert.equal(g.findGpu(after, g.gpuKey([rtx, igpu], igpu.luid))?.luid, "luid_new_2");
  // two identical cards: the second stays the second
  const twin = [card("a", "RTX 3090"), card("b", "RTX 3090")];
  assert.equal(g.gpuKey(twin, "b"), "RTX 3090#2");
  assert.equal(g.findGpu(twin, "RTX 3090#2")?.luid, "b");
  assert.equal(g.findGpu([card("c", "RTX 3090")], "RTX 3090#2")?.luid, "c", "one of them gone: the one of that name");
  // a card that is gone (or nothing stored): none, and the tile falls back to the main GPU
  assert.equal(g.findGpu([rtx, igpu], "Intel(R) Arc(TM) A770#1"), undefined);
  assert.equal(g.findGpu([rtx, igpu], null), undefined);
  assert.equal(g.findGpu([rtx, igpu], ""), undefined);
});

test("only a well-formed key is read back from the settings file", () => {
  assert.ok(g.validGpuKey("NVIDIA GeForce RTX 4070#1"));
  assert.ok(g.validGpuKey("A#B#12"), "a # inside the name is fine");
  for (const bad of [null, 3, "", "#1", "RTX 4070", "RTX 4070#", "RTX#123", "x".repeat(300) + "#1", { name: "a" }]) {
    assert.equal(g.validGpuKey(bad), false, JSON.stringify(bad));
  }
});

test("each GPU tab lists its own adapter's apps, nothing while the backend has no list for it", () => {
  const procs = [{ name: "game.exe", gpu: 60 }];
  const by = [
    { luid: rtx.luid, procs },
    { luid: igpu.luid, procs: [] },
  ];
  assert.equal(g.procsOn(by, rtx.luid), procs);
  assert.deepEqual(g.procsOn(by, igpu.luid), []);
  assert.equal(g.procsOn(by, "luid_new"), undefined);
  assert.equal(g.procsOn(undefined, rtx.luid), undefined, "an older backend without the per-GPU lists");
});

test("the app list's GPU tabs hang together with the backend and the settings", () => {
  const tile = read("src/lib/tiles/ProcessesTile.svelte");
  assert.match(tile, /sort === "gpu" && show\("tabs"\) && m\.gpus\.length > 1/, "only on the GPU tab, with its tab bar, with 2+ GPUs");
  assert.match(tile, /findGpu\(m\.gpus, settings\.procGpu\) \?\? primaryGpu\(m\.gpus\)/, "a GPU that is gone falls back to the main one");
  assert.match(tile, /settings\.procGpu = key;\s+settings\.save\(\);/);
  assert.match(tile, /procsOn\(m\.topGpuByAdapter, gpuSel\.luid\)/);
  assert.match(tile, /use:tip=\{g\.name\}/, "the full card name as a tooltip, never title=");
  assert.doesNotMatch(tile, /<(button|span|div)[^>]*\stitle=/);
  const s = read("src/lib/settings.svelte.ts");
  assert.match(s, /procGpu: this\.procGpu,/, "saved");
  assert.match(s, /this\.procGpu = s\.procGpu;/, "loaded");
  assert.match(s, /procGpu: validGpuKey\(raw\.procGpu\) \? raw\.procGpu : null,/);
  const store = read("src/lib/metrics.svelte.ts");
  assert.match(store, /topGpuByAdapter\?: AdapterProcs\[\];/);
  const rust = read("src-tauri/src/metrics.rs");
  assert.match(rust, /pub top_gpu_by_adapter: Vec<AdapterProcs>,/, "serialized as topGpuByAdapter (camelCase)");
  assert.match(rust, /pub struct AdapterProcs \{\s+pub luid: String,\s+pub procs: Vec<ProcInfo>,/);
});
