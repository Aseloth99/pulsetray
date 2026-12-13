/** The desktop mini gauge's items and their order (pure: Settings and the tests use it). */

/**
 * What the desktop mini gauge can show (the order Settings lists them in). The gauge shows the chosen ones in the
 * user's order (`HudSettings.items`); FPS is always on top, large (in a game it is the number one looks for first).
 */
export const HUD_ITEMS = ["fps", "cpu", "ram", "gpu", "vram", "net", "disk", "ping", "battery", "clock"] as const;
export type HudItem = (typeof HUD_ITEMS)[number];

export const isHudItem = (k: unknown): k is HudItem => (HUD_ITEMS as readonly unknown[]).includes(k);

/** Turns one item on (added at the end) or off (at least one stays). Pure, tested. */
export function toggleHudItem(items: readonly HudItem[], id: HudItem): HudItem[] {
  if (!items.includes(id)) return [...items, id];
  return items.length > 1 ? items.filter((k) => k !== id) : [...items];
}

/** Moves a shown item one place earlier (-1) or later (+1) among the rows (FPS has its own place on top). Pure, tested. */
export function moveHudItem(items: readonly HudItem[], id: HudItem, dir: -1 | 1): HudItem[] {
  const rows: HudItem[] = items.filter((k) => k !== "fps");
  const i = rows.indexOf(id);
  const j = i + dir;
  if (i < 0 || j < 0 || j >= rows.length) return [...items];
  [rows[i], rows[j]] = [rows[j], rows[i]];
  return items.includes("fps") ? ["fps", ...rows] : rows;
}

/** A stored list: the user's order kept; unknown names (a newer version's) and repeats dropped; none left = `fallback`. Pure, tested. */
export function cleanHudItems(raw: unknown, fallback: HudItem[]): HudItem[] {
  const kept = Array.isArray(raw) ? raw.filter((k, i, a): k is HudItem => isHudItem(k) && a.indexOf(k) === i) : [];
  return kept.length ? kept : fallback;
}
