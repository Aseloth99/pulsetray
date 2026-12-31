<script lang="ts">
  /** Under a line that says "needs administrator": starts PulseTray again with these rights. Windows asks; a "No" changes
   *  nothing. Not there when PulseTray has the rights already, or when Windows would ask for another account's password. */
  import { invoke } from "@tauri-apps/api/core";
  import { admin } from "./admin.svelte";
  import { tip } from "./tipstate.svelte";
  import { tr } from "./tr";

  let busy = $state(false);
  let failed = $state("");
  $effect(() => admin.load());

  async function restart() {
    if (busy) return;
    busy = true;
    failed = "";
    try {
      await invoke("restart_as_admin");
      // it ends now; the new one shows itself
    } catch (e) {
      failed = tr(e === "declined" ? "adminDeclined" : "adminFailed");
      busy = false;
    }
  }
</script>

{#if admin.rights === "can"}
  <button class="small-btn admin" disabled={busy} use:tip={tr("adminTip")} onclick={restart}>{tr(busy ? "adminBusy" : "adminRestart")}</button>
  {#if failed}<p class="sub" role="status">{failed}</p>{/if}
{/if}

<style>
  .admin {
    align-self: flex-start;
  }
</style>
