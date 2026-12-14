import { shortName } from "./format";

/** What the GPU tabs need of an adapter (the GPU tile, and the app list's GPU tab with several GPUs). */
export interface GpuRef {
  /** The adapter's LUID, as the backend names it (it is new after every restart of Windows). */
  luid: string;
  name: string;
  vramTotal: number;
}

/** What an NPU reports about its memory (see `Npu` in metrics.svelte.ts). */
export interface NpuMemRef {
  dedicatedUsed: number;
  dedicatedTotal: number;
  sharedUsed: number;
  sharedTotal: number;
}

/**
 * The memory an NPU works from: its own when it has a real amount (1 GiB or more, the rule the GPU tile uses), else
 * shared system memory, which is what most NPUs use (like an integrated GPU).
 */
export function npuMem(n: NpuMemRef): { shared: boolean; used: number; total: number } {
  return n.dedicatedTotal >= 1024 ** 3
    ? { shared: false, used: n.dedicatedUsed, total: n.dedicatedTotal }
    : { shared: true, used: n.sharedUsed, total: n.sharedTotal };
}

/** The GPU worth showing as "the" GPU: the one with the most dedicated memory (dGPU over iGPU). */
export function primaryGpu<T extends GpuRef>(gpus: T[]): T | undefined {
  return gpus.reduce<T | undefined>((best, g) => (!best || g.vramTotal > best.vramTotal ? g : best), undefined);
}

/** The card the GPU tile shows: its selected tab (`store.gpuTab`), else the primary one. */
export function shownGpu<T extends GpuRef>(gpus: T[], tab: string | null | undefined): T | undefined {
  return gpus.find((g) => g.luid === tab) ?? primaryGpu(gpus);
}

/**
 * Which reading the GPU tile's header badge shows for a card: the chosen one (`badge`, after the PC-wide fallbacks
 * of `caps.badge`), or the load where this card has no such sensor. The tile and its Customize chips both go by it:
 * the row it names is left out of the card (tiledetail.ts `badgeRows`).
 */
export function gpuBadgeShows(badge: string, s: { powerW: number | null; tempC: number | null }): string {
  if (badge === "none") return "none";
  if (badge === "power" && s.powerW != null) return "power";
  if (badge === "vram") return "vram";
  if (badge === "temp" && s.tempC != null) return "temp";
  return "usage";
}

/** The power row also names the card's limit ("120 / 200 W"): it says more than a power badge and stays. */
export const gpuPowerSaysMore = (s: { powerLimitW: number | null }): boolean => !!s.powerLimitW;

/** Short tab names; identical cards get a number so they can be told apart. */
export function gpuLabels(gpus: { name: string }[]): string[] {
  const names = gpus.map((g) => shortName(g.name));
  return names.map((n, i) => (names.filter((x) => x === n).length > 1 ? `${n} #${names.slice(0, i + 1).filter((x) => x === n).length}` : n));
}

/**
 * How the app list remembers the GPU tab it was left on across restarts. The LUID changes with every restart, so
 * it is the card's name, numbered among the cards of the same name ("…#2" is the second of two identical cards).
 */
export function gpuKey(gpus: { luid: string; name: string }[], luid: string): string | null {
  const i = gpus.findIndex((g) => g.luid === luid);
  if (i < 0) return null;
  return `${gpus[i].name}#${gpus.slice(0, i + 1).filter((g) => g.name === gpus[i].name).length}`;
}

/** The GPU a stored `gpuKey` points at: the same card, else the first one of that name, else none. */
export function findGpu<T extends { luid: string; name: string }>(gpus: T[], key: string | null | undefined): T | undefined {
  if (!key) return undefined;
  const exact = gpus.find((g) => gpuKey(gpus, g.luid) === key);
  if (exact) return exact;
  const name = key.replace(/#\d+$/, "");
  return gpus.find((g) => g.name === name);
}

/** A stored `gpuKey` worth keeping (anything else in the settings file is dropped). */
export const validGpuKey = (v: unknown): v is string => typeof v === "string" && v.length <= 200 && /^.+#\d{1,2}$/.test(v);

/**
 * The app list sorted by one GPU's load: that adapter's own list (see `top_gpu_by_adapter` in metrics.rs), or
 * `undefined` while the backend has none for it yet (a GPU that just came, the first measurement).
 */
export function procsOn<P>(byAdapter: { luid: string; procs: P[] }[] | undefined, luid: string): P[] | undefined {
  return byAdapter?.find((a) => a.luid === luid)?.procs;
}
