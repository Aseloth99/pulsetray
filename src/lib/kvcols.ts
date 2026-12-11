/**
 * Two columns for a block of detail rows (`.kv`) when every row fits in half its width; otherwise one column.
 *
 * Decided on the real layout, so fonts, DPI, the Windows scale and the window size are all accounted for: a row
 * needs its label's width + its value's full width (`scrollWidth`, also while it is cut) + the gap between them.
 * Rows that wrap (`.span`, e.g. a long drive model) always take the whole width. A small margin keeps a value that
 * grows by a digit from flipping the layout back and forth every second.
 */
export const COLUMN_GAP = 22; // app.css `.kv.two` column-gap
const LABEL_GAP = 10; // Kv.svelte `.kv-row` gap
const MARGIN = 12;
const MIN_WIDTH = 300;

/** Pure decision (tested): `need` = widest row, `width` = the block's width, `two` = the current layout. */
export function wantsTwo(need: number, width: number, rows: number, two: boolean): boolean {
  if (rows < 2 || width < MIN_WIDTH) return false;
  const half = (width - COLUMN_GAP) / 2;
  return two ? need <= half : need <= half - MARGIN;
}

export function twoCols(node: HTMLElement) {
  let two = false;
  let frame = 0;
  const measure = () => {
    frame = 0;
    const rows = Array.from(node.querySelectorAll<HTMLElement>(":scope > .kv-row:not(.span)"));
    let need = 0;
    for (const r of rows) {
      const [k, v] = Array.from(r.children) as HTMLElement[];
      if (k && v) need = Math.max(need, k.offsetWidth + v.scrollWidth + LABEL_GAP);
    }
    const on = wantsTwo(need, node.clientWidth, rows.length, two);
    if (on !== two) {
      two = on;
      node.classList.toggle("two", on);
    }
  };
  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(measure);
  };
  const resize = new ResizeObserver(schedule);
  resize.observe(node);
  const change = new MutationObserver(schedule);
  change.observe(node, { childList: true, subtree: true, characterData: true });
  schedule();
  return {
    destroy() {
      resize.disconnect();
      change.disconnect();
      if (frame) cancelAnimationFrame(frame);
    },
  };
}
