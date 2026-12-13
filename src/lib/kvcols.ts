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
// Low on purpose: at 150 % with three tile columns a block is ~300 px wide, and `need` already keeps every value whole.
const MIN_WIDTH = 240;

/** Pure decision (tested): `need` = widest row, `width` = the block's width, `two` = the current layout. */
export function wantsTwo(need: number, width: number, rows: number, two: boolean): boolean {
  if (rows < 2 || width < MIN_WIDTH) return false;
  const half = (width - COLUMN_GAP) / 2;
  // offsetWidth / scrollWidth are whole pixels: at 125 % / 150 % the real need can be up to 1 px more.
  return two ? need + 1 <= half : need <= half - MARGIN;
}

/**
 * The need the decision uses (tested). Values that change while the width and the rows stay the same only ever
 * raise it, so they can switch two columns to one but not straight back: a value that grows past half and shrinks
 * again does not flip the tile's height (and the popup's) back and forth. A new width, added / removed rows, or
 * PEAK_HOLD_MS since the peak last rose start over, so a moment's long value (a burst of traffic, a long address
 * while the network changes, the other language's labels) doesn't keep a tile in one column for the whole session.
 * A value going back and forth across the limit switches the layout at most once a minute.
 */
export const PEAK_HOLD_MS = 60_000;
export function nextPeak(peak: number, need: number, restart: boolean): number {
  return restart ? need : Math.max(peak, need);
}
export function peakExpired(raisedAt: number, now: number): boolean {
  return now - raisedAt > PEAK_HOLD_MS;
}

export function twoCols(node: HTMLElement) {
  let two = false;
  let frame = 0;
  let peak = 0;
  let raisedAt = 0;
  let width = -1;
  let restart = true;
  let alive = true;
  const measure = () => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    const w = node.clientWidth;
    if (w === 0) return; // hidden (display: none): keep the layout until it is shown again
    const rows = Array.from(node.querySelectorAll<HTMLElement>(":scope > .kv-row:not(.span)"));
    let need = 0;
    for (const r of rows) {
      const [k, v] = Array.from(r.children) as HTMLElement[];
      if (k && v) need = Math.max(need, k.offsetWidth + v.scrollWidth + LABEL_GAP);
    }
    const now = performance.now();
    const fresh = restart || w !== width || peakExpired(raisedAt, now);
    const next = nextPeak(peak, need, fresh);
    if (fresh || next > peak) raisedAt = now;
    peak = next;
    width = w;
    restart = false;
    const on = wantsTwo(peak, w, rows.length, two);
    if (on !== two) {
      two = on;
      node.classList.toggle("two", on);
    }
  };
  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(measure);
  };
  // A new width is decided right away (after layout, before paint), so no frame shows cut values and the page
  // measures the tile in its final layout. Height-only changes (our own switch, rows below) are ignored.
  const resize = new ResizeObserver(() => {
    if (node.clientWidth !== width) measure();
  });
  resize.observe(node);
  const change = new MutationObserver((records) => {
    if (records.some((r) => r.type === "childList")) restart = true;
    schedule();
  });
  change.observe(node, { childList: true, subtree: true, characterData: true });
  schedule();
  // A late web font changes widths without changing the block's width or rows.
  document.fonts?.ready.then(() => {
    if (!alive) return;
    restart = true;
    schedule();
  });
  return {
    destroy() {
      alive = false;
      resize.disconnect();
      change.disconnect();
      if (frame) cancelAnimationFrame(frame);
    },
  };
}
