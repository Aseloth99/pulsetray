<script lang="ts">
  import { tip } from "./tipstate.svelte";
  /**
   * Two detail rows that belong together on one line (Disk: read and write), each half laid out like a `Kv` row.
   * Always one line, also where the block keeps one column; in two columns it spans both (`.span`), and the halves
   * line up with the columns (same gap as `.kv.two`).
   */
  let { a, b, title }: { a: [string, string]; b: [string, string]; title?: string } = $props();
</script>

<div class="kv-row span pair" use:tip={title ?? ""}>
  {#each [a, b] as [label, value], i (i)}
    <span class="half" title={title ? undefined : value}>
      <span class="k">{label}</span>
      <span class="v">{value}</span>
    </span>
  {/each}
</div>

<style>
  .pair {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    column-gap: 22px; /* app.css `.kv.two` column-gap */
    font-size: 11.5px;
    min-width: 0;
  }
  .half {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    min-width: 0;
  }
  .k {
    color: var(--muted);
    flex: none;
  }
  .v {
    font-weight: 600;
    text-align: right;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
