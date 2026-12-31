<script lang="ts">
  import { onMount, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import "../../app.css";
  import "../../glass.css";
  import { tr, pc, rateParts, size, num } from "#lib/tr.ts";
  import {
    settings,
    GATEWAY,
    HUD_ITEMS,
    HUD_MIN_OPACITY,
    STYLE_MODES,
    applyStyle,
    type HudSettings,
    type HudItem,
    type StyleMode,
    type ThemeMode,
  } from "#lib/settings.svelte.ts";
  import type { Lang } from "#lib/i18n.ts";
  import { primaryGpu, gpuMemShare, type Metrics, type PingSample } from "#lib/metrics.svelte.ts";
  import { celsius, spaceLow } from "#lib/format.ts";
  import { CPU_HOT_C, ringOrder, tooHot } from "#lib/hudorder.ts";

  /**
   * Desktop mini gauge: a few live numbers in a small always-on-top window (see hud.rs). Its settings come from
   * Rust (`get_hud` / "hud-config"); it never writes the settings itself (only the main window does).
   * Small, it is a strip of rings with nothing but percentages; a click switches between the two.
   */
  let cfg = $state<HudSettings>({ ...settings.hud });
  let m = $state<Metrics | null>(null);
  let card = $state<HTMLElement>();
  /** The corner that holds still when the size changes: the card is drawn there while the window follows. */
  let right = $state(false);
  let bottom = $state(false);

  let systemDark = $state(false);
  const theme = $derived(settings.theme === "system" ? (systemDark ? "dark" : "light") : settings.theme);
  $effect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.lang = settings.lang;
  });
  $effect(() => {
    applyStyle(settings.style);
  });

  /**
   * The card is at least 50 % solid (see hud.rs MIN_OPACITY). At the low end moving content behind it shows through,
   * and a light card over a dark game turns mid grey; the light theme's labels use deeper shades for that.
   */
  const alpha = $derived(Math.min(1, Math.max(HUD_MIN_OPACITY, cfg.opacity)));

  /** `pair`: arrow, number, unit, each in a place of its own; `aside`: text at the left, away from the changing value. */
  type Row = {
    id: HudItem;
    label: string;
    value: string;
    pair?: [string, string, string][];
    aside?: { text: string; low: boolean };
    pct?: number;
    color: string;
    warn?: boolean;
  };
  const pct = (used: number, total: number) => (total > 0 ? (used / total) * 100 : 0);

  /**
   * The latest round trip while pings are measured: a test from the Ping tile, or its continuous mode (that one
   * measures only while the popup is open). The first target that isn't the gateway (the router answers in about
   * 1 ms, which says little about the connection), then keeps to it. null: no row. The row goes when no sample has come
   * for PING_STALE_MS (a stopped test, a paused continuous mode, a hidden Ping tile), so it never shows an old number.
   */
  let ping = $state<{ target: string; rtt: number | null; at: number } | null>(null);
  const PING_STALE_MS = 4000;
  function onPing(running: boolean, samples: PingSample[]) {
    const s = samples.find((x) => x.target === ping?.target) ?? samples.find((x) => x.target !== GATEWAY) ?? samples[0];
    if (s) ping = { target: s.target, rtt: s.rtt, at: Date.now() };
    else if (!running) ping = null;
  }
  function dropStalePing() {
    if (ping && Date.now() - ping.at > PING_STALE_MS) ping = null;
  }

  /** What is too hot, full or nearly empty right now (see `tooHot` for why it has a memory). A busy processor or graphics card is
   *  no warning: that is what they are for. */
  let warn = $state<Partial<Record<HudItem, boolean>>>({});
  /** When a frame rate was last measured: between two games the row steps aside, over a loading screen it stays. */
  let fpsAt = $state(0);
  const FPS_STALE_MS = 10_000;
  function onMetrics(v: Metrics) {
    m = v;
    const g = primaryGpu(v.gpus);
    const share = g ? gpuMemShare(g) : null;
    warn = {
      cpu: tooHot(!!warn.cpu, v.cpuTempC, CPU_HOT_C),
      gpu: tooHot(!!warn.gpu, g?.sensors?.tempC, settings.alerts.gpuTemp),
      ram: tooHot(!!warn.ram, pct(v.memUsed, v.memTotal), 90),
      vram: tooHot(!!warn.vram, share, 95),
      battery: v.battery.present && !v.battery.charging && v.battery.percent <= 15,
    };
    if (v.fps?.fps != null) fpsAt = Date.now();
  }
  const clock = (lang: string) => new Date().toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit" });
  const rows = $derived.by((): Row[] => {
    if (!m) return [];
    const out: Row[] = [];
    // in the order the user chose (Settings > Mini Gauge > Order); FPS has its own place on top
    for (const id of cfg.items.filter((k) => k !== "fps" && HUD_ITEMS.includes(k))) {
      if (id === "cpu") {
        // like the GPU row: the temperature next to the load when there is a sensor
        const temp = m.cpuTempC != null ? ` · ${celsius(m.cpuTempC)}` : "";
        out.push({ id, label: "CPU", value: `${pc(m.cpuUsage)}${temp}`, pct: m.cpuUsage, color: "var(--cpu)", warn: warn.cpu });
      } else if (id === "gpu") {
        const g = primaryGpu(m.gpus);
        if (!g) continue;
        const temp = g.sensors?.tempC != null ? ` · ${celsius(g.sensors.tempC)}` : "";
        out.push({ id, label: "GPU", value: `${pc(g.usage)}${temp}`, pct: g.usage, color: "var(--gpu)", warn: warn.gpu });
      } else if (id === "ram") {
        const p = pct(m.memUsed, m.memTotal);
        out.push({ id, label: "RAM", value: pc(p), pct: p, color: "var(--mem)", warn: warn.ram });
      } else if (id === "net") {
        // side by side, and nothing moves when a number gets longer: arrows and units keep their places
        out.push({
          id,
          label: tr("hudNet"),
          value: "",
          pair: [
            ["↓", ...rateParts(m.netDown)],
            ["↑", ...rateParts(m.netUp)],
          ],
          color: "var(--net)",
        });
      } else if (id === "disk") {
        const d = m.sysDrive;
        const aside = d && { text: `${d.name} ${size(d.free)} ${tr("free")}`, low: spaceLow(d.free, d.total) };
        out.push({ id, label: tr("disk"), value: pc(m.diskActive), aside, pct: m.diskActive, color: "var(--disk)" });
      } else if (id === "vram") {
        const g = primaryGpu(m.gpus);
        const share = g ? gpuMemShare(g) : null;
        if (share == null) continue;
        out.push({ id, label: "VRAM", value: pc(share), pct: share, color: "var(--gpu)", warn: warn.vram });
      } else if (id === "ping") {
        if (!ping) continue; // only while a ping test runs
        out.push({
          id,
          label: tr("ping"),
          value: ping.rtt == null ? "—" : `${Math.round(ping.rtt)} ms`,
          aside: { text: ping.target, low: false },
          color: "var(--net)",
        });
      } else if (id === "battery") {
        if (!m.battery.present) continue;
        out.push({
          id,
          label: tr("battery"),
          value: `${pc(m.battery.percent)}${m.battery.charging ? " ⚡" : ""}`,
          pct: m.battery.percent,
          color: "var(--bat)",
          warn: warn.battery,
        });
      } else if (id === "clock") {
        out.push({ id, label: tr("hudClock"), value: clock(settings.lang), color: "var(--muted)" });
      }
    }
    return out;
  });

  /**
   * FPS on top, large, coloured by how smooth it is (60 and up green, 30–59 orange, below 30 red): in a game it is
   * the number one looks for first. No bar: frame rates have no top (the refresh rate doesn't cap every game).
   * Without a game it steps aside, unless it is all there is or the measurement was refused (then it says so).
   */
  const fpsShown = (alone: boolean) => alone || !!m?.fps?.error || Date.now() - fpsAt < FPS_STALE_MS;
  const fpsTone = (v: number | null) => (v == null ? "none" : v >= 60 ? "good" : v >= 30 ? "mid" : "low");
  const fpsView = $derived.by(() => {
    if (!m || !cfg.items.includes("fps") || !fpsShown(!rows.length)) return null;
    const f = m.fps;
    const v = f?.fps ?? null;
    const side =
      v != null && f?.frameMs != null ? `${num(f.frameMs, 1)} ms` : f?.error === "denied" ? tr("fpsNoAccess") : "";
    // the 1 % low, coloured like the frame rate by the same steps (it is the number that shows a stutter)
    const l = v != null ? (f?.low1 ?? null) : null;
    const low = l == null ? null : { num: String(Math.round(l)), tone: fpsTone(l) };
    return { num: v != null ? String(Math.round(v)) : "—", tone: fpsTone(v), side, low };
  });

  /** The small gauge. What runs too hot shows its temperature in place of the percentage: that is the number to look at then. */
  type Ring = { id: HudItem; label: string; text: string; pct: number; color: string; warn?: boolean };
  const rings = $derived.by((): Ring[] => {
    if (!m) return [];
    const out: Ring[] = [];
    const add = (id: HudItem, label: string, value: number, color: string, tempC?: number | null) => {
      const text = warn[id] && tempC != null ? `${Math.round(tempC)}°` : String(Math.round(value));
      out.push({ id, label, text, pct: Math.min(100, Math.max(0, value)), color: warn[id] ? "var(--k-fps-low)" : color, warn: warn[id] });
    };
    const g = primaryGpu(m.gpus);
    const order = ringOrder(cfg.rings, cfg.items);
    for (const id of order) {
      if (id === "cpu") add(id, "CPU", m.cpuUsage, "var(--cpu)", m.cpuTempC);
      else if (id === "ram") add(id, "RAM", pct(m.memUsed, m.memTotal), "var(--mem)");
      else if (id === "gpu" && g) add(id, "GPU", g.usage, "var(--gpu)", g.sensors?.tempC);
      else if (id === "vram") {
        const share = g ? gpuMemShare(g) : null;
        if (share != null) add(id, "VRAM", share, "var(--gpu)");
      } else if (id === "disk") add(id, tr("disk"), m.diskActive, "var(--disk)");
      else if (id === "battery" && m.battery.present) add(id, tr("battery"), m.battery.percent, "var(--bat)");
    }
    if (order.includes("fps") && fpsShown(!out.length)) {
      const v = m.fps?.fps ?? null;
      const color = { none: "var(--muted)", good: "var(--k-fps)", mid: "var(--k-fps-mid)", low: "var(--k-fps-low)" }[fpsTone(v)];
      out.unshift({ id: "fps", label: "FPS", text: v == null ? "—" : String(Math.round(v)), pct: v == null ? 0 : 100, color });
    }
    return out;
  });

  /** Tells Rust how big the window must be (the card, nothing around it) — only when it really changed: resizing
   *  the window every second (the card followed the text width) made the gauge cost several times more CPU. */
  let reported = "";
  async function reportSize() {
    await tick();
    if (!card) return;
    // (not offsetWidth: it rounds, and at 150 % a card of 203.6 px was cut by half a pixel)
    const box = card.getBoundingClientRect();
    const [width, height] = [Math.ceil(box.width - 0.05), Math.ceil(box.height - 0.05)];
    const size = `${width}x${height}`;
    if (size === reported) return;
    reported = size;
    invoke("set_hud_size", { width, height }).catch(() => {});
  }
  $effect(() => {
    rows.map((r) => r.id).join();
    rings.map((r) => r.id).join();
    fpsView === null;
    cfg.items.join();
    cfg.compact;
    settings.lang;
    reportSize();
  });

  /** Where the button went down; null once it moves the gauge, or is up again. */
  let press: { x: number; y: number } | null = null;
  /** A hand on the button is never quite still: up to here it is a click. */
  const DRAG_PX = 4;
  let switched = 0;
  function onDown(e: MouseEvent) {
    if (e.button !== 0 || cfg.locked) return;
    e.preventDefault();
    press = { x: e.screenX, y: e.screenY };
  }
  function onMove(e: MouseEvent) {
    if (!press) return;
    if (!(e.buttons & 1)) press = null;
    else if (Math.max(Math.abs(e.screenX - press.x), Math.abs(e.screenY - press.y)) > DRAG_PX) {
      press = null;
      // Rust runs the system's move loop (see `start_move` in lib.rs); the window API's startDragging() needs a
      // permission this window does not have, and was refused without a word.
      invoke("start_move").catch(() => {});
    }
  }
  function onUp(e: MouseEvent) {
    if (e.button !== 0 || !press) return;
    press = null;
    // the second click of a double click is not a wish to have it back as it was
    if (e.timeStamp - switched < 400) return;
    switched = e.timeStamp;
    invoke("hud_switch", { compact: !cfg.compact }).catch(() => {});
  }

  onMount(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    systemDark = mq.matches;
    const onMq = (e: MediaQueryListEvent) => (systemDark = e.matches);
    mq.addEventListener("change", onMq);
    invoke<HudSettings>("get_hud")
      .then((c) => (cfg = c))
      .catch(() => {});
    const holdCorner = (c: [boolean, boolean]) => ([right, bottom] = c);
    invoke<[boolean, boolean]>("hud_corner").then(holdCorner, () => {});
    const unCorner = listen<[boolean, boolean]>("hud-corner", (e) => holdCorner(e.payload));
    invoke<Metrics>("get_metrics")
      .then(onMetrics)
      .catch(() => {});
    const unMetrics = listen<Metrics>("metrics", (e) => {
      onMetrics(e.payload);
      dropStalePing(); // the metrics come every second, pings or not
    });
    invoke<{ status: { running: boolean }; targets: { target: string; hist: (number | null)[] }[] }>("get_ping_state")
      .then((s) => {
        // only a running test: a continuous mode's history may be minutes old (the gauge would show it for 4 s)
        if (!s.status.running) return;
        const t = s.targets.find((x) => x.target !== GATEWAY) ?? s.targets[0];
        if (t) onPing(true, [{ target: t.target, ip: null, rtt: t.hist.at(-1) ?? null }]);
      })
      .catch(() => {});
    const unPing = listen<{ status: { running: boolean }; samples: PingSample[] }>("ping", (e) =>
      onPing(e.payload.status.running, e.payload.samples),
    );
    const unLook = listen<{ theme: ThemeMode; lang: Lang; style?: StyleMode }>("hud-look", (e) => {
      settings.theme = e.payload.theme;
      settings.langPref = e.payload.lang; // already the language in use (the gauge never saves)
      if (e.payload.style && STYLE_MODES.includes(e.payload.style)) settings.style = e.payload.style;
    });
    const unCfg = listen<HudSettings>("hud-config", (e) => {
      cfg = e.payload;
      settings.refresh(); // theme / language may have changed too
      systemDark = mq.matches;
    });
    return () => {
      mq.removeEventListener("change", onMq);
      unCorner.then((f) => f());
      unMetrics.then((f) => f());
      unPing.then((f) => f());
      unCfg.then((f) => f());
      unLook.then((f) => f());
    };
  });
</script>

<svelte:window oncontextmenu={(e) => e.preventDefault()} onmousemove={onMove} onmouseup={onUp} />

<!-- No tooltips on the gauge: Windows' own (white, over the rows) hid the very numbers one was looking at. -->
<div class="stage" class:right class:bottom>
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="card"
  class:small={cfg.compact}
  class:locked={cfg.locked}
  bind:this={card}
  style="--alpha:{Math.round(alpha * 100)}%"
  onmousedown={onDown}
>
{#if cfg.compact}
  {#each rings as r (r.id)}
    <div class="ring" class:warn={r.warn}>
      <svg width="38" height="38" viewBox="0 0 38 38" aria-hidden="true">
        <circle class="track" cx="19" cy="19" r="16.5" />
        <circle class="arc" cx="19" cy="19" r="16.5" stroke={r.color} pathLength="100" stroke-dasharray="{r.pct} 100" transform="rotate(-90 19 19)" />
      </svg>
      <b>{r.text}</b>
      <span class="k" style="color:var(--k-{r.id})">{r.label}</span>
    </div>
  {:else}
    <span class="v">PulseTray</span>
  {/each}
{:else}
  {#if fpsView}
    <div class="fps {fpsView.tone}">
      <b>{fpsView.num}</b><span class="u">FPS</span>
      {#if fpsView.low}<span class="low1 {fpsView.low.tone}"><i>{tr("fpsLow")}</i>{fpsView.low.num}</span>{/if}
      {#if fpsView.side}<span class="ms">{fpsView.side}</span>{/if}
    </div>
  {/if}
  {#each rows as r (r.id)}
    <div class="row">
      <span class="k" style="color:var(--k-{r.id})">{r.label}</span>
      {#if r.pair}
        <span class="pair">
          {#each r.pair as [arrow, num, unit] (arrow)}<span class="half"><i>{arrow}</i><b>{num}</b><u>{unit}</u></span>{/each}
        </span>
      {:else}
        <span class="v" class:warn={r.warn}>{#if r.aside}<span class={["aside", { low: r.aside.low }]}>{r.aside.text}</span>{/if}{r.value}</span>
      {/if}
      {#if r.pct != null}
        <span class="bar"><i style="width:{Math.min(100, Math.max(0, r.pct))}%;background:{r.color}"></i></span>
      {/if}
    </div>
  {:else}
    {#if !fpsView}<div class="row"><span class="v">PulseTray</span></div>{/if}
  {/each}
{/if}
</div>
</div>

<style>
  :global(html),
  :global(body) {
    background: transparent !important;
    margin: 0;
    overflow: hidden;
  }
  /* the whole window; the card stands at the corner that holds still while the window takes the card's size */
  .stage {
    position: fixed;
    inset: 0;
    display: flex;
    align-items: flex-start;
  }
  .stage.right {
    justify-content: flex-end;
  }
  .stage.bottom {
    align-items: flex-end;
  }
  .card {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
    /* fixed width: the window keeps its size while the numbers change */
    width: 204px;
    padding: 8px 10px;
    border-radius: 12px;
    background: color-mix(in srgb, var(--bg) var(--alpha), transparent);
    border: 1px solid color-mix(in srgb, var(--lo) 40%, transparent);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    cursor: pointer;
    user-select: none;
    box-sizing: border-box;
  }
  /* label colours: the plain accents are for graphics; as text on the light card they were 1.8 to 3:1. The card is the (neutral grey)
     page colour over whatever is behind it; over black these stay above 4.5:1 down to about 85 % opacity, below that how
     readable the labels are depends on what is behind the card (that is what the opacity choice trades away). */
  .card {
    --k-fps: #105230;
    --k-fps-mid: #7a3706;
    --k-fps-low: #8d1f1b;
    --k-cpu: #1a43a3;
    --k-ram: #5c2ca8;
    --k-gpu: #8f1b44;
    --k-net: #095243;
    --k-disk: #7a3706;
    --k-vram: var(--k-gpu);
    --k-ping: var(--k-net);
    --k-battery: #105230;
    --k-clock: var(--muted);
  }
  :global(:root[data-theme="dark"]) .card {
    --k-fps: var(--bat);
    --k-fps-mid: var(--disk);
    --k-fps-low: #ff7b72;
    --k-cpu: var(--cpu);
    --k-ram: var(--mem);
    --k-gpu: var(--gpu);
    --k-net: var(--net);
    --k-disk: var(--disk);
    --k-battery: var(--bat);
  }
  /*
   * Glass style (see glass.css): an opaque-like gradient, never below the card's own opacity (--alpha, 50 % and
   * up), with a faint colour glow in two corners, a rim and a light line on top. No backdrop-filter on purpose: this
   * window is transparent, so there is nothing behind it to blur, and the gauge is always on screen (CPU cost).
   */
  :global(:root[data-style="glass"]:not([data-theme="dark"])) .card {
    background:
      radial-gradient(120px 90px at 100% 0%, rgb(130 172 255 / 0.4), transparent 70%),
      radial-gradient(120px 90px at 0% 100%, rgb(110 222 192 / 0.3), transparent 70%),
      linear-gradient(
        160deg,
        color-mix(in srgb, #ffffff var(--alpha), transparent),
        color-mix(in srgb, #e6e6e6 var(--alpha), transparent)
      );
    border-color: rgb(255 255 255 / 0.85);
    box-shadow:
      inset 0 0 0 1px rgb(60 60 60 / 0.2),
      inset 0 1.5px 0 rgb(255 255 255 / 0.95);
  }
  :global(:root[data-style="glass"][data-theme="dark"]) .card {
    background:
      radial-gradient(120px 90px at 100% 0%, rgb(122 165 255 / 0.13), transparent 70%),
      radial-gradient(120px 90px at 0% 100%, rgb(61 220 187 / 0.08), transparent 70%),
      linear-gradient(
        160deg,
        color-mix(in srgb, #323232 var(--alpha), transparent),
        color-mix(in srgb, #1f1f1f var(--alpha), transparent)
      );
    border-color: rgb(255 255 255 / 0.24);
    box-shadow:
      inset 0 1.5px 0 rgb(255 255 255 / 0.2),
      inset 0 0 0 1px rgb(255 255 255 / 0.05);
  }
  .fps {
    display: flex;
    align-items: baseline;
    gap: 5px;
    padding-bottom: 5px;
    margin-bottom: 1px;
    border-bottom: 1px solid color-mix(in srgb, var(--text) 14%, transparent);
    white-space: nowrap;
  }
  .fps:last-child {
    padding-bottom: 0;
    margin-bottom: 0;
    border-bottom: 0;
  }
  .fps b {
    font-size: 24px;
    font-weight: 800;
    line-height: 1;
    letter-spacing: -0.5px;
  }
  .fps .u {
    font-size: 11px;
    font-weight: 800;
  }
  /* "1% 48": the slowest frames, next to the frame rate, in its colours */
  .fps .low1 {
    margin-left: 4px;
    /* room for "1% 144": the card keeps its width while the number changes */
    min-width: 3.4em;
    font-size: 12px;
    font-weight: 800;
    font-variant-numeric: tabular-nums;
  }
  .fps .low1 i {
    font-style: normal;
    font-size: 10px;
    font-weight: 700;
    margin-right: 2px;
    color: var(--muted);
  }
  .fps .low1.good {
    color: var(--k-fps);
  }
  .fps .low1.mid {
    color: var(--k-fps-mid);
  }
  .fps .low1.low {
    color: var(--k-fps-low);
  }
  .fps .ms {
    margin-left: auto;
    font-size: 11px;
    font-weight: 600;
    color: var(--muted);
  }
  .fps.good {
    color: var(--k-fps);
  }
  .fps.mid {
    color: var(--k-fps-mid);
  }
  .fps.low {
    color: var(--k-fps-low);
  }
  .fps.none {
    color: var(--muted);
  }
  .card:hover:not(.locked) {
    border-color: color-mix(in srgb, var(--text) 32%, transparent);
  }
  .card.locked {
    cursor: default;
  }
  /* small: four rings are exactly as wide as the open card, so nothing shifts sideways */
  .card.small {
    flex-direction: row;
    gap: 10px;
    width: auto;
    padding: 7px 10px 6px;
  }
  .ring {
    display: grid;
    justify-items: center;
    row-gap: 1px;
    animation: come 0.16s ease-out;
  }
  .ring svg,
  .ring b {
    grid-area: 1 / 1;
  }
  .ring b {
    align-self: center;
    font-size: 13px;
    font-weight: 750;
    letter-spacing: -0.3px;
    color: var(--text);
  }
  .ring.warn b,
  .v.warn {
    color: var(--k-fps-low);
  }
  .ring .k {
    font-size: 10.5px;
    line-height: 13px;
  }
  .ring circle {
    fill: none;
    stroke-width: 3.5;
  }
  .ring .track {
    stroke: color-mix(in srgb, var(--text) 14%, transparent);
  }
  .ring .arc {
    stroke-linecap: round;
  }
  .fps,
  .row {
    animation: come 0.16s ease-out;
  }
  @keyframes come {
    from {
      opacity: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .ring,
    .fps,
    .row {
      animation: none;
    }
  }
  .row {
    display: grid;
    grid-template-columns: 34px 1fr;
    grid-template-rows: auto auto;
    column-gap: 6px;
    align-items: center;
  }
  .k {
    font-weight: 700;
    font-size: 11px;
  }
  .v {
    font-weight: 650;
    color: var(--text);
    white-space: nowrap;
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .pair {
    display: flex;
    justify-content: space-between;
    font-weight: 650;
    color: var(--text);
    white-space: nowrap;
  }
  /* arrow at the left, the unit's start at a fixed place: only the number between them changes, towards the arrow */
  .half {
    display: grid;
    grid-template-columns: 10px 26px 34px;
  }
  .half i {
    font-style: normal;
    color: var(--k-net);
  }
  .half b {
    font-weight: inherit;
    text-align: right;
  }
  .half u {
    text-decoration: none;
    padding-left: 3px;
    font-size: 10.5px;
    line-height: 16px;
    font-weight: 600;
    color: var(--muted);
  }
  .aside {
    float: left;
    max-width: 100px;
    overflow: hidden;
    text-overflow: ellipsis;
    font-weight: 600;
    color: var(--muted);
  }
  .aside.low {
    color: var(--k-fps-low);
  }
  .bar {
    grid-column: 1 / 3;
    height: 3px;
    border-radius: 2px;
    /* a visible track: on the dark card the --lo track was invisible, so 86% looked like an arbitrary length */
    background: color-mix(in srgb, var(--text) 14%, transparent);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    border-radius: 2px;
  }
</style>
