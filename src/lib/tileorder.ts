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
