/** The Apps page's list: sorting that holds still under the pointer, search, and the short memory behind its charts. */
export interface AppRow {
  name: string;
  cpu: number;
  mem: number;
  disk: number;
  diskRead: number;
  diskWrite: number;
  gpu: number;
  count: number;
  pids: number[];
}

export type AppSort = "name" | "cpu" | "mem" | "disk" | "gpu";
export const APP_SORTS: AppSort[] = ["name", "cpu", "mem", "disk", "gpu"];

export const appLabel = (name: string): string => name.replace(/\.exe$/i, "");

/** Names go A to Z, numbers from the highest; equal ones by memory, then name (so idle apps do not swap places). */
export function sortApps(list: AppRow[], by: AppSort, reverse = false): AppRow[] {
  const byName = (a: AppRow, b: AppRow) => appLabel(a.name).localeCompare(appLabel(b.name), undefined, { sensitivity: "base" });
  const out = [...list].sort((a, b) => (by === "name" ? byName(a, b) : b[by] - a[by] || b.mem - a.mem || byName(a, b)));
  return reverse ? out.reverse() : out;
}

/** The order on screen stays (the pointer is over the list), new apps join at the end, ended ones leave. */
export function holdOrder(sorted: AppRow[], order: string[]): AppRow[] {
  const at = new Map(order.map((n, i) => [n, i]));
  const kept = sorted.filter((a) => at.has(a.name)).sort((a, b) => at.get(a.name)! - at.get(b.name)!);
  return [...kept, ...sorted.filter((a) => !at.has(a.name))];
}

/** Every word in the name, in what the program calls itself, or one of its process ids. */
export function findApps(list: AppRow[], query: string, about: (name: string) => string = () => ""): AppRow[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return list;
  return list.filter((a) => {
    const hay = `${a.name} ${about(a.name)}`.toLowerCase();
    return words.every((w) => hay.includes(w) || (/^\d+$/.test(w) && a.pids.includes(Number(w))));
  });
}

/** A command line without the folder of its program: that is what sets the processes of one app apart. */
export const shortCommand = (cmd: string): string => cmd.replace(/^\s*(?:"(?:[^"]*\\)?([^"\\]+)"|(?:[^"]*?\\)?([^"\\\s]+\.exe)(?=\s|$))\s*/i, (_, a, b) => `${a ?? b} `).trim();

/** How strongly a cell is tinted (0..1), like Task Manager's heat: small loads stay calm, the scale is not linear. */
export function heat(by: Exclude<AppSort, "name">, v: number, memTotal: number): number {
  const part = by === "mem" ? (memTotal > 0 ? v / memTotal : 0) : by === "disk" ? v / (100 * 1024 * 1024) : v / 100;
  return part <= 0 ? 0 : Math.min(1, Math.sqrt(part));
}

/** The last minutes of every app's load, kept only while the page is open (the charts in an opened row). */
export class Trail {
  times: number[] = [];
  #data = new Map<string, { cpu: number[]; mem: number[] }>();
  readonly cap: number;
  constructor(cap = 180) {
    this.cap = cap;
  }

  push(t: number, list: AppRow[]): void {
    this.times = [...this.times, t].slice(-this.cap);
    const seen = new Set<string>();
    for (const a of list) {
      seen.add(a.name);
      let d = this.#data.get(a.name);
      if (!d) this.#data.set(a.name, (d = { cpu: [], mem: [] }));
      d.cpu = [...d.cpu, a.cpu].slice(-this.cap);
      d.mem = [...d.mem, a.mem].slice(-this.cap);
    }
    // an app that is gone starts afresh when it comes back: its line must not bridge the time in between
    for (const n of this.#data.keys()) if (!seen.has(n)) this.#data.delete(n);
  }

  /** Aligned to the end of `times`, as the charts want it. */
  of(name: string): { cpu: number[]; mem: number[] } {
    return this.#data.get(name) ?? { cpu: [], mem: [] };
  }
}
