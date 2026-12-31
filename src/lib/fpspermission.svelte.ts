/** Whether Windows lets this account count frames, and the one request for it. Kept here, not in the box that shows it: the
 *  answer to a request must not be lost when the user looks at another page meanwhile. */
import { invoke } from "@tauri-apps/api/core";

/** "has": this sign-in has it, a refusal has another reason. "soon": from the next sign-in on. */
export type Access = "has" | "soon" | "ask";

class FpsAccess {
  access = $state<Access | null>(null);
  busy = $state(false);
  failed = $state<"" | "adminDeclined" | "fpsAllowFailed">("");

  load(): void {
    if (this.busy) return;
    this.failed = "";
    invoke<Access>("fps_access")
      .then((a) => !this.busy && (this.access = a))
      .catch(() => {});
  }

  async allow(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    this.failed = "";
    try {
      this.access = await invoke<Access>("allow_fps");
    } catch (e) {
      this.failed = e === "declined" ? "adminDeclined" : "fpsAllowFailed";
    }
    this.busy = false;
  }
}

export const fpsAccess = new FpsAccess();
