import test from "node:test";
import assert from "node:assert/strict";
import { read } from "./load.mjs";

/**
 * Compiles src/lib/tipstate.svelte.ts with real runes, exactly as the app gets it. `hideInsideUpdate` calls
 * tooltip.hide() while a derived is being computed: Svelte treats that like a template/block effect (the case of a
 * focused button that is removed while the view changes, whose focusout hides the tooltip in the middle of an update).
 */
async function loadTooltip() {
  const { compileModule } = await import("svelte/compiler");
  const { stripTypeScriptTypes } = await import("node:module");
  let src = stripTypeScriptTypes(read("src/lib/tipstate.svelte.ts"));
  // the leave watch needs a window; it plays no part here
  src = src.replace(/import \{ watchLeave \} from "\.\/leaveguard";/, "const watchLeave = () => () => {};");
  src += `
export function hideInsideUpdate() {
  const d = $derived.by(() => {
    tooltip.hide();
    return tooltip.open;
  });
  return d;
}
export function writeInsideUpdate() {
  const d = $derived.by(() => {
    tooltip.open = false;
    return 1;
  });
  return d;
}
`;
  let { code } = compileModule(src, { generate: "client", filename: "tipstate.svelte.js" }).js;
  // the browser build of "svelte" (Node's default condition would load the server one, whose untrack is a no-op)
  const client = new URL("../node_modules/svelte/src/index-client.js", import.meta.url).href;
  code = code.replace(/(from\s+)(["'])(svelte(?:\/[^"']+)?)\2/g,
    (_, from, q, spec) => `${from}${q}${spec === "svelte" ? client : import.meta.resolve(spec)}${q}`);
  return import(`data:text/javascript,${encodeURIComponent(code)}`);
}

const rect = { left: 1, top: 2, width: 3, height: 4 };

test("tooltip: hiding it in the middle of a page update does not throw (focused button removed on a view change)", async () => {
  const { tooltip, hideInsideUpdate, writeInsideUpdate } = await loadTooltip();
  // the harness really is the unsafe case: a plain state write there throws
  assert.throws(() => writeInsideUpdate(), /state_unsafe_mutation/);

  tooltip.show("ipucu", rect);
  assert.equal(tooltip.open, true);
  assert.equal(hideInsideUpdate(), false, "an open tooltip closes");
  assert.equal(tooltip.open, false);
  assert.equal(hideInsideUpdate(), false, "hiding a closed tooltip is harmless too");
});

test("tooltip: show and hide still work outside an update", async () => {
  const { tooltip } = await loadTooltip();
  tooltip.show("a", rect, true);
  assert.equal(tooltip.text, "a");
  assert.equal(tooltip.above, true);
  assert.deepEqual(tooltip.rect, rect);
  tooltip.hide();
  assert.equal(tooltip.open, false);
  tooltip.hide();
  assert.equal(tooltip.open, false);
});

/** A stand-in for an element with `use:tip`: only what the action touches. */
function fakeNode() {
  const on = new Map();
  return {
    on,
    addEventListener: (type, f) => on.set(type, f),
    removeEventListener: (type) => on.delete(type),
    getBoundingClientRect: () => rect,
  };
}

test("tooltip: a row removed elsewhere (Apps list changes) does not close the tooltip another row is showing", async () => {
  const { tooltip, tip } = await loadTooltip();
  const disk = fakeNode();
  const app = fakeNode();
  const diskTip = tip(disk, "Samsung SSD");
  const appTip = tip(app, "chrome.exe");
  tooltip.show("Samsung SSD", rect, false, disk); // what the disk row's hover timer does
  appTip.destroy(); // the Apps tile drops a row
  assert.equal(tooltip.open, true, "the disk row's tooltip stays");
  app.on.get?.("mouseleave")?.();
  assert.equal(tooltip.open, true);
  diskTip.update("Samsung SSD · 48 °C");
  assert.equal(tooltip.text, "Samsung SSD · 48 °C", "the open tooltip follows its row's live text");
  disk.on.get("mouseleave")();
  assert.equal(tooltip.open, false, "its own row closes it");
  diskTip.destroy();
});

test("tooltip: hide with an owner closes only that owner's tooltip; hide without one always closes", async () => {
  const { tooltip } = await loadTooltip();
  const a = {};
  const b = {};
  tooltip.show("a", rect, false, a);
  assert.equal(tooltip.owns(a), true);
  assert.equal(tooltip.owns(b), false);
  tooltip.hide(b);
  assert.equal(tooltip.open, true);
  tooltip.hide(a);
  assert.equal(tooltip.open, false);
  tooltip.show("a", rect, false, a);
  tooltip.hide(); // window blur, pointer left the window, a chart's own readout
  assert.equal(tooltip.open, false);
  tooltip.show("chart", rect, true);
  tooltip.hide(a); // a row's leave does not close a chart readout it never opened
  assert.equal(tooltip.open, true);
  tooltip.hide();
});
