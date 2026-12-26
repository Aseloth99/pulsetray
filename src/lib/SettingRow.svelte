<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import { tip } from "./tipstate.svelte";

  /**
   * One Settings row: [icon] title + one line of description [control]. The control (`children`) sits on the right and
   * drops under the title when the row is too narrow for both (then it starts where the title starts). `body` is more
   * content under the title, in the same column (a threshold, a question, a status line). `tip` explains more on hover
   * of the title (use:tip: the web view shows no native title= tooltips). `keys` are drawn as key caps after the title.
   */
  let {
    icon = "",
    title,
    desc = "",
    tip: tipText = "",
    keys = [],
    dim = false,
    el = $bindable(),
    children,
    body,
  }: {
    icon?: string;
    title: string;
    desc?: string;
    tip?: string;
    keys?: string[];
    dim?: boolean;
    el?: HTMLElement;
    children?: Snippet;
    body?: Snippet;
  } = $props();
</script>

<!-- "flat": a title alone (no description, nothing under it) is centred with its icon and control -->
<div class="srow" class:flat={!desc && !body} bind:this={el}>
  {#if icon}<span class="sicon"><Icon name={icon} size={16} hued /></span>{/if}
  <div class="smain">
    <div class="shead">
      <div class="stext" class:dim>
        <span class="stitle" use:tip={tipText}
          >{title}{#each keys as k, i (i)}<kbd>{k}</kbd>{/each}</span
        >
        {#if desc}<span class="sdesc">{desc}</span>{/if}
      </div>
      {#if children}<div class="sctl">{@render children()}</div>{/if}
    </div>
    {#if body}{@render body()}{/if}
  </div>
</div>

<style>
  .srow {
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: 11px;
    padding: 11px 14px;
    min-width: 0;
  }
  .srow.flat {
    align-items: center;
  }
  /* the line above every row of a group but its first one (inset like the rows' content) */
  .srow:not(:first-child)::before {
    content: "";
    position: absolute;
    top: 0;
    left: 14px;
    right: 14px;
    height: 1px;
    background: color-mix(in srgb, var(--lo) 60%, transparent);
  }
  .sicon {
    flex: none;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    color: var(--muted);
  }
  .smain {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  /* text left, control right; a control that doesn't fit wraps under the text and, alone on its line, starts left */
  .shead {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 14px;
    min-width: 0;
  }
  .stext {
    flex: 1 1 150px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .stext.dim {
    opacity: 0.5;
  }
  .stitle {
    font-size: 12.5px;
    font-weight: 600;
    line-height: 18px;
    overflow-wrap: anywhere;
  }
  .sdesc {
    font-size: 11px;
    line-height: 1.4;
    color: var(--muted);
  }
  .sctl {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 100%;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }
  kbd {
    display: inline-block;
    margin-left: 5px;
    padding: 0 6px;
    border-radius: 6px;
    box-shadow: var(--raised-sm);
    font: inherit;
    font-size: 10.5px;
    font-weight: 500;
    line-height: 17px;
    color: var(--muted);
  }
  kbd:first-of-type {
    margin-left: 8px;
  }
</style>
