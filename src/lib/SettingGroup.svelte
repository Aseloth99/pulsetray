<script lang="ts">
  import type { Snippet } from "svelte";

  /**
   * A group of Settings rows: an optional caption (and one line under it), then one card with the rows, a thin line
   * between neighbouring rows (SettingRow.svelte draws it). `el` is the card, for scrolling to it.
   */
  let {
    caption = "",
    desc = "",
    el = $bindable(),
    children,
  }: { caption?: string; desc?: string; el?: HTMLElement; children: Snippet } = $props();
</script>

<div class="sgroup">
  {#if caption}<h3 class="cap">{caption}</h3>{/if}
  {#if desc}<p class="gdesc">{desc}</p>{/if}
  <!-- "card": the glass style gives it its translucent fill (glass.css), like every card of the popup -->
  <section class="card group" bind:this={el}>
    {@render children()}
  </section>
</div>

<style>
  .sgroup {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .cap {
    padding: 0 4px;
    font-size: 11.5px;
    font-weight: 650;
    color: var(--muted);
  }
  .gdesc {
    margin-top: -3px;
    padding: 0 4px 2px;
    font-size: 11px;
    line-height: 1.4;
    color: var(--muted);
  }
  .group {
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 2px 0;
    border-radius: 18px;
    background: var(--bg);
    box-shadow: var(--raised);
  }
</style>
