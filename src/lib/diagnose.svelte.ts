import { invoke } from "@tauri-apps/api/core";
import type { Report } from "./diagnose";

/** Seconds of the usual measurement, and of the longer one for slowness that comes and goes. */
export const SHORT = 5;
export const LONG = 20;

/**
 * The "Why Is It Slow?" measurement. It lives here and not in its page because it goes on while the popup is closed: the
 * user starts it, returns to the program that is slow, and the next opening of the popup shows what was found.
 */
class Diagnose {
  phase = $state<"idle" | "running" | "done" | "failed">("idle");
  report = $state.raw<Report | null>(null);
  seconds = $state(SHORT);
  /** It ended while nobody was looking. */
  private unseen = false;
  private run = 0;
  /** Called when a measurement ends with the popup closed (a notification tells the user). */
  onUnseen: ((r: Report) => void) | null = null;

  async start(seconds = SHORT) {
    const run = ++this.run;
    this.seconds = seconds;
    this.phase = "running";
    this.unseen = false;
    try {
      const r = await invoke<Report>("diagnose", { seconds });
      if (run !== this.run) return;
      this.report = r;
      this.phase = "done";
      this.unseen = document.hidden;
      if (this.unseen) this.onUnseen?.(r);
    } catch {
      if (run === this.run) this.phase = "failed";
    }
  }

  /** The popup opens: is there something to go back to? */
  resume(): boolean {
    const wanted = this.phase === "running" || this.unseen;
    this.unseen = false;
    return wanted;
  }

  /** The page was left. */
  leave() {
    this.run++;
    if (this.phase === "running") invoke("diagnose_stop").catch(() => {});
    this.phase = "idle";
    this.unseen = false;
    this.report = null;
  }
}

export const diag = new Diagnose();
