/**
 * Adds the tiles a stored list doesn't have yet (tiles that came with a newer version). Each goes right after the tile
 * it follows in the default order, so a new tile turns up next to its kin (the NPU after the GPU), or at the end when
 * that one isn't in the list. The stored order of the rest is kept.
 */
export function placeMissing<T extends { id: string }>(known: T[], base: readonly T[], order: readonly string[]): T[] {
  const out = [...known];
  for (const t of base) {
    if (out.some((x) => x.id === t.id)) continue;
    const before = order[order.indexOf(t.id) - 1];
    const at = before === undefined ? -1 : out.findIndex((x) => x.id === before);
    if (at >= 0) out.splice(at + 1, 0, { ...t });
    else out.push({ ...t });
  }
  return out;
}

/**
 * A stored tile list as it is used: known ids only, each once (a duplicate would break the keyed lists in Settings),
 * the stored order kept, tiles added in newer versions placed by `placeMissing`. A tile a newer version dropped (the
 * Temperatures tile of 1.0.18: its values are in the CPU, GPU and Disk tiles now) is simply left out, so it leaves no
 * gap. An older default order is replaced (visibility kept).
 */
export function cleanTiles<I extends string>(
  raw: unknown,
  base: readonly { id: I; visible: boolean }[],
  all: readonly I[],
  orderVersion: number | undefined,
  current: number,
): { id: I; visible: boolean }[] {
  const list = Array.isArray(raw) ? (raw as { id: I; visible?: unknown }[]) : [];
  const known = placeMissing(
    list
      .filter((x, i, every) => x && all.includes(x.id) && every.findIndex((y) => y && y.id === x.id) === i)
      .map((x) => ({ id: x.id, visible: x.visible !== false })),
    base,
    all,
  );
  if (orderVersion !== current) {
    known.sort((a, b) => all.indexOf(a.id) - all.indexOf(b.id));
    // v4: the System tile is off by default now.
    if ((orderVersion ?? 0) < 4) {
      const sys = known.find((x) => x.id === "system");
      if (sys) sys.visible = false;
    }
  }
  return known;
}
