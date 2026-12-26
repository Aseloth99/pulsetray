/** The Apps page's "Files" tab: who has a file open (fileusers.rs). */
import type { Key } from "./i18n";

export interface FileUser {
  name: string;
  /** Only the processes that hold something of what was asked about. */
  pids: number[];
  files: string[];
  /** Files beyond those named. */
  more: number;
  /** The title of its window, when it has one to go to. */
  window: string | null;
}

export interface FileUsers {
  paths: string[];
  folder: boolean;
  apps: FileUser[];
  /** Files and folders looked at; `unread`: no answer for those; `more`: there are even more below the folder. */
  items: number;
  unread: number;
  /** Files that are only in the cloud: left alone. */
  away: number;
  more: boolean;
  /** The time ran out before every program was looked at. */
  hurried: boolean;
}

/** Not everything was looked at: finding nobody then does not mean that nobody uses it. */
export const partial = (u: FileUsers): boolean => u.unread > 0 || u.more || u.hurried;

let newest = 0;
/** Numbers for the questions, each higher than all before it, also after the page was loaded anew. */
export const nextNumber = (): number => (newest = Math.max(newest + 1, Date.now()));

/** A path as people have it (with quotation marks, with slashes): worth asking about at once when it is pasted. */
export const looksLikePath = (text: string): boolean => /^\s*["']?(?:[a-z]:[\\/]|\\\\[^\\?.]|file:\/\/\/[a-z]:)/i.test(text);

/** On a drive of this PC. Windows signs in on another computer as soon as a path there is touched, so whatever else is
 *  pasted waits for "Look". */
export const onDrive = (path: string): boolean => /^["']?(?:[a-z]:[\\/]|file:\/\/\/[a-z]:)/i.test(path);

const FAILS: Record<string, Key> = {
  path: "fuNotPath",
  missing: "fuMissing",
  denied: "fuDenied",
  unsupported: "fuUnsupported",
};
/** What to say about a search that failed; null = nothing (a newer one took over). */
export const failKey = (code: string): Key | null => (code === "stopped" ? null : (FAILS[code] ?? "fuFailed"));

/** What to do with pasted text: `ask` at once, only `fill` the field, or null: ordinary text. */
export function pasted(text: string): { ask: string[] } | { fill: string } | null {
  const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  if (!lines.length || !looksLikePath(lines[0])) return null;
  return lines.every(onDrive) ? { ask: lines } : { fill: lines[0] };
}

/** Asked again by itself every few seconds only while that costs next to nothing: a file or two, not a folder. */
export const cheap = (u: FileUsers): boolean => u.items <= 2 && !u.more;

/** "System" is Windows itself: a file shared on the network, a mounted disk image, the page file. */
export const isWindows = (u: FileUser): boolean => u.pids.length === 1 && u.pids[0] === 4;

/** The files of a row, a few until it is opened. */
export const firstFiles = (u: FileUser, all: boolean, most = 3): string[] => (all ? u.files : u.files.slice(0, u.files.length === most + 1 ? most + 1 : most));
export const restOf = (u: FileUser, all: boolean): number => u.files.length + u.more - firstFiles(u, all).length;
