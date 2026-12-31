/** PulseTray's own rights: "can" = a "Yes" to Windows is enough to run it as administrator. */
import { invoke } from "@tauri-apps/api/core";

export type Rights = "admin" | "can" | "cannot";

class Admin {
  rights = $state<Rights>("cannot");
  #asked = false;

  /** They do not change while we run: asked once. */
  load(): void {
    if (this.#asked) return;
    this.#asked = true;
    invoke<Rights>("admin_rights")
      .then((r) => (this.rights = r))
      .catch(() => (this.#asked = false));
  }
}

export const admin = new Admin();
