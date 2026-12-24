/** The right-click menu of the "Top apps" list (tiles/ProcessesTile.svelte): which app it is about, what the backend
 *  answered and what is chosen in it. The tile only draws it; it lives here so a test can run it with real runes. */
import { toggleCoreIndex, type ControlInfo } from "./proccontrol";

export type ProcSub = "priority" | "cores";

export interface ProcMenuState {
  /** Which opening of the menu this is: an answer is shown only in the menu it was asked for. */
  id: number;
  name: string;
  pids: number[];
  count: number;
  x: number;
  y: number;
  confirm: boolean;
  msg: string;
  bad: boolean;
  /** Which submenu is open (priority or the core picker), or none. */
  sub: ProcSub | null;
  /** The backend's reading; null until it arrives. */
  info: ControlInfo | null;
  /** The cores chosen in the picker (by index); edited locally, applied on "Apply". */
  sel: number[];
}

const chosen = (info: ControlInfo | null) => (info ? info.cores.filter((c) => c.on).map((c) => c.index) : []);

export class ProcMenu {
  /** Always replaced as a whole. Answers are matched by `id`, never by comparing objects: a deep `$state` hands out
   *  proxies, so an object kept from before never equals the one read back (1.0.18-1.1.0 dropped every reading that
   *  way, and the core picker said "Not available" for every app). */
  cur = $state.raw<ProcMenuState | null>(null);
  #last = 0;

  open(p: { name: string; pids: number[]; count: number }, x: number, y: number): ProcMenuState {
    this.cur = {
      id: ++this.#last,
      name: p.name,
      pids: [...p.pids],
      count: p.count,
      x,
      y,
      confirm: false,
      msg: "",
      bad: false,
      sub: null,
      info: null,
      sel: [],
    };
    return this.cur;
  }

  close(): void {
    this.cur = null;
  }

  /** Change the menu `id`; false when it has been closed or another one was opened meanwhile. */
  update(id: number, patch: Partial<ProcMenuState>): boolean {
    if (this.cur?.id !== id) return false;
    this.cur = { ...this.cur, ...patch };
    return true;
  }

  /** The backend's reading for the menu `id`. */
  answer(id: number, info: ControlInfo): void {
    this.update(id, { info, sel: chosen(info) });
  }

  /** The outcome of an action: the message takes the menu's place. */
  say(id: number, msg: string, bad: boolean): boolean {
    return this.update(id, { sub: null, confirm: false, msg, bad });
  }

  openSub(sub: ProcSub): void {
    if (this.cur) this.cur = { ...this.cur, sub, sel: chosen(this.cur.info) };
  }

  back(): void {
    if (this.cur) this.cur = { ...this.cur, sub: null, confirm: false };
  }

  toggleCore(index: number): void {
    if (this.cur) this.cur = { ...this.cur, sel: toggleCoreIndex(this.cur.sel, index) };
  }

  allCores(): void {
    if (this.cur?.info) this.cur = { ...this.cur, sel: this.cur.info.cores.map((c) => c.index) };
  }
}
