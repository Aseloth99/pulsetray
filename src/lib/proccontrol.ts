/** The Top Apps right-click menu's process-control logic (priority, CPU cores, result messages) and the sort
 *  tabs, kept here as pure functions so they can be tested. The backend side is control.rs. */
import type { Key } from "./i18n";

/** The priority ids the menu offers, low to high. REALTIME is deliberately NOT here: it can starve the kernel
 *  and lock up the whole machine, so PulseTray never offers it. */
export type PriorityId = "idle" | "below" | "normal" | "above" | "high";
export const PRIORITIES: [PriorityId, Key][] = [
  ["idle", "prioIdle"],
  ["below", "prioBelow"],
  ["normal", "prioNormal"],
  ["above", "prioAbove"],
  ["high", "prioHigh"],
];

/** One logical processor in the core picker. */
export interface CoreState {
  index: number;
  on: boolean;
}

/** What the backend reports about the selected app before we act (control.rs ControlInfo). */
export interface ControlInfo {
  /** The current priority id, or "realtime", or null when it couldn't be read. */
  priority: string | null;
  cores: CoreState[];
  coreCount: number;
  multiGroup: boolean;
  readable: boolean;
  /** Why nothing could be read: the app has closed, Windows refused, PulseTray itself, or a part of Windows. */
  why: "gone" | "denied" | "own" | "system" | null;
}

/** The outcome of a priority / affinity action (control.rs ControlResult). */
export interface ControlResult {
  done: number;
  denied: number;
  failed: number;
  own: number;
  /** Windows' own System process: nothing can change it. */
  system: number;
}

/** The i18n key for a priority id's label: "prioRealtime" for a process already in real-time (shown, never
 *  offered as a choice), the matching offered label otherwise, or null when unknown. */
export function priorityKey(id: string | null): Key | null {
  if (id === "realtime") return "prioRealtime";
  return PRIORITIES.find(([p]) => p === id)?.[1] ?? null;
}

/** Why the app can't be changed at all (shown in place of the choices); null when it can, or nothing is known yet. */
export function blockedKey(info: ControlInfo | null): Key | null {
  if (!info || info.readable) return null;
  switch (info.why) {
    case "gone":
      return "ctrlGone";
    case "denied":
      return "ctrlDenied";
    case "own":
      return "ctrlOwn";
    case "system":
      return "ctrlSystem";
    default:
      return "ctrlUnavailable";
  }
}

/** The same for the core picker, which also needs the list of cores. */
export function coresBlockedKey(info: ControlInfo | null): Key | null {
  return blockedKey(info) ?? (info && !info.cores.length ? "ctrlUnavailable" : null);
}

/** Which message to show after acting, as an i18n key plus whether it is an error. Access-denied (admin needed)
 *  wins over a plain failure; "own" means only PulseTray's own processes were in the selection; nothing counted at
 *  all means the app has closed meanwhile. */
export function resultKey(r: ControlResult): { key: Key; bad: boolean } {
  if (r.done > 0 && r.denied === 0 && r.failed === 0) return { key: "ctrlDone", bad: false };
  if (r.denied > 0) return { key: "ctrlDenied", bad: true };
  if (r.own > 0 && r.done === 0 && r.failed === 0) return { key: "ctrlOwn", bad: true };
  if (r.system > 0) return { key: "ctrlSystem", bad: true };
  if (r.failed === 0) return { key: "ctrlGone", bad: true };
  return { key: "ctrlFailed", bad: true };
}

/** Flip a core index in the chosen set (what a toggle in the core picker does before "Apply"). */
export function toggleCoreIndex(sel: number[], index: number): number[] {
  return sel.includes(index) ? sel.filter((i) => i !== index) : [...sel, index];
}

/** The cores to send on "Apply": the chosen set, or an empty list when every core is chosen — an empty list
 *  tells the backend "all cores", which is also how "All Cores" is sent, so a process is never pinned to none. */
export function coresForApply(sel: number[], total: number): number[] {
  return total > 0 && sel.length === total ? [] : [...sel].sort((a, b) => a - b);
}

/** The Top Apps sort tabs, CPU / RAM / Disk / GPU. */
export type Sort = "cpu" | "mem" | "disk" | "gpu";
export const SORTS: Sort[] = ["cpu", "mem", "disk", "gpu"];

/** The sort tabs the list shows: all of them, minus "disk" when disk monitoring is switched off. */
export function visibleSorts(diskOn: boolean): Sort[] {
  return SORTS.filter((s) => s !== "disk" || diskOn);
}

/** The sort to fall back to when the current one is no longer available (disk monitoring turned off). */
export function fallbackSort(sort: Sort, diskOn: boolean): Sort {
  return sort === "disk" && !diskOn ? "cpu" : sort;
}
