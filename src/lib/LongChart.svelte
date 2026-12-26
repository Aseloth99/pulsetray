<script module lang="ts">
  /** One drawn series of a History chart. `peak`: the highest value of each slot as a thin line behind the average. */
  export interface LongLine {
    avg: (number | null)[];
    peak?: (number | null)[];
    color: string;
    /** Filled down to the base line (one per chart). */
    area?: boolean;
  }
</script>

<script lang="ts">
  import { stretches } from "./longhist";
  import { tip } from "./tipstate.svelte";
  import { watchLeave } from "./leaveguard";

  let {
    lines,
    top,
    blanks,
    blankTip,
    ticks,
    scale,
    hover,
    pin = null,
    height = 64,
    label,
    onhover,
    onpick,
  }: {
    lines: LongLine[];
    /** Value at the top edge. */
    top: number;
    /** Slot ranges with nothing recorded. */
    blanks: [number, number][];
    blankTip: string;
    ticks: { x: number; text: string }[];
    /** The value at the top edge, written out. */
    scale: string;
    /** The slot every chart of the page points at. */
    hover: number | null;
    /** The slot that was clicked: its apps are listed. */
    pin?: number | null;
    height?: number;
    /** What the chart shows, for screen readers. */
    label: string;
    onhover: (x: number | null) => void;
    /** A click at `x` (0..1). */
    onpick?: (x: number) => void;
  } = $props();

  const W = 1000;
  const H = 100;
  const n = $derived(Math.max(1, ...lines.map((l) => l.avg.length)));
  const x = (i: number) => ((i + 0.5) / n) * W;
  const y = (v: number) => H - 1 - (Math.min(Math.max(v, 0), top) / (top || 1)) * (H - 4);
  /** Points of one stretch; a lone slot becomes a short dash (a single point draws nothing). */
  function points(v: (number | null)[], [a, b]: [number, number]): string {
    if (a === b) return `${(x(a) - W / n / 2).toFixed(1)},${y(v[a]!).toFixed(1)} ${(x(a) + W / n / 2).toFixed(1)},${y(v[a]!).toFixed(1)}`;
    const out: string[] = [];
    for (let i = a; i <= b; i++) out.push(`${x(i).toFixed(1)},${y(v[i]!).toFixed(1)}`);
    return out.join(" ");
  }
  const area = (v: (number | null)[], r: [number, number]) => {
    const half = r[0] === r[1] ? W / n / 2 : 0;
    return `${(x(r[0]) - half).toFixed(1)},${H} ${points(v, r)} ${(x(r[1]) + half).toFixed(1)},${H}`;
  };

  let el = $state<HTMLElement>();
  let inside = $state(false);
  function move(e: PointerEvent) {
    const r = el!.getBoundingClientRect();
    inside = true;
    onhover(r.width ? (e.clientX - r.left) / r.width : null);
  }
  function pick(e: MouseEvent) {
    const r = el!.getBoundingClientRect();
    if (r.width) onpick?.((e.clientX - r.left) / r.width);
  }
  function leave() {
    inside = false;
    onhover(null);
  }
  // the pointer can leave the window without a pointerleave (leaveguard.ts)
  $effect(() => {
    if (inside) return watchLeave(leave);
  });
</script>

<div class="long">
  <span class="scale">{scale}</span>
  <!-- with the keyboard: the arrow keys and Enter, handled by the page (HistoryView) -->
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <div class="plot" class:pick={onpick} style="height:{height}px" role="img" aria-label={label} bind:this={el} onpointermove={move} onpointerleave={leave} onclick={pick}>
    {#each blanks as [a, b] (a)}
      <span class="blank" style="left:{(a / n) * 100}%;width:{((b - a + 1) / n) * 100}%" use:tip={blankTip}></span>
    {/each}
    <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" aria-hidden="true">
      <line class="grid" x1="0" x2={W} y1={H / 2} y2={H / 2} />
      {#each lines as l, i (i)}
        {#if l.peak}
          {#each stretches(l.peak) as r (r[0])}
            <polyline class="peak" points={points(l.peak, r)} style="stroke:{l.color}" />
          {/each}
        {/if}
        {#each stretches(l.avg) as r (r[0])}
          {#if l.area}<polygon points={area(l.avg, r)} style="fill:{l.color}" />{/if}
          <polyline points={points(l.avg, r)} style="stroke:{l.color}" />
        {/each}
      {/each}
    </svg>
    {#if pin != null}
      <span class="pin" style="left:{(pin / n) * 100}%;width:{100 / n}%"></span>
    {/if}
    {#if hover != null}
      <span class="cross" style="left:{(x(hover) / W) * 100}%"></span>
      {#each lines as l, i (i)}
        {#if l.avg[hover] != null}
          <span class="dot" style="left:{(x(hover) / W) * 100}%;top:{y(l.avg[hover]!)}%;background:{l.color}"></span>
        {/if}
      {/each}
    {/if}
  </div>
  <div class="axis" aria-hidden="true">
    {#each ticks as t (t.x)}<span style="left:{t.x * 100}%">{t.text}</span>{/each}
  </div>
</div>

<style>
  .long {
    position: relative;
    display: flex;
    flex-direction: column;
  }
  .scale {
    align-self: flex-end;
    font-size: 10px;
    line-height: 13px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .plot {
    position: relative;
    touch-action: none;
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
  }
  .grid {
    stroke: color-mix(in srgb, var(--muted) 22%, transparent);
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }
  polyline {
    fill: none;
    stroke-width: 1.75;
    stroke-linejoin: round;
    stroke-linecap: round;
    vector-effect: non-scaling-stroke;
  }
  polyline.peak {
    stroke-width: 1;
    opacity: 0.5;
  }
  polygon {
    opacity: 0.18;
  }
  /* nothing recorded: quiet diagonal lines, so it never reads as "zero" */
  .blank {
    position: absolute;
    top: 0;
    bottom: 0;
    border-radius: 3px;
    background: repeating-linear-gradient(
      135deg,
      color-mix(in srgb, var(--muted) 15%, transparent) 0 1px,
      transparent 1px 6px
    );
  }
  .plot.pick {
    cursor: pointer;
  }
  /* the picked moment, on every chart: as wide as its slot, but always to be seen */
  .pin {
    position: absolute;
    top: -3px;
    bottom: 0;
    min-width: 2px;
    border-radius: 2px;
    background: var(--cpu);
    opacity: 0.75;
    pointer-events: none;
  }
  .cross {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: color-mix(in srgb, var(--text) 45%, transparent);
    pointer-events: none;
  }
  .dot {
    position: absolute;
    width: 7px;
    height: 7px;
    margin: -3.5px 0 0 -3.5px;
    border-radius: 50%;
    box-shadow: 0 0 0 2px var(--bg);
    pointer-events: none;
  }
  .axis {
    position: relative;
    height: 14px;
    margin-top: 3px;
  }
  .axis span {
    position: absolute;
    transform: translateX(-50%);
    font-size: 10px;
    white-space: nowrap;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
</style>
