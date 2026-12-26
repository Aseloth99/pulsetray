<script lang="ts">
  import { onMount, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import "../../app.css";
  import "../../glass.css";
  import { tr, pc } from "#lib/tr.ts";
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
  import { rateParts, celsius, size, spaceLow } from "#lib/format.ts";

  /**
   * Desktop mini gauge: a few live numbers in a small always-on-top window (see hud.rs). Its settings come from
   * Rust (`get_hud` / "hud-config"); it never writes the settings itself (only the main window does).
   */
  let cfg = $state<HudSettings>({ ...settings.hud });
  let m = $state<Metrics | null>(null);
  let card = $state<HTMLElement>();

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
    tip?: string;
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
  const clock = (lang: string) => new Date().toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit" });
  const rows = $derived.by((): Row[] => {
    if (!m) return [];
    const out: Row[] = [];
    // in the order the user chose (Settings > Mini Gauge > Order); FPS has its own place on top
    for (const id of cfg.items.filter((k) => k !== "fps" && HUD_ITEMS.includes(k))) {
      if (id === "cpu") {
        // like the GPU row: the temperature next to the load when there is a sensor
        const temp = m.cpuTempC != null ? ` · ${celsius(m.cpuTempC)}` : "";
        out.push({ id, label: "CPU", value: `${pc(m.cpuUsage)}${temp}`, pct: m.cpuUsage, color: "var(--cpu)" });
      } else if (id === "gpu") {
        const g = primaryGpu(m.gpus);
        if (!g) continue;
        const temp = g.sensors?.tempC != null ? ` · ${celsius(g.sensors.tempC)}` : "";
        out.push({ id, label: "GPU", value: `${pc(g.usage)}${temp}`, pct: g.usage, color: "var(--gpu)" });
      } else if (id === "ram") {
        const p = pct(m.memUsed, m.memTotal);
        out.push({ id, label: "RAM", value: pc(p), pct: p, color: "var(--mem)" });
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
        out.push({ id, label: "VRAM", value: pc(share), pct: share, color: "var(--gpu)" });
      } else if (id === "ping") {
        if (!ping) continue; // only while a ping test runs
        out.push({
          id,
          label: tr("ping"),
          value: ping.rtt == null ? "—" : `${Math.round(ping.rtt)} ms`,
          color: "var(--net)",
          tip: ping.target,
        });
      } else if (id === "battery") {
        if (!m.battery.present) continue;
        out.push({
          id,
          label: tr("battery"),
          value: `${pc(m.battery.percent)}${m.battery.charging ? " ⚡" : ""}`,
          pct: m.battery.percent,
          color: "var(--bat)",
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
   */
  const fpsView = $derived.by(() => {
    if (!m || !cfg.items.includes("fps")) return null;
    const f = m.fps;
    const v = f?.fps ?? null;
    const tone = v == null ? "none" : v >= 60 ? "good" : v >= 30 ? "mid" : "low";
    const side =
      v != null && f?.frameMs != null ? `${f.frameMs.toFixed(1)} ms` : f?.error === "denied" ? tr("fpsNoAccess") : "";
    // the 1 % low, coloured like the frame rate by the same steps (it is the number that shows a stutter)
    const l = v != null ? (f?.low1 ?? null) : null;
    const low = l == null ? null : { num: String(Math.round(l)), tone: l >= 60 ? "good" : l >= 30 ? "mid" : "low" };
    const lowTip = l == null ? "" : tr("fpsLowTip").replace("{v}", l.toFixed(1));
    const tip = !f
      ? ""
      : f.error === "denied"
        ? tr("fpsDenied")
        : f.error
          ? tr("fpsFailed")
          : v != null
            ? [f.app, `${v.toFixed(1)} FPS`, f.frameMs != null ? `${f.frameMs.toFixed(1)} ms` : ""].filter(Boolean).join(" · ") +
              (lowTip ? `\n${lowTip}` : "")
            : `${f.app ? `${f.app}: ` : ""}${tr("fpsNone")}`;
    return { num: v != null ? String(Math.round(v)) : "—", tone, side, tip, low };
  });

  /** Tells Rust how big the window must be (the card, nothing around it) — only when it really changed: resizing
   *  the window every second (the card followed the text width) made the gauge cost several times more CPU. */
  let reported = "";
  async function reportSize() {
    await tick();
    if (!card) return;
    const size = `${card.offsetWidth}x${card.offsetHeight}`;
    if (size === reported) return;
    reported = size;
    invoke("set_hud_size", { width: card.offsetWidth, height: card.offsetHeight }).catch(() => {});
  }
  $effect(() => {
    rows.map((r) => r.id).join();
    fpsView === null;
    cfg.items.join();
    settings.lang;
    reportSize();
  });

  function onDown(e: MouseEvent) {
    if (e.button !== 0 || cfg.locked) return;
    // Rust runs the system's move loop (see `start_move` in lib.rs); the window API's startDragging() needs a
    // permission this window does not have, and was refused without a word.
    e.preventDefault();
    invoke("start_move").catch(() => {});
  }

  onMount(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    systemDark = mq.matches;
    const onMq = (e: MediaQueryListEvent) => (systemDark = e.matches);
    mq.addEventListener("change", onMq);
    invoke<HudSettings>("get_hud")
      .then((c) => (cfg = c))
      .catch(() => {});
    invoke<Metrics>("get_metrics")
      .then((v) => (m = v))
      .catch(() => {});
    const unMetrics = listen<Metrics>("metrics", (e) => {
      m = e.payload;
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
      unMetrics.then((f) => f());
      unPing.then((f) => f());
      unCfg.then((f) => f());
      unLook.then((f) => f());
    };
  });
</script>

<svelte:window oncontextmenu={(e) => e.preventDefault()} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="card"
  class:locked={cfg.locked}
  bind:this={card}
  style="--alpha:{Math.round(alpha * 100)}%"
  onmousedown={onDown}
  title={cfg.locked ? "" : tr("hudDragTip")}
>
  {#if fpsView}
    <div class="fps {fpsView.tone}" title={fpsView.tip || undefined}>
      <b>{fpsView.num}</b><span class="u">FPS</span>
      {#if fpsView.low}<span class="low1 {fpsView.low.tone}"><i>{tr("fpsLow")}</i>{fpsView.low.num}</span>{/if}
      {#if fpsView.side}<span class="ms">{fpsView.side}</span>{/if}
    </div>
  {/if}
  {#each rows as r (r.id)}
    <div class="row" title={r.tip || undefined}>
      <span class="k" style="color:var(--k-{r.id})">{r.label}</span>
      {#if r.pair}
        <span class="pair">
          {#each r.pair as [arrow, num, unit] (arrow)}<span class="half"><i>{arrow}</i><b>{num}</b><u>{unit}</u></span>{/each}
        </span>
      {:else}
        <span class="v">{#if r.aside}<span class={["aside", { low: r.aside.low }]}>{r.aside.text}</span>{/if}{r.value}</span>
      {/if}
      {#if r.pct != null}
        <span class="bar"><i style="width:{Math.min(100, Math.max(0, r.pct))}%;background:{r.color}"></i></span>
      {/if}
    </div>
  {:else}
    {#if !fpsView}<div class="row"><span class="v">PulseTray</span></div>{/if}
  {/each}
</div>

<style>
  :global(html),
  :global(body) {
    background: transparent !important;
    margin: 0;
    overflow: hidden;
  }
  .card {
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
    cursor: grab;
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
  .card.locked {
    cursor: default;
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
    grid-template-columns: 10px 26px 28px;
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
