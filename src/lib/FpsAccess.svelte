<script lang="ts">
  /** Windows refused to let us count frames: the permission can be given to the account for good (Windows asks once, it counts
   *  from the next sign-in on), or PulseTray runs as administrator for now. */
  import { onMount } from "svelte";
  import AdminRestart from "./AdminRestart.svelte";
  import { fpsAccess } from "./fpspermission.svelte";
  import { tip } from "./tipstate.svelte";
  import { tr } from "./tr";

  const access = $derived(fpsAccess.access);
  // once, not in an $effect: it would ask again the moment a request ends, and wipe its answer away
  onMount(() => fpsAccess.load());
</script>

{#if access === "soon"}
  <p class="sub given" role="status">{tr("fpsSoon")}</p>
{:else}
  <p class="sub warnline">{tr("fpsDenied")}{#if access === "ask"}{" " + tr("fpsAsk")}{/if}</p>
{/if}
<div class="ways">
  {#if access === "ask"}
    <button class="small-btn" disabled={fpsAccess.busy} use:tip={tr("fpsAllowTip")} onclick={() => fpsAccess.allow()}>{tr(fpsAccess.busy ? "adminBusy" : "fpsAllow")}</button>
  {:else if access === "soon"}
    <!-- stays where the pointer is: the next button would slide under it and put its tooltip over the good news -->
    <button class="small-btn" disabled>{tr("fpsAllowed")}</button>
  {/if}
  <AdminRestart />
  {#if fpsAccess.failed}<p class="sub" role="status">{tr(fpsAccess.failed)}</p>{/if}
</div>

<style>
  .ways {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .ways :global(p) {
    flex-basis: 100%;
    margin: 0;
  }
  .warnline {
    color: var(--warn-text);
  }
  .given {
    color: var(--ok-text);
  }
</style>
