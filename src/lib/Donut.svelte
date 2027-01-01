<script lang="ts">
  import { smooth } from "./motion.svelte";
  import { settings } from "./settings.svelte";

  let {
    value,
    color,
    size = 84,
    label,
    text,
  }: {
    value: number;
    color: string;
    size?: number;
    label?: string;
    /** A word in place of the number (a card that is asleep has no load to speak of). */
    text?: string;
  } = $props();

  const stroke = 9;
  const r = $derived((size - stroke) / 2 - 6);
  const circ = $derived(2 * Math.PI * r);
  const v = $derived(Math.max(0, Math.min(100, value)));
  /** The arc and the number glide to each new reading (instant with reduced motion). */
  const shown = smooth(() => v);
  const fs = $derived(Math.max(11, Math.round(size * 0.2)));
</script>

<div class="donut" style="width:{size}px;height:{size}px">
  <svg width={size} height={size} viewBox="0 0 {size} {size}">
    <circle class="track" cx={size / 2} cy={size / 2} r={r} stroke-width={stroke} />
    <circle
      class="arc"
      cx={size / 2}
      cy={size / 2}
      r={r}
      stroke-width={stroke}
      stroke={color}
      stroke-dasharray="{(circ * shown.current) / 100} {circ}"
      transform="rotate(-90 {size / 2} {size / 2})"
    />
  </svg>
  <div class="center">
    {#if text}
      <b class="word" style="font-size:{Math.max(10, Math.round(size * 0.135))}px">{text}</b>
    {:else}
      <!-- the percent sign leads in Turkish ("%41"), follows in English ("41%") -->
      <b style="font-size:{fs}px"
        >{#if settings.lang === "tr"}<small class="lead">%</small>{/if}{Math.round(shown.current)}{#if settings.lang !== "tr"}<small>%</small>{/if}</b
      >
    {/if}
    {#if label}<span>{label}</span>{/if}
  </div>
</div>

<style>
  .donut {
    position: relative;
    border-radius: 50%;
    background: var(--bg);
    box-shadow: var(--inset);
    flex: none;
  }
  svg {
    position: absolute;
    inset: 0;
    fill: none;
  }
  .track {
    stroke: transparent;
  }
  .arc {
    stroke-linecap: round;
  }
  .center {
    position: absolute;
    inset: 0;
    display: grid;
    place-content: center;
    text-align: center;
    line-height: 1.1;
  }
  b {
    font-weight: 650;
  }
  .word {
    color: var(--muted);
  }
  small {
    font-size: 10px;
    font-weight: 500;
    color: var(--muted);
    margin-left: 1px;
  }
  small.lead {
    margin-left: 0;
    margin-right: 1px;
  }
  span {
    font-size: 9px;
    color: var(--muted);
  }
</style>
