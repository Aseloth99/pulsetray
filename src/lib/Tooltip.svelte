<script lang="ts">
  import { fade } from "svelte/transition";
  import { tooltip } from "./tipstate.svelte";
  import { tipText, tipTop } from "./tiptext";
  import { ms } from "./motion.svelte";

  let vw = $state(0);
  let vh = $state(0);
  let w = $state(0);
  let h = $state(0);

  /** The panel itself: the window around it is wider (its shadow is drawn there). */
  function panel() {
    const r = document.querySelector(".shell")?.getBoundingClientRect();
    const gap = 8;
    return r ? { left: r.left + gap, top: r.top + gap, right: r.right - gap, bottom: r.bottom - gap } : { left: 12, top: 12, right: vw - 12, bottom: vh - 12 };
  }

  /** Below the element by default, flipped above when it would fall off the bottom; kept inside the panel. */
  const pos = $derived.by(() => {
    const r = tooltip.rect;
    void vw, vh; // the panel moves with the window's size
    const f = panel();
    const bw = w || 220;
    const bh = h || 40;
    const left = Math.max(f.left, Math.min(r.left + r.width / 2 - bw / 2, f.right - bw));
    return { left, top: tipTop({ top: r.top, bottom: r.top + r.height }, bh, f, 8, tooltip.above) };
  });
</script>

<!-- A popup that is hidden (blur / tray click) must not come back with a stale tooltip on it. -->
<svelte:window
  bind:innerWidth={vw}
  bind:innerHeight={vh}
  onblur={() => tooltip.hide()}
/>
<svelte:document onvisibilitychange={() => tooltip.hide()} />

{#if tooltip.open}
  <div
    class="tip"
    role="tooltip"
    transition:fade={{ duration: ms(120) }}
    bind:clientWidth={w}
    bind:clientHeight={h}
    style="left:{pos.left}px;top:{pos.top}px;visibility:{w ? 'visible' : 'hidden'}"
  >
    {tipText(tooltip.text)}
  </div>
{/if}

<style>
  .tip {
    position: fixed;
    z-index: 100;
    width: max-content;
    max-width: min(290px, calc(100vw - 44px));
    max-height: calc(100vh - 44px);
    overflow: hidden;
    box-sizing: border-box;
    padding: 8px 11px;
    border-radius: 12px;
    background: var(--bg);
    color: var(--text);
    font-size: 11.5px;
    line-height: 1.4;
    white-space: pre-line;
    overflow-wrap: anywhere;
    box-shadow:
      var(--raised),
      0 0 0 1px color-mix(in srgb, var(--lo) 55%, transparent);
    pointer-events: none;
  }
</style>
