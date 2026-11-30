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
