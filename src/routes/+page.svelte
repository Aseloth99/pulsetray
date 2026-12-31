<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { fade, fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { invoke } from "@tauri-apps/api/core";
  import { emitTo, listen } from "@tauri-apps/api/event";
  import { getVersion } from "@tauri-apps/api/app";
  import "../app.css";
  import "../glass.css";
  import AdminRestart from "#lib/AdminRestart.svelte";
  import Icon from "#lib/Icon.svelte";
  import Tooltip from "#lib/Tooltip.svelte";
  import { tip } from "#lib/tipstate.svelte.ts";
  import { ms } from "#lib/motion.svelte.ts";
  import CpuTile from "#lib/tiles/CpuTile.svelte";
  import MemoryTile from "#lib/tiles/MemoryTile.svelte";
  import NetworkTile from "#lib/tiles/NetworkTile.svelte";
  import DiskTile from "#lib/tiles/DiskTile.svelte";
  import GpuTile from "#lib/tiles/GpuTile.svelte";
  import NpuTile from "#lib/tiles/NpuTile.svelte";
  import BatteryTile from "#lib/tiles/BatteryTile.svelte";
  import ProcessesTile from "#lib/tiles/ProcessesTile.svelte";
  import SystemTile from "#lib/tiles/SystemTile.svelte";
  import PingTile from "#lib/tiles/PingTile.svelte";
  import WifiTile from "#lib/tiles/WifiTile.svelte";
  import type { Key } from "#lib/i18n.ts";
  import { tr, pcText } from "#lib/tr.ts";
  import { popupShortcut } from "#lib/shortcuts.ts";
  import {
    settings,
    SYSTEM_LANG,
    DEFAULT_PING_TARGETS,
    HISTORY_CHOICES,
    CSV_EVERY,
    TRAY_ICONS,
    HUD_ITEMS,
    HUD_RINGS,
    toggleHudItem,
    moveHudItem,
    DISK_PCTS,
    GPU_TEMPS,
    HOG_PCTS,
    STYLE_MODES,
    applyStyle,
    type AlertSettings,
    type HudItem,
    type TileId,
    type StyleMode,
    type ThemeMode,
    type TrayIcon,
    type ViewMode,
  } from "#lib/settings.svelte.ts";
  import { THEME_MODES, LANG_PREFS, langChoiceLabel } from "#lib/prefs.ts";
  import { store } from "#lib/metrics.svelte.ts";
  import { caps } from "#lib/caps.svelte.ts";
  import BatteryHistory from "#lib/BatteryHistory.svelte";
  import DataUsage from "#lib/DataUsage.svelte";
  import DiagnoseView from "#lib/DiagnoseView.svelte";
  import AppsView, { type AppsTab } from "#lib/AppsView.svelte";
  import HistoryView from "#lib/HistoryView.svelte";
  import { diag } from "#lib/diagnose.svelte.ts";
  import { verdict } from "#lib/diagnose.ts";
  import { primaryGpu } from "#lib/gpus.ts";
  import UpdateView from "#lib/UpdateView.svelte";
  import { update } from "#lib/update.svelte.ts";
  import { DETAIL, coveredBy, type RowChip } from "#lib/tiledetail.ts";
  import TileMenu from "#lib/TileMenu.svelte";
  import { tileCopyText, type TileAction } from "#lib/tilemenu.ts";
  import { parsePort, setupStep, setupErrorKey, statusLine } from "#lib/sensors.ts";
  import { sensorRequest } from "#lib/sensorrequest.svelte.ts";
  import SettingsNav from "#lib/SettingsNav.svelte";
  import SettingGroup from "#lib/SettingGroup.svelte";
  import SettingRow from "#lib/SettingRow.svelte";
  import { FIRST_PAGE, navCompact, pageDef, type SettingsPage } from "#lib/settingspages.ts";
  import { mouseBack, noBrowserMenu } from "#lib/pagekeys.ts";

  let view = $state<"main" | "settings" | "battery" | "data" | "diagnose" | "update" | "apps" | "history">("main");
  /** The Apps page's tab, and the page itself (Ctrl+F puts the cursor into its search). */
  let appsTab = $state<AppsTab>("apps");
  /** Files dropped on the window ("who is using it?"), and whether some are being held over it. */
  let droppedFiles = $state.raw<string[] | null>(null);
  let dropping = $state(false);
  let appsView = $state<AppsView>();
  /** The Settings page on screen (settingspages.ts). Every visit of the popup starts again on the first one. */
  let settingsPage = $state<SettingsPage>(FIRST_PAGE);
  /** Width of the Settings area: a narrow popup keeps only the sidebar's icons. */
  let settingsW = $state(0);
  const compactNav = $derived(navCompact(settingsW));
  /** The scrolling page area: a new page starts at its top. */
  let paneEl = $state<HTMLElement>();
  function openPage(id: SettingsPage) {
    if (settingsPage === id) return;
    settingsPage = id;
    if (paneEl) paneEl.scrollTop = 0;
  }
  type Notice = { id: string; text: string; url: string; level: string };
  /** Announcement from macik.com.tr; nothing is shown until the server sends one and until it is dismissed. */
  let notice = $state<Notice | null>(null);
  const noticeShown = $derived(notice !== null && notice.id !== settings.dismissedNotice);
  const SITE = "https://macik.com.tr";
  function dismissNotice() {
    if (!notice) return;
    settings.dismissedNotice = notice.id;
    settings.save();
  }
  let autostart = $state(false);
  let systemDark = $state(false);

  const m = $derived(store.data);
  const adv = $derived(settings.advanced);
  const theme = $derived(settings.theme === "system" ? (systemDark ? "dark" : "light") : settings.theme);

  /**
   * Columns follow the width: as many as fit (1 to 3). Advanced tiles carry more text, so they
   * need more room each. Before the first measurement fall back to the fixed popup widths.
   */
  let mainW = $state(0);
  const cols = $derived.by(() => {
    if (!mainW) return adv ? 2 : 3;
    const content = mainW - 36;
    const minTile = adv ? 320 : 150;
    return Math.min(3, Math.max(1, Math.floor((content + 16) / (minTile + 16))));
  });
  const POPUP_WIDTH = { classic: 564, advanced: 736 };

  /**
   * Whether the hardware behind an optional tile is there (no battery on a desktop, no GPU, no Wi-Fi
   * link). One failed read must not make a tile vanish and the masonry re-balance, so a tile that has
   * been showing stays until its data has been missing for several updates in a row.
   */
  const GONE_AFTER = 4;
  const missing = { battery: 0, gpu: 0, wifi: 0, npu: 0 };
  let present = $state({ battery: false, gpu: false, wifi: false, npu: false });
  $effect(() => {
    const cur = m;
    if (!cur || view !== "main") return;
    const now = {
      battery: cur.battery.present,
      gpu: cur.gpus.length > 0,
      wifi: cur.wifi != null || cur.wifiPresent === true,
      npu: (cur.npus?.length ?? 0) > 0,
    };
    untrack(() => {
      for (const k of ["battery", "gpu", "wifi", "npu"] as const) {
        if (now[k]) {
          missing[k] = 0;
          if (!present[k]) present[k] = true;
        } else if (present[k] && ++missing[k] >= GONE_AFTER) {
          present[k] = false;
        }
      }
    });
  });

  // Which tile options this PC can show (Settings greys out the rest). GPU sensors are only read while the GPU tile is on
  // screen; everything else is measured all the time, so it keeps being judged while Settings is open.
  $effect(() => {
    const cur = m;
    if (!cur) return;
    const gpuMeasured = view === "main" && settings.tiles.some((t) => t.id === "gpu" && t.visible);
    untrack(() => caps.observe(cur, gpuMeasured));
  });

  /** Modules whose hardware isn't there (only known once samples came in on the main view). */
  const absentKey: Partial<Record<TileId, Key>> = { battery: "absentBattery", wifi: "absentWifi", gpu: "absentGpu" };
  let sampled = $state(false);
  $effect(() => {
    if (m && view === "main" && !sampled) setTimeout(() => (sampled = true), 3000);
  });
  function absent(id: TileId): Key | undefined {
    const key = absentKey[id];
    return key && sampled && !present[id as "battery" | "gpu" | "wifi"] ? key : undefined;
  }

  /** Settings > Modules leaves out the NPU on a PC without one (most PCs): a module that can never show. */
  const unlisted = (id: TileId) => id === "npu" && !present.npu;

  /** Tiles that currently have something to show. */
  const visibleTiles = $derived(
    settings.tiles
      .filter((x) => {
        if (!x.visible) return false;
        if (x.id === "battery" || x.id === "gpu" || x.id === "wifi" || x.id === "npu") return present[x.id];
        return true;
      })
      .map((x) => x.id),
  );

  /**
   * Masonry: every tile is as tall as its content and goes into the currently shortest column, so
   * nothing is stretched and no gaps are left. Heights are estimated at first, then measured once per
   * layout (columns / mode / tile set / language) and frozen, so tiles never jump columns while the
   * numbers tick.
   */
  const EST: Record<TileId, [number, number]> = {
    cpu: [235, 340],
    memory: [265, 420],
    gpu: [255, 340],
    npu: [225, 330],
    network: [265, 450],
    disk: [225, 245],
    battery: [250, 375],
    ping: [190, 330],
    processes: [200, 210],
    wifi: [180, 190],
    system: [170, 230],
  };
  let measured = $state<Record<string, number>>({});
  /** Bumped every time the popup is shown: the lists inside the tiles may have changed in the meantime. */
  let shownCount = $state(0);
  /** Tiles whose height depends on data that arrives a moment after start-up (process list, hardware facts). */
  const settled = $derived(`${(m?.topCpu.length ?? 0) > 0}|${store.hw != null}|${m?.disks.length ?? 0}`);
  /** Customised rows / charts change tile heights too. */
  const detailKey = $derived(JSON.stringify(settings.details));
  const layoutKey = $derived(`${cols}|${adv}|${visibleTiles.join(",")}|${settings.lang}|${settled}|${shownCount}|${detailKey}`);
  let measuredKey = "";

  const columns = $derived.by(() => {
    const out: TileId[][] = Array.from({ length: cols }, () => []);
    const h = new Array<number>(cols).fill(0);
    for (const id of visibleTiles) {
      let k = 0;
      for (let i = 1; i < cols; i++) if (h[i] < h[k]) k = i;
      out[k].push(id);
      h[k] += (measured[id] ?? EST[id][adv ? 1 : 0]) + 16;
    }
    return out;
  });

  /**
   * The app list fills what its column has left below the tallest one with more apps (up to 10), instead of
   * leaving an empty strip. Worked out from the measured heights, which never include these extra rows, so the
   * layout itself doesn't move.
   */
  let procRowH = $state(0);
  const procExtra = $derived.by(() => {
    const k = columns.findIndex((c) => c.includes("processes"));
    if (k < 0 || !procRowH || measured.processes == null) return 0;
    const hs = columns.map((c) => c.reduce((s, id) => s + (measured[id] ?? EST[id][adv ? 1 : 0]) + 16, 0));
    return Math.max(0, Math.floor((Math.max(...hs) - hs[k] - 4) / procRowH));
  });

  /** Height of the bars between the header and the tiles (announcement, "Update · vX" pill). */
  function noticeBarsH(): number {
    let sum = 0;
    document.querySelectorAll<HTMLElement>(".notice").forEach((el) => (sum += el.offsetHeight + 6));
    return sum;
  }
  /** Everything in the popup except the tiles themselves: header, notice line, paddings. */
  function chromeH(): number {
    const head = document.querySelector<HTMLElement>("header.top");
    const main = document.querySelector<HTMLElement>("main");
    if (!head || !main) return 130;
    const cs = getComputedStyle(main);
    const bar = noticeBarsH();
    return head.offsetHeight + bar + parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + 28;
  }
  /** Height the tiles need in `n` columns (same shortest-column rule as the masonry, from measured heights). */
  function heightIn(n: number): number {
    const h = new Array<number>(n).fill(0);
    for (const id of visibleTiles) {
      let k = 0;
      for (let i = 1; i < n; i++) if (h[i] < h[k]) k = i;
      h[k] += (measured[id] ?? EST[id][adv ? 1 : 0]) + 16;
    }
    return Math.max(...h) - 16 + chromeH();
  }
  /**
   * Advanced mode normally has two columns. When two columns would be taller than a comfortable height
   * (MAX_POPUP_H) and the screen is wide enough, the popup goes three columns wide instead.
   */
  const WIDE_WIDTH = 1064;
  const popupW = $derived.by(() => {
    const mode = adv ? "advanced" : "classic";
    if (!adv || screen.availWidth < WIDE_WIDTH + 40 || view !== "main") return POPUP_WIDTH[mode];
    const cap = Math.min(MAX_POPUP_H, screen.availHeight - 16);
    return heightIn(2) > cap ? WIDE_WIDTH : POPUP_WIDTH[mode];
  });

  $effect(() => {
    const key = layoutKey;
    if (view !== "main" || !m || key === measuredKey) return;
    tick().then(() =>
      requestAnimationFrame(() => {
        const next: Record<string, number> = {};
        const gapAfter = (el: HTMLElement) => parseFloat(getComputedStyle(el.parentElement!).rowGap) || 0;
        document.querySelectorAll<HTMLElement>("[data-tile]").forEach((el) => {
          let h = el.offsetHeight;
          // The app list's extra rows only fill leftover room: they are not part of the tile's own height.
          el.querySelectorAll<HTMLElement>("[data-extra]").forEach((r) => (h -= r.offsetHeight + gapAfter(r)));
          next[el.dataset.tile!] = h;
        });
        const row = document.querySelector<HTMLElement>("[data-tile=processes] .row");
        if (row) procRowH = row.offsetHeight + gapAfter(row);
        measuredKey = key;
        measured = next;
      }),
    );
  });

  type Edge = "North" | "South" | "East" | "West" | "NorthEast" | "NorthWest" | "SouthEast" | "SouthWest";
  const edges: { dir: Edge; cls: string }[] = [
    { dir: "North", cls: "n" },
    { dir: "South", cls: "s" },
    { dir: "East", cls: "e" },
    { dir: "West", cls: "w" },
    { dir: "NorthEast", cls: "ne" },
    { dir: "NorthWest", cls: "nw" },
    { dir: "SouthEast", cls: "se" },
    { dir: "SouthWest", cls: "sw" },
  ];
  /** True from the moment a grip is pressed until Rust says the drag has ended (`resize-ended`, mouse button released). */
  let userResizing = false;
  /** The window actually changed size while the grip was held (a plain click on a grip leaves no remembered size). */
  let resizedByUser = false;
  /** When a grip was last pressed: the system's resize loop swallows the release, so no `dblclick` ever arrives. */
  let lastGripPress = 0;
  /** The previous press on a grip moved the window (so the next press is another drag, not a double click). */
  let lastGripMoved = false;
  const startResize = (dir: Edge) => (e: MouseEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    // The second press of a double click on an edge: fit the popup to its content again.
    const now = performance.now();
    if (now - lastGripPress < 450 && !lastGripMoved) {
      lastGripPress = 0;
      // a moment later: Rust is still ending the first press's resize flag, and while it is up it ignores size requests
      setTimeout(fitContent, 150);
      return;
    }
    lastGripPress = now;
    userResizing = true;
    resizedByUser = false;
    // Rust raises its "resizing" flag and starts the drag in one step: the drag shuffles the focus, and with two separate
    // calls the popup was hidden as "clicked elsewhere" before the flag was up (it closed instead of resizing).
    invoke("start_resize", { dir }).catch(() => {
      userResizing = false;
    });
  };
  /** A press on the header (not on one of its buttons) moves a pinned popup; Rust runs the system's move loop. */
  function startMove(e: MouseEvent) {
    if (e.button !== 0 || !settings.pinned) return;
    if ((e.target as HTMLElement).closest("button, [role=switch], a, input, select")) return;
    e.preventDefault();
    invoke("start_move").catch(() => {});
  }
  function endResize() {
    userResizing = false;
    lastGripMoved = resizedByUser;
    if (!resizedByUser) {
      fit(); // a click on a grip that moved nothing: whatever refit was held back during the press happens now
      return;
    }
    resizedByUser = false;
    // The last size events can arrive after this one: remember the size the window has a moment from now.
    clearTimeout(sizeTimer);
    sizeTimer = setTimeout(saveUserSize, 150);
  }
  /** A pinned popup has no remembered size of its own; this says whether it currently hugs its content. */
  let pinnedFitted = $state(false);
  /** Measured, not remembered: whatever way the window got its size (grip, window border, pinned default). */
  let winW = $state(0);
  let winH = $state(0);
  let needH = $state<number | null>(null);
  /** The "fit to content" button shows whenever the popup is not exactly as wide/tall as its tiles want. */
  const showFit = $derived(
    view === "main" &&
      needH !== null &&
      (Math.abs(winH - needH) > 8 || Math.abs(winW - Math.min(popupW, screen.availWidth - 16)) > 8),
  );
  function refreshSizes() {
    winW = window.innerWidth;
    winH = window.innerHeight;
    needH = measureNeed();
  }
  /** Fit button (or double-click on an edge): forget the remembered size and hug the content again. */
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const fitContent = async () => {
    const mode = adv ? "advanced" : "classic";
    settings.sizes[mode] = null;
    settings.save();
    pinnedFitted = true;
    try {
      await invoke("set_custom_size", { custom: false });
      const width = Math.min(popupW, screen.availWidth - 16);
      await invoke("set_popup_width", { width: popupW });
      if (settings.pinned) {
        // The tiles reflow when the width changes, so the height is measured after the new width is in place.
        await invoke("resize_popup", { width, height: window.innerHeight });
        for (let i = 0; i < 2; i++) {
          await sleep(250);
          const need = measureNeed();
          if (need !== null) await invoke("resize_popup", { width, height: need });
        }
      } else {
        await sleep(250);
        fit();
      }
    } catch {
      /* the window is gone or the call failed: nothing to fit */
    }
    refreshSizes();
  };

  /**
   * The popup is exactly as tall as its tiles (no empty strip at the bottom); a pinned popup is sized by
   * the user, and Settings keeps the full height. Rust clamps the value to the screen.
   * MAX_POPUP_H only decides two or three columns; the height itself may grow up to the screen (MAX_FIT_H is
   * Rust's own limit in `set_popup_height`), so the tiles are never cut off at the bottom when they fit.
   */
  const MAX_POPUP_H = 880;
  const MAX_FIT_H = 1400;
  let masonryEl = $state<HTMLElement>();
  /** Height the popup needs to show all tiles, or null when the main view isn't laid out. */
  function measureNeed(): number | null {
    if (view !== "main" || !masonryEl) return null;
    const head = document.querySelector<HTMLElement>("header.top");
    const main = document.querySelector<HTMLElement>("main");
    if (!head || !main) return null;
    const cs = getComputedStyle(main);
    const bar = noticeBarsH();
    const need = head.offsetHeight + bar + parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + masonryEl.offsetHeight + 28;
    // Only content taller than the screen scrolls.
    return Math.min(Math.ceil(need), MAX_FIT_H, screen.availHeight - 16);
  }
  function fit() {
    const need = measureNeed();
    if (need === null) return;
    if (!settings.pinned) invoke("set_popup_height", { height: need });
    else if (pinnedFitted && settings.sizes[adv ? "advanced" : "classic"] == null) {
      // A pinned popup that hugs its content keeps doing so when the content grows (e.g. the app list arrives).
      invoke("resize_popup", { width: Math.min(popupW, screen.availWidth - 16), height: need });
    }
    // The window follows a moment later; measure again once it has.
    setTimeout(refreshSizes, 250);
  }
  /**
   * After a show Rust keeps the window invisible until this has run (`popup_settled` in lib.rs): wait for the layout
   * measurement and the reflow it causes, give Rust the final height, then say "ready". Without an answer Rust reveals
   * the window by itself after 250 ms, so the popup never visibly changes size right after it appears.
   */
  async function settleAfterShow() {
    const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
    const t0 = performance.now();
    await tick();
    // Done once the measurement has run and the needed height stayed the same for a few frames in a row (the
    // reflow and its ResizeObserver callback come after the measurement); never longer than 180 ms.
    let need: number | null = null;
    let stable = 0;
    while (performance.now() - t0 < 180) {
      await frame();
      const now = measuredKey === layoutKey ? measureNeed() : null;
      stable = now !== null && now === need ? stable + 1 : 0;
      need = now;
      if (stable >= 3) break;
    }
    if (need !== null && !settings.pinned) await invoke("set_popup_height", { height: need }).catch(() => {});
    invoke("popup_settled").catch(() => {});
  }
  $effect(() => {
    if (view !== "main" && view !== "update") invoke("set_popup_height", { height: 744 });
    if (view !== "main" || !masonryEl) return;
    const ro = new ResizeObserver(fit);
    ro.observe(masonryEl);
    fit();
    return () => ro.disconnect();
  });

  // The announcement line and the update pill change the content height: re-fit when they appear or go away.
  $effect(() => {
    noticeShown;
    update.offer;
    tick().then(fit);
  });

  let version = $state("");
  /** Result of the last "Check" in Settings (an offer shows as the "Update · vX" button instead, see the template). */
  type CheckState = "idle" | "checking" | "ok" | "failed" | "dev";
  let updateState = $state<CheckState>("idle");
  let checkBusy = $state(false);

  // The update screen is as tall as its content (the notes box scrolls inside it), also when the popup has a size of
  // the user's own (pinned or dragged): Rust puts that size aside and brings it back when the screen is left.
  const UPDATE_MIN_H = 300;
  let updEl = $state<HTMLElement>();
  function fitUpdate() {
    const head = document.querySelector<HTMLElement>("header.top");
    const main = document.querySelector<HTMLElement>("main");
    if (!head || !main || !updEl) return;
    const cs = getComputedStyle(main);
    const need = head.offsetHeight + parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + updEl.offsetHeight + 28;
    invoke("fit_update_view", { height: Math.min(Math.max(Math.ceil(need), UPDATE_MIN_H), MAX_FIT_H, screen.availHeight - 16) });
  }
  $effect(() => {
    if (view !== "update" || !updEl) return;
    const ro = new ResizeObserver(fitUpdate);
    ro.observe(updEl);
    fitUpdate();
    return () => ro.disconnect();
  });
  // Leaving the update screen (back, Later, Esc): the size of the user's own comes back (nothing happens without one).
  let onUpdateView = false;
  $effect(() => {
    const now = view === "update";
    if (onUpdateView && !now) invoke("leave_update_view").catch(() => {});
    onUpdateView = now;
  });
  /** Back from the update screen. Leaving while a download runs stops it (a download nobody sees must not end in a restart). */
  function leaveUpdate() {
    if (update.phase.state === "downloading") update.cancel();
    view = "main";
  }
  // "Why Is It Slow?": leaving the page ends a measurement; one that ends while the popup is closed says so in a notification,
  // and the next opening shows what it found.
  let onDiagnose = false;
  $effect(() => {
    const now = view === "diagnose";
    if (onDiagnose && !now) untrack(() => diag.leave());
    onDiagnose = now;
  });
  diag.onUnseen = (r) => {
    const v = verdict(r, settings.lang);
    const body = v.level === "good" ? v.title : `${v.title}: ${v.text}`;
    invoke("diagnose_done", { title: tr("dg_done"), body }).catch(() => {});
  };
  /** "Later": this version is remembered and no longer installs by itself (the pill and "Update" stay). */
  function laterUpdate() {
    update.later();
    leaveUpdate();
  }

  $effect(() => {
    invoke("set_pinned", { pinned: settings.pinned });
  });

  // Only measure what is on screen (the process list, GPU counters, battery IOCTLs and pings cost CPU).
  $effect(() => {
    // The live preview in "Customize" shows the tile too, so its data is measured while that panel is open.
    const on = (id: TileId) =>
      (view === "main" && settings.tiles.some((t) => t.id === id && t.visible)) ||
      (view === "settings" && settingsPage === "modules" && openDetail === id);
    invoke("set_features", {
      processes: on("processes"),
      gpu: on("gpu"),
      npu: on("npu"),
      battery: on("battery"),
      wifi: on("wifi"),
      ping: settings.tiles.some((t) => t.id === "ping" && t.visible),
    });
  });

  $effect(() => {
    invoke("set_ping_targets", { targets: $state.snapshot(settings.pingTargets) });
  });

  $effect(() => {
    invoke("set_tray_icon", { mode: settings.trayIcon }).catch(() => {});
  });

  // Sensor support (lhm.rs, lhmsetup.rs): the values Windows does not give, read from LibreHardwareMonitor and shown
  // in their own tiles. Optional, off by default; asked only while this is on, on the port set here.
  $effect(() => {
    invoke("set_sensors", { enabled: settings.lhm, port: settings.lhmPort }).catch(() => {});
  });
  /**
   * The question asked in place: set it up ("install"), switch the old visible set-up over ("migrate"), set it up
   * again ("repair"), or, right after switching it off, remove what PulseTray installed ("remove"). Nothing is
   * downloaded, installed or removed before it is answered with yes.
   */
  let lhmAsk = $state<"install" | "migrate" | "repair" | "update" | "remove" | null>(null);
  let lhmBusy = $state(false);
  /** The one line under the switch that says how it went. */
  let lhmMsg = $state<{ text: string; bad: boolean } | null>(null);
  /** While it is on: what it is doing, and the one button that helps (sensors.ts). */
  const lhmLine = $derived(settings.lhm && !lhmAsk ? statusLine(m?.sensors) : null);
  let sensorsEl = $state<HTMLElement>();
  function setLhm(on: boolean) {
    settings.lhm = on;
    settings.save();
  }
  /** What is on this PC (lhmsetup.rs `Setup`), or null when that could not be asked. */
  async function sensorSetup(): Promise<unknown> {
    lhmBusy = true;
    try {
      return await invoke("sensors_state", { port: settings.lhmPort });
    } catch {
      return null;
    } finally {
      lhmBusy = false;
    }
  }
  async function toggleLhm() {
    if (lhmBusy) return;
    lhmMsg = null;
    if (settings.lhm) {
      // off at once; what PulseTray installed for it is offered for removal (one question)
      setLhm(false);
      const found = await sensorSetup();
      lhmAsk = found === "service" || found === "legacy" ? "remove" : null;
      return;
    }
    // the switch while a question is open: "Cancel" for the set-up; switching back on after "Remove?" just keeps it
    if (lhmAsk && lhmAsk !== "remove") return cancelLhm();
    lhmAsk = null;
    const step = setupStep(await sensorSetup());
    if (step === "enable") setLhm(true);
    else if (step === "fail") lhmMsg = { text: tr("lhmErrFailed"), bad: true };
    else lhmAsk = step;
  }
  /** The status line's button: the question that goes with it. */
  function lhmAction(action: "install" | "migrate" | "repair" | "update") {
    if (lhmBusy) return;
    lhmMsg = null;
    lhmAsk = action;
  }
  /** The question's yes: only a success switches the feature on; anything else leaves it as it was and says why. */
  async function confirmLhm() {
    const ask = lhmAsk;
    if (!ask || lhmBusy) return;
    lhmBusy = true;
    try {
      if (ask === "remove") {
        await invoke("sensors_remove");
        lhmMsg = { text: tr("lhmRemoved"), bad: false };
      } else {
        // the status line takes over from here ("Connecting…", then "Running invisibly")
        await invoke("sensors_install", { port: settings.lhmPort });
        setLhm(true);
      }
    } catch (e) {
      lhmMsg = { text: tr(setupErrorKey(e)), bad: true };
    } finally {
      lhmAsk = null;
      lhmBusy = false;
    }
  }
  function cancelLhm() {
    if (lhmBusy) return;
    const ask = lhmAsk;
    lhmAsk = null;
    // "Keep" after switching off needs no word; any other "Cancel" says that nothing changed
    lhmMsg = ask === "remove" ? null : { text: tr("lhmCancelled"), bad: false };
  }
  // A tile's offer (SensorOffer.svelte): Settings opens at Sensor Support, with the question for it.
  let seenRequest = sensorRequest.n;
  $effect(() => {
    const n = sensorRequest.n;
    if (n === seenRequest) return;
    seenRequest = n;
    untrack(() => openSensorAsk(sensorRequest.kind));
  });
  async function openSensorAsk(kind: "install" | "migrate" | "update") {
    // Sensor Support is on Settings > General
    settingsPage = "general";
    view = "settings";
    await tick();
    sensorsEl?.scrollIntoView({ block: "center" });
    if (lhmBusy) return;
    if (kind !== "install") lhmAction(kind);
    else if (!settings.lhm && !lhmAsk) await toggleLhm();
  }
  /** The port box: a port is kept; anything else puts the old one back. */
  function setLhmPort(e: Event) {
    const box = e.currentTarget as HTMLInputElement;
    const port = parsePort(box.value);
    if (port == null) {
      box.value = String(settings.lhmPort);
      return;
    }
    settings.lhmPort = port;
    settings.save();
  }

  // ---- Settings > General > CSV Log (csvlog.rs writes the rows from the sampling loop)
  $effect(() => {
    invoke("set_csv_log", { config: { on: settings.csvLog, every: settings.csvEvery } }).catch(() => {});
  });

  // ---- Settings > General > Keep History (longhist.rs writes a line a minute)
  $effect(() => {
    invoke("set_long_history", { on: settings.keepHistory }).catch(() => {});
  });
  /** "Delete History" asks once more on the button itself. */
  let histAsk = $state<"" | "sure" | "done">("");
  let histTimer: ReturnType<typeof setTimeout> | undefined;
  async function clearHistory() {
    clearTimeout(histTimer);
    if (histAsk !== "sure") histAsk = "sure";
    else {
      await invoke("clear_long_history").catch(() => {});
      histAsk = "done";
    }
    histTimer = setTimeout(() => (histAsk = ""), histAsk === "sure" ? 4000 : 2000);
  }

  // ---- Settings > Alerts (the backend watches the samples and sends Windows notifications)
  $effect(() => {
    invoke("set_alerts", { config: { ...$state.snapshot(settings.alerts), lang: settings.lang } }).catch(() => {});
  });
  type AlertRow = { id: "disk" | "memory" | "temp" | "health" | "hog"; icon: string; label: Key; sub: Key; choice?: Choice };
  type Choice = { key: "diskPct" | "gpuTemp" | "hogPct"; label: Key; options: number[]; text: (v: number) => string };
  const pctText = (v: number) => pcText(v);
  const ALERT_ROWS: AlertRow[] = [
    { id: "disk", icon: "disk", label: "alertDisk", sub: "alertDiskSub", choice: { key: "diskPct", label: "alertDiskPct", options: DISK_PCTS, text: pctText } },
    { id: "memory", icon: "memory", label: "alertMemory", sub: "alertMemorySub" },
    { id: "temp", icon: "sensors", label: "alertTemp", sub: "alertTempSub", choice: { key: "gpuTemp", label: "alertGpuTemp", options: GPU_TEMPS, text: (v) => `${v} °C` } },
    { id: "health", icon: "heart", label: "alertHealth", sub: "alertHealthSub" },
    { id: "hog", icon: "cpu", label: "alertHog", sub: "alertHogSub", choice: { key: "hogPct", label: "alertHogPct", options: HOG_PCTS, text: pctText } },
  ];
  // Desktop mini gauge: this window owns the settings, Rust shows / places the gauge window (hud.rs).
  $effect(() => {
    invoke("set_hud", { config: $state.snapshot(settings.hud) }).catch(() => {});
  });
  // The same short names the gauge shows (the long tile names didn't fit the narrow popup).
  const hudLabel = (id: HudItem): string =>
    id === "net"
      ? tr("hudNet")
      : id === "disk"
        ? tr("disk")
        : id === "ping"
          ? tr("ping")
          : id === "battery"
            ? tr("battery")
            : id === "clock"
              ? tr("hudClock")
              : id.toUpperCase();
  const HUD_OPACITY = [0.5, 0.6, 0.7, 0.8, 0.9, 1];
  function setHud(change: Partial<typeof settings.hud>) {
    settings.hud = { ...settings.hud, ...change };
    settings.save();
  }
  // At least one number stays on the gauge; a new one goes to the end (Sıra moves it).
  const toggleHud = (id: HudItem) => setHud({ items: toggleHudItem(settings.hud.items, id) });
  const toggleRing = (id: HudItem) => setHud({ rings: toggleHudItem(settings.hud.rings, id) });
  const moveHud = (id: HudItem, dir: -1 | 1) => setHud({ items: moveHudItem(settings.hud.items, id, dir) });
  const hudRows = $derived(settings.hud.items.filter((k) => k !== "fps"));

  // A longer chart window needs the older samples the backend kept; a shorter one is cut on the next sample.
  let lastHistorySecs = settings.historySecs;
  $effect(() => {
    const secs = settings.historySecs;
    if (secs === lastHistorySecs) return;
    lastHistorySecs = secs;
    untrack(() => store.loadHistory(true).catch(() => {}));
  });

  $effect(() => {
    invoke("set_ping_continuous", { on: settings.pingContinuous });
  });

  // Ctrl+Alt+P. `false` back from Rust = another app already owns the combination.
  let hotkeyOk = $state(true);
  $effect(() => {
    invoke<boolean>("set_hotkey_enabled", { enabled: settings.hotkey })
      .then((registered) => (hotkeyOk = registered || !settings.hotkey))
      .catch(() => (hotkeyOk = false));
  });

  /** The latency targets only matter while the latency module is on. */
  // The latency targets card: the latency tile is on in either view.
  const pingOn = $derived(
    [...settings.tileSets.classic, ...settings.tileSets.advanced].some((t) => t.id === "ping" && t.visible),
  );
  /** Settings > Modules: which view's set is being edited; opens on the view in use. */
  let modTab = $state<ViewMode>("classic");
  /** The modules Settings lists, in order (the move buttons step over the rest). */
  const listed = $derived(settings.tileSets[modTab].filter((t) => !unlisted(t.id)).map((t) => t.id));
  $effect(() => {
    if (view === "settings") untrack(() => (modTab = settings.advanced ? "advanced" : "classic"));
  });
  let pingInput = $state("");
  /** Module whose "Customize" panel is open in Settings (one at a time). */
  let openDetail = $state<TileId | null>(null);
  /** The tooltip of a row's chip in Customize: why it can't be measured, why the card leaves it out although it is on
   *  (the header badge or another row shows it, tiledetail.ts `rowChip`), or when a row that comes and goes shows. */
  function rowChipTip(tile: TileId, row: string, state: RowChip): string {
    const why = caps.why(tile, row);
    if (why) return tr(why);
    if (state === "badge") return tr("rowInBadgeTip");
    if (state === "covered") {
      const by = coveredBy(tile, row);
      const key = DETAIL[tile]?.rows.find(([r]) => r === by)?.[1];
      return tr("rowCoveredTip").replace("{n}", key ? tr(key) : "");
    }
    const hint = DETAIL[tile]?.rowTips?.[row];
    return hint ? tr(hint) : "";
  }
  function addTarget() {
    const t = pingInput.trim().toLowerCase();
    if (!t || !/^[a-z0-9.-]+$/.test(t) || settings.pingTargets.includes(t) || settings.pingTargets.length >= 6) return;
    settings.pingTargets = [...settings.pingTargets, t];
    settings.save();
    pingInput = "";
  }
  function removeTarget(t: string) {
    settings.pingTargets = settings.pingTargets.filter((x) => x !== t);
    settings.save();
  }
  /** "Reset to Defaults": asked in its row; every effect on this page follows the settings by itself. */
  let resetAsk = $state<"ask" | "done" | null>(null);
  $effect(() => {
    if (view !== "settings" || settingsPage !== "general") untrack(() => (resetAsk = null));
  });
  function resetSettings() {
    settings.reset();
    resetAsk = "done";
  }

  function resetTargets() {
    settings.pingTargets = [...DEFAULT_PING_TARGETS];
    settings.save();
  }

  // A size the user dragged to is remembered, separately for classic and advanced (pinned or not).
  let sizeTimer: ReturnType<typeof setTimeout> | undefined;
  function saveUserSize() {
    // The update screen's size is its own (it hugs its content); the size kept for the mode comes back after it.
    if (view === "update") return;
    settings.sizes[adv ? "advanced" : "classic"] = { w: window.innerWidth, h: window.innerHeight };
    pinnedFitted = false;
    settings.save();
  }
  function onResize() {
    refreshSizes();
    if (!userResizing) return;
    resizedByUser = true;
    clearTimeout(sizeTimer);
    sizeTimer = setTimeout(saveUserSize, 400);
  }

  // The backend gets both boxes: the periodic background check only runs with "Check for Updates Automatically" on, and the
  // automatic install needs that check as well (lib.rs `automatic_install`).
  $effect(() => {
    invoke("set_auto_update", { enabled: settings.autoUpdate });
  });
  $effect(() => {
    invoke("set_auto_check", { enabled: settings.autoCheck });
  });

  /** The check is often instant; keep the spinner for a moment so the click visibly does something. */
  const MIN_CHECK_MS = 1200;
  async function checkNow() {
    if (checkBusy) return;
    checkBusy = true;
    updateState = "checking";
    const started = performance.now();
    let next: CheckState = "failed";
    try {
      const r = await invoke<string>("check_update_now");
      // "up_to_date", "dev" or "offer:<version>" (then the offer itself is read: the button below opens its screen)
      next = r === "dev" ? "dev" : "ok";
      if (r.startsWith("offer:")) await update.refresh();
    } catch {
      next = "failed";
    }
    const left = MIN_CHECK_MS - (performance.now() - started);
    if (left > 0) await new Promise((done) => setTimeout(done, left));
    updateState = next;
    checkBusy = false;
  }

  const updateText = $derived(
    {
      idle: "",
      checking: tr("checking"),
      ok: "✓  " + tr("upToDate").replace("{v}", version),
      failed: "✕  " + tr("checkFailed"),
      dev: tr("devBuild"),
    }[updateState],
  );

  $effect(() => {
    const mode = adv ? "advanced" : "classic";
    const s = settings.sizes[mode] != null;
    const pinned = settings.pinned;
    const width = popupW; // re-run when the popup should become wider/narrower
    untrack(() => {
      invoke("set_custom_size", { custom: s })
        .then(() => {
          invoke("set_popup_width", { width });
          const size = settings.sizes[mode];
          if (size) invoke("resize_popup", { width: size.w, height: size.h });
          else if (pinned) {
            // Pinned without a remembered size: keep hugging the content if it already does, else the default size.
            const need = pinnedFitted ? measureNeed() : null;
            invoke("resize_popup", { width, height: need ?? 744 });
            if (pinnedFitted) setTimeout(fit, 350);
          } else fit();
        })
        .catch(() => {});
    });
  });

  $effect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.lang = settings.lang;
  });
  // Neumorphic or glass: the attribute app.css / glass.css key on (neumorphic has none).
  $effect(() => {
    applyStyle(settings.style);
  });
  // The mini gauge is its own window: switching the theme, the style or the language here must reach it right away.
  $effect(() => {
    emitTo("hud", "hud-look", { theme: settings.theme, lang: settings.lang, style: settings.style }).catch(() => {});
  });

  // The tray's right-click menu is built by Rust before the UI exists; keep its language in step.
  $effect(() => {
    invoke("set_language", { lang: settings.lang });
  });

  onMount(() => {
    noBrowserMenu();
    mouseBack();
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    systemDark = mq.matches;
    const onMq = (e: MediaQueryListEvent) => (systemDark = e.matches);
    mq.addEventListener("change", onMq);

    store.start();
    const onShow = () => {
      if (document.visibilityState === "visible") store.loadPing().catch(() => {});
    };
    document.addEventListener("visibilitychange", onShow);
    window.addEventListener("focus", onShow);
    getVersion()
      .then((v) => {
        version = v;
        // Started by an update: the new version says so (a Windows notification; the backend ignores this on any other start).
        invoke("announce_update", { title: tr("updateInstalledTitle"), body: tr("updateInstalledToast").replace("{v}", v) }).catch(() => {});
      })
      .catch(() => {});
    if (settings.firstRun) {
      // A fresh install starts at login (Settings turns it off; it is never switched on again after that).
      settings.firstRun = false;
      settings.save();
      setAutostart(true);
    } else {
      invoke<boolean>("autostart_get")
        .then((v) => (autostart = v))
        .catch(() => {});
    }
    const unlisten = listen("open-settings", () => (view = "settings"));
    // The tray menu's "Why Is It Slow?"
    const unDiagnose = listen("open-diagnose", () => {
      if (view === "diagnose" && diag.phase !== "running") diag.start();
      view = "diagnose";
    });
    invoke<Notice | null>("get_notice")
      .then((n) => (notice = n))
      .catch(() => {});
    setTimeout(refreshSizes, 500);
    const unNotice = listen<Notice>("notice", (e) => (notice = e.payload));
    // The update on offer and how it is going (offer, download progress, errors): the store follows the backend's events.
    const stopUpdate = update.start();
    // The tray menu's "Update · vX": the popup opens on the update screen.
    const unOpenUpdate = listen("open-update", () => {
      if (update.offer) view = "update";
    });
    // The tray menu's Theme entry: this window owns the settings, so it records the choice (the effects below then put it
    // on the page, on the mini gauge and, through the saved settings, on the menu itself).
    const unTheme = listen<string>("theme-chosen", (e) => {
      const mode = THEME_MODES.find((t) => t === e.payload);
      if (!mode || settings.theme === mode) return;
      settings.theme = mode;
      settings.save();
    });
    // The tray menu (or Alt+F4 on the gauge) switched the mini gauge on / off.
    const unHud = listen<boolean>("hud-toggled", (e) => {
      if (settings.hud.on !== e.payload) setHud({ on: e.payload });
    });
    // A click on the gauge made it small or opened it.
    const unHudSmall = listen<boolean>("hud-compact", (e) => {
      if (settings.hud.compact !== e.payload) setHud({ compact: e.payload });
    });
    // Files dropped on the window from Explorer: who is using them? Not over the update screen, which may be at work.
    const here = { target: { kind: "WebviewWindow", label: "main" } } as const; // not over the gauge or the tray menu
    const drops = [
      listen("tauri://drag-enter", () => (dropping = view !== "update"), here),
      listen("tauri://drag-leave", () => (dropping = false), here),
      listen<{ paths: string[] }>("tauri://drag-drop", (e) => {
        dropping = false;
        if (view === "update" || !e.payload.paths.length) return;
        droppedFiles = [...e.payload.paths];
        appsTab = "files";
        view = "apps";
      }, here),
    ];
    // Every visit starts on the main view (not wherever it was left) with a fresh layout measurement.
    const unResizeEnd = listen("resize-ended", () => endResize());
    const unShown = listen("popup-shown", () => {
      view = diag.resume() ? "diagnose" : "main";
      settingsPage = FIRST_PAGE;
      shownCount++;
      settleAfterShow();
      (document.activeElement as HTMLElement | null)?.blur?.();
      store.loadPing().catch(() => {});
      // The backend kept the charts going while the popup was closed.
      store.loadHistory().catch(() => {});
      setTimeout(refreshSizes, 300);
    });
    return () => {
      mq.removeEventListener("change", onMq);
      document.removeEventListener("visibilitychange", onShow);
      window.removeEventListener("focus", onShow);
      unlisten.then((f) => f());
      for (const d of drops) d.then((f) => f());
      unDiagnose.then((f) => f());
      unShown.then((f) => f());
      unResizeEnd.then((f) => f());
      unNotice.then((f) => f());
      stopUpdate();
      unOpenUpdate.then((f) => f());
      unHud.then((f) => f());
      unHudSmall.then((f) => f());
      unTheme.then((f) => f());
    };
  });

  function openView(page: "battery" | "data" | "apps") {
    if (page === "apps") {
      appsTab = "apps";
      droppedFiles = null;
    }
    view = page;
  }
  function onKey(e: KeyboardEvent) {
    // Ctrl+, = Settings, Ctrl+Q = Exit (the tray menu's Exit: the same clean exit, so the settings are flushed).
    const shortcut = popupShortcut(e);
    if (shortcut) {
      e.preventDefault();
      if (e.repeat) return;
      if (shortcut === "quit") invoke("quit_app");
      else if (shortcut === "settings") {
        if (view === "update") leaveUpdate();
        view = "settings";
      } else if (shortcut === "history") {
        if (view === "update") leaveUpdate();
        view = "history";
      } else if (view === "apps") appsView?.focusSearch();
      else {
        if (view === "update") leaveUpdate();
        openView("apps");
      }
      return;
    }
    if (e.key !== "Escape") return;
    if (view === "update") leaveUpdate();
    else if (view !== "main") view = "main";
    else if (!settings.pinned) invoke("hide_popup");
  }

  async function setAutostart(on: boolean) {
    try {
      autostart = await invoke<boolean>("autostart_set", { enabled: on });
    } catch {
      autostart = await invoke<boolean>("autostart_get").catch(() => false);
    }
  }

  const tileKey: Record<TileId, Key> = {
    cpu: "cpu",
    memory: "memory",
    network: "network",
    disk: "disk",
    gpu: "gpu",
    npu: "npu",
    battery: "battery",
    ping: "ping",
    processes: "processes",
    wifi: "wifi",
    system: "system",
  };

  // ---- a tile's right-click menu (tilemenu.ts): copy what it shows, hide it, or go to Settings > Modules
  let tileMenu = $state<{ id: TileId; x: number; y: number; el: HTMLElement } | null>(null);
  let modulesEl = $state<HTMLElement>();
  function openTileMenu(e: MouseEvent, id: TileId) {
    if (e.defaultPrevented) return; // a process row opened its own menu (Open File Location / End Task)
    e.preventDefault();
    tileMenu = { id, x: e.clientX, y: e.clientY, el: e.currentTarget as HTMLElement };
  }
  async function copyText(text: string): Promise<boolean> {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // no clipboard permission in this webview: the old way still works inside a user action
      const area = document.createElement("textarea");
      area.value = text;
      area.style.cssText = "position:fixed;left:-9999px;top:0;opacity:0";
      document.body.appendChild(area);
      area.select();
      const ok = document.execCommand("copy");
      area.remove();
      return ok;
    }
  }
  async function tileAction(action: TileAction) {
    const menu = tileMenu;
    if (!menu) return;
    if (action === "copy") {
      // the unselected disk / GPU / sort tabs and "Add chart" are controls, not readings; the selected tab says what is shown
      const skip = [...menu.el.querySelectorAll<HTMLElement>(".seg button:not(.on), [data-nocopy]")].map((b) => b.innerText);
      const ok = await copyText(tileCopyText(menu.el.innerText, skip));
      return ok ? { msg: tr("tileCopied") } : { msg: tr("tileCopyFailed"), bad: true };
    }
    if (action === "hide") {
      settings.toggle(settings.advanced ? "advanced" : "classic", menu.id);
      return;
    }
    settingsPage = "modules";
    view = "settings";
    await tick();
    modulesEl?.scrollIntoView({ block: "start" });
  }

  /** Switching views (main, Settings, battery history, update): the new one comes in with a short fade and a small
   *  slide. No outro: the old view goes at once, so there is never a second header / main on the page (the
   *  fit-to-content code measures them). Instant with reduced motion. */
  const viewIn = () => ({ duration: ms(160) });
  const viewSlide = () => ({ y: 8, duration: ms(200), easing: cubicOut });

  function toggleTheme() {
    settings.theme = theme === "dark" ? "light" : "dark";
    settings.save();
  }
  const themeKey: Record<ThemeMode, Key> = { system: "themeSystem", dark: "themeDark", light: "themeLight" };
  /** System, Dark, Light: the same order in every app of the family (prefs.ts). */
  const themes: [ThemeMode, Key][] = THEME_MODES.map((id) => [id, themeKey[id]]);
  const styleKey: Record<StyleMode, Key> = { neumorphic: "styleNeumorphic", glass: "styleGlass" };
  const trayIconKey: Record<TrayIcon, Key> = {
    logo: "trayLogo",
    cpu: "sortCpu",
    gpu: "sortGpu",
    ram: "ram",
    cputemp: "trayCpuTemp",
    gputemp: "trayGpuTemp",
  };
  /** Intel's limit reasons are switched off on this PC (levelzero.rs: Level Zero crashed PulseTray once). */
  const gpuLimitOff = $derived(!!m?.gpus?.some((g) => g.sensors.limitSource === "off"));
  /** A temperature chosen for the tray that this PC doesn't measure (the icon shows the logo then). */
  const trayNoTemp = $derived(
    !!m &&
      ((settings.trayIcon === "cputemp" && m.cpuTempC == null) ||
        (settings.trayIcon === "gputemp" && primaryGpu(m.gpus)?.sensors.tempC == null)),
  );
  const historyKey: Record<number, Key> = { 180: "hist3m", 900: "hist15m", 3600: "hist1h" };
</script>

<svelte:window onkeydown={onKey} onresize={onResize} />

<!-- One tile, used by the main view and by the live preview in Settings > Modules > Customize. -->
{#snippet tileOf(id: TileId, mm: NonNullable<typeof m>, advMode: boolean, extra: number, onHistory: (page: "battery" | "data" | "apps") => void)}
  {#if id === "cpu"}
    <CpuTile m={mm} adv={advMode} span={1} />
  {:else if id === "memory"}
    <MemoryTile m={mm} adv={advMode} span={1} />
  {:else if id === "network"}
    <NetworkTile m={mm} adv={advMode} span={1} onHistory={() => onHistory("data")} />
  {:else if id === "disk"}
    <DiskTile m={mm} adv={advMode} span={1} />
  {:else if id === "gpu"}
    <GpuTile m={mm} adv={advMode} span={1} />
  {:else if id === "npu"}
    <NpuTile m={mm} adv={advMode} span={1} />
  {:else if id === "battery"}
    <BatteryTile m={mm} adv={advMode} span={1} onHistory={() => onHistory("battery")} />
  {:else if id === "ping"}
    <PingTile m={mm} adv={advMode} span={1} />
  {:else if id === "processes"}
    <ProcessesTile m={mm} adv={advMode} span={1} {extra} onAll={() => onHistory("apps")} />
  {:else if id === "wifi"}
    <WifiTile m={mm} adv={advMode} span={1} />
  {:else if id === "system"}
    <SystemTile m={mm} adv={advMode} span={1} />
  {/if}
{/snippet}

<!-- Generous grab zones: the visible card is inset from the window edge by a transparent margin. -->
{#each edges as edge (edge.dir)}
  <div class="grip {edge.cls}" role="presentation" onmousedown={startResize(edge.dir)}></div>
{/each}

<div class="shell" class:pinned={settings.pinned}>
  {#if dropping}
    <div class="drop" transition:fade={{ duration: ms(120) }}><p><Icon name="search" size={18} />{tr("fuDrop")}</p></div>
  {/if}
  {#if settings.pinned}
    <!-- Square right corners + grip marks say "this edge can be dragged". -->
    <svg class="mark ne" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
      <path d="M2 1h9M5 4h6M8 7h3" />
    </svg>
    <svg class="mark se" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
      <path d="M2 11h9M5 8h6M8 5h3" />
    </svg>
  {/if}
  {#if view === "main"}
    <!-- Only a pinned popup can be moved (`startMove`): on an unpinned one a press on the title started a drag, the drag
         shuffled the focus and the popup closed (as "clicked elsewhere"). -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <header class="top" onmousedown={startMove} in:fade={viewIn()}>
      <div class="brand">
        <span class="dot"></span>
        <h1>PulseTray</h1>
      </div>
      <div class="adv-toggle">
        <span>{tr("advancedShort")}</span>
        <button
          class="switch"
          class:on={settings.advanced}
          role="switch"
          aria-checked={settings.advanced}
          aria-label={tr("advancedMode")}
          use:tip={tr("advancedHint")}
          onclick={() => {
            settings.advanced = !settings.advanced;
            settings.save();
          }}><i></i></button
        >
      </div>
      {#if showFit}
        <button class="icon-btn" use:tip={tr("fitContent")} aria-label={tr("fitContent")} onclick={fitContent}>
          <Icon name="fit" />
        </button>
      {/if}
      <button
        class="icon-btn"
        class:pinned={settings.pinned}
        use:tip={tr("pin")}
        aria-label={tr("pin")}
        aria-pressed={settings.pinned}
        onclick={() => {
          settings.pinned = !settings.pinned;
          // Pinning keeps the current size: it is "fitted" if the user hasn't dragged it to a size of their own.
          if (settings.pinned) pinnedFitted = settings.sizes[adv ? "advanced" : "classic"] == null;
          settings.save();
        }}
      >
        <Icon name="pin" />
      </button>
      <button class="icon-btn" use:tip={tr("histTip")} aria-label={tr("histTitle")} onclick={() => (view = "history")}>
        <Icon name="history" />
      </button>
      <button class="icon-btn" use:tip={tr("diagnoseTip")} aria-label={tr("diagnose")} onclick={() => (view = "diagnose")}>
        <Icon name="diagnose" />
      </button>
      <!-- A quick switch for the theme, in Advanced only (Classic keeps its header short). It flips what is on screen
           now; the "System" choice and the style are in Settings, Appearance. -->
      {#if adv}
        <button
          class="icon-btn look"
          use:tip={theme === "dark" ? tr("themeToLight") : tr("themeToDark")}
          aria-label={theme === "dark" ? tr("themeToLight") : tr("themeToDark")}
          onclick={toggleTheme}
        >
          <Icon name={theme === "dark" ? "sun" : "moon"} />
        </button>
      {/if}
      <button class="icon-btn" use:tip={tr("settings")} aria-label={tr("settings")} onclick={() => (view = "settings")}>
        <Icon name="gear" />
      </button>
    </header>

    {#if update.offer}
      <!-- Opens the update screen (version, notes, the Update button); nothing is installed by this click. -->
      <div class="notice upd" in:fade|global={viewIn()}>
        <button class="ntext" use:tip={tr("updateTip")} onclick={() => (view = "update")}>
          ↑&nbsp;&nbsp;{tr("menuUpdate").replace("{v}", update.offer.version)}
        </button>
      </div>
    {/if}
    {#if noticeShown && notice}
      <div class="notice" class:warn={notice.level === "warn"} in:fade|global={viewIn()}>
        <button class="ntext" disabled={!notice.url} onclick={() => notice && notice.url && invoke("open_site", { url: notice.url })}>
          {notice.text}{#if notice.url}&nbsp;↗{/if}
        </button>
        <button class="nclose" aria-label={tr("dismissNotice")} use:tip={tr("dismissNotice")} onclick={dismissNotice}>✕</button>
      </div>
    {/if}

    <main bind:clientWidth={mainW} in:fly={viewSlide()}>
      {#if !m}
        <p class="empty">{tr("waiting")}</p>
      {:else if visibleTiles.length === 0}
        <p class="empty">{tr("noTiles")}</p>
      {:else}
        <div class="masonry" style="--cols:{cols}" bind:this={masonryEl}>
          {#each columns as col, ci (ci)}
            <div class="col">
              {#each col as id (id)}
                <div data-tile={id} role="presentation" oncontextmenu={(e) => openTileMenu(e, id)}>
                  {@render tileOf(id, m, adv, procExtra, openView)}
                </div>
              {/each}
            </div>
          {/each}
        </div>
      {/if}
    </main>
  {:else if view === "update"}
    <header class="top" in:fade={viewIn()}>
      <button class="icon-btn" use:tip={tr("back")} aria-label={tr("back")} data-back onclick={leaveUpdate}>
        <Icon name="back" />
      </button>
      <h1 class="grow">{tr("updateTitle")}</h1>
    </header>
    <main class="settings" in:fly={viewSlide()}>
      <div bind:this={updEl}>
        <UpdateView current={version} onLater={laterUpdate} onBack={leaveUpdate} />
      </div>
    </main>
  {:else if view === "battery"}
    <header class="top" in:fade={viewIn()}>
      <button class="icon-btn" use:tip={tr("back")} aria-label={tr("back")} data-back onclick={() => (view = "main")}>
        <Icon name="back" />
      </button>
      <h1 class="grow">{tr("batHistory")}</h1>
    </header>
    <main class="settings" in:fly={viewSlide()}>
      <BatteryHistory />
    </main>
  {:else if view === "diagnose"}
    <header class="top" in:fade={viewIn()}>
      <button class="icon-btn" use:tip={tr("back")} aria-label={tr("back")} data-back onclick={() => (view = "main")}>
        <Icon name="back" />
      </button>
      <h1 class="grow">{tr("diagnose")}</h1>
    </header>
    <main class="settings" in:fly={viewSlide()}>
      <DiagnoseView {version} copy={copyText} />
    </main>
  {:else if view === "history"}
    <header class="top" in:fade={viewIn()}>
      <button class="icon-btn" use:tip={tr("back")} aria-label={tr("back")} data-back onclick={() => (view = "main")}>
        <Icon name="back" />
      </button>
      <h1 class="grow">{tr("histTitle")}</h1>
    </header>
    <main class="settings" in:fly={viewSlide()}>
      <HistoryView />
    </main>
  {:else if view === "apps"}
    <header class="top" in:fade={viewIn()}>
      <button class="icon-btn" use:tip={tr("back")} aria-label={tr("back")} data-back onclick={() => (view = "main")}>
        <Icon name="back" />
      </button>
      <h1 class="grow">{tr("appsAll")}</h1>
    </header>
    <main class="settings" in:fly={viewSlide()}>
      <AppsView {m} bind:this={appsView} bind:tab={appsTab} dropped={droppedFiles} />
    </main>
  {:else if view === "data"}
    <header class="top" in:fade={viewIn()}>
      <button class="icon-btn" use:tip={tr("back")} aria-label={tr("back")} data-back onclick={() => (view = "main")}>
        <Icon name="back" />
      </button>
      <h1 class="grow">{tr("dataUsage")}</h1>
    </header>
    <main class="settings" in:fly={viewSlide()}>
      <DataUsage />
    </main>
  {:else}
    <header class="top" in:fade={viewIn()}>
      <button class="icon-btn" use:tip={tr("back")} aria-label={tr("back")} data-back onclick={() => (view = "main")}>
        <Icon name="back" />
      </button>
      <h1 class="grow">{tr("settings")}</h1>
    </header>

    <!-- The family's Settings layout (after Lumina 1.3): pages in a sidebar, on each page groups of rows (icon, title,
         one line of description, the control on the right). settingspages.ts lists the pages. -->
    <div class="sbody" bind:clientWidth={settingsW} in:fly={viewSlide()}>
      <SettingsNav page={settingsPage} compact={compactNav} {version} onselect={openPage} />
      <main class="settings spane" bind:this={paneEl} aria-label={tr(pageDef(settingsPage).label)}>
        {#if settingsPage === "general"}
          <div class="spage">
            <h2 class="ptitle">{tr("general")}</h2>
            <SettingGroup>
              <SettingRow icon="globe" title={tr("language")} desc={tr("languageDesc")}>
                <div class="seg wrap" role="group" aria-label={tr("language")}>
                  {#each LANG_PREFS as id (id)}
                    <button
                      class:on={settings.langPref === id}
                      aria-pressed={settings.langPref === id}
                      onclick={() => {
                        if (settings.langPref === id) return;
                        settings.langPref = id;
                        settings.save();
                      }}>{langChoiceLabel(id, tr("langAuto"), SYSTEM_LANG)}</button
                    >
                  {/each}
                </div>
              </SettingRow>
              <SettingRow icon="power" title={tr("autostart")} desc={tr("autostartDesc")}>
                <button
                  class="switch"
                  class:on={autostart}
                  role="switch"
                  aria-checked={autostart}
                  aria-label={tr("autostart")}
                  onclick={() => setAutostart(!autostart)}><i></i></button
                >
              </SettingRow>
              <SettingRow icon="keyboard" title={tr("hotkey")} keys={["Ctrl", "Alt", "P"]} desc={tr("hotkeyDesc")} tip={tr("hotkeyTip")}>
                <button
                  class="switch"
                  class:on={settings.hotkey}
                  role="switch"
                  aria-checked={settings.hotkey}
                  aria-label={tr("hotkey")}
                  onclick={() => {
                    settings.hotkey = !settings.hotkey;
                    settings.save();
                  }}><i></i></button
                >
                {#snippet body()}
                  {#if settings.hotkey && !hotkeyOk}<p class="sub warnline">{tr("hotkeyBusy")}</p>{/if}
                {/snippet}
              </SettingRow>
            </SettingGroup>

            <SettingGroup caption={tr("measuring")}>
              <SettingRow icon="disk" title={tr("diskMonitor")} desc={tr("diskMonitorHint")}>
                <button
                  class="switch"
                  class:on={settings.diskMonitor}
                  role="switch"
                  aria-checked={settings.diskMonitor}
                  aria-label={tr("diskMonitor")}
                  onclick={() => {
                    settings.diskMonitor = !settings.diskMonitor;
                    settings.save();
                  }}><i></i></button
                >
              </SettingRow>
              <SettingRow bind:el={sensorsEl} icon="sensors" title={tr("lhm")} desc={tr("lhmDesc")} tip={tr("lhmHint")}>
                <button
                  class="switch"
                  class:on={settings.lhm || (lhmAsk !== null && lhmAsk !== "remove")}
                  role="switch"
                  aria-checked={settings.lhm}
                  aria-label={tr("lhm")}
                  disabled={lhmBusy}
                  onclick={toggleLhm}><i></i></button
                >
                {#snippet body()}
                  <!-- Nothing is downloaded, installed or removed before this is answered (the app's own question, no
                       Windows message box); Windows' own administrator prompt comes only after the yes. -->
                  {#if lhmAsk}
                    {@const remove = lhmAsk === "remove"}
                    {@const title = { install: "lhmInstallTitle", migrate: "lhmMigrateTitle", repair: "lhmRepairTitle", update: "lhmUpdateTitle", remove: "lhmRemoveTitle" } as const}
                    {@const text = { install: "lhmInstallText", migrate: "lhmMigrateText", repair: "lhmRepairText", update: "lhmUpdateText", remove: "lhmRemoveText" } as const}
                    {@const yes = { install: "lhmInstallYes", migrate: "lhmMigrate", repair: "lhmRepair", update: "lhmUpdate", remove: "lhmRemoveYes" } as const}
                    <div class="ask" role="alertdialog" aria-labelledby="lhm-ask-title" aria-describedby="lhm-ask-text">
                      <b id="lhm-ask-title">{tr(title[lhmAsk])}</b>
                      <p class="sub" id="lhm-ask-text">{tr(lhmAsk === "update" && lhmLine?.key === "lhmGpuAwake" ? "lhmAwakeText" : text[lhmAsk])}</p>
                      {#if lhmAsk === "install"}<p class="sub">{tr("lhmInstallNote").replace("{n}", String(settings.lhmPort))}</p>{/if}
                      {#if lhmBusy}<p class="sub working">{tr(remove ? "lhmRemoving" : "lhmInstalling")}</p>{/if}
                      <div class="ask-btns">
                        <button class="small-btn" disabled={lhmBusy} onclick={cancelLhm}>{tr(remove ? "lhmKeep" : "lhmCancel")}</button>
                        <button class="small-btn go" disabled={lhmBusy} onclick={confirmLhm}>{tr(yes[lhmAsk])}</button>
                      </div>
                    </div>
                  {/if}
                  {#if lhmMsg}<p class="sub" class:warnline={lhmMsg.bad}>{lhmMsg.text}</p>{/if}
                  {#if lhmLine}
                    {@const act = { install: "lhmInstallBtn", migrate: "lhmMigrate", repair: "lhmRepair", update: "lhmUpdate" } as const}
                    <div class="row lhm-line">
                      <span class="sub grow" class:warnline={lhmLine.bad}>{tr(lhmLine.key)}</span>
                      {#if lhmLine.action}
                        {@const action = lhmLine.action}
                        <button class="small-btn" disabled={lhmBusy} onclick={() => lhmAction(action)}>{tr(act[action])}</button>
                      {/if}
                    </div>
                  {/if}
                  {#if settings.lhm}
                    <div class="row choice">
                      <span class="sub">{tr("lhmPort")}</span>
                      <input
                        class="port"
                        inputmode="numeric"
                        maxlength="5"
                        spellcheck="false"
                        aria-label={tr("lhmPort")}
                        value={settings.lhmPort}
                        onchange={setLhmPort}
                      />
                    </div>
                  {/if}
                {/snippet}
              </SettingRow>
              <SettingRow icon="history" title={tr("histKeep")} desc={tr("histKeepDesc")}>
                <button
                  class="switch"
                  class:on={settings.keepHistory}
                  role="switch"
                  aria-checked={settings.keepHistory}
                  aria-label={tr("histKeep")}
                  onclick={() => {
                    settings.keepHistory = !settings.keepHistory;
                    settings.save();
                  }}><i></i></button
                >
                {#snippet body()}
                  <div class="row choice">
                    <button class="small-btn" class:sure={histAsk === "sure"} disabled={histAsk === "done"} onclick={clearHistory}
                      >{tr(histAsk === "sure" ? "histClearSure" : histAsk === "done" ? "histCleared" : "histClear")}</button
                    >
                  </div>
                {/snippet}
              </SettingRow>
              <SettingRow icon="folder" title={tr("csvLog")} desc={tr("csvLogDesc")} tip={tr("csvLogTip")}>
                <button
                  class="switch"
                  class:on={settings.csvLog}
                  role="switch"
                  aria-checked={settings.csvLog}
                  aria-label={tr("csvLog")}
                  onclick={() => {
                    settings.csvLog = !settings.csvLog;
                    settings.save();
                  }}><i></i></button
                >
                {#snippet body()}
                  {#if settings.csvLog}
                    <div class="row choice">
                      <span class="sub">{tr("csvEvery")}</span>
                      <div class="seg" role="group" aria-label={tr("csvEvery")}>
                        {#each CSV_EVERY as secs (secs)}
                          <button
                            class:on={settings.csvEvery === secs}
                            aria-pressed={settings.csvEvery === secs}
                            onclick={() => {
                              settings.csvEvery = secs;
                              settings.save();
                            }}>{secs} {tr("secShort")}</button
                          >
                        {/each}
                      </div>
                      <button class="small-btn" onclick={() => invoke("open_csv_folder").catch(() => {})}>{tr("csvOpen")}</button>
                    </div>
                  {/if}
                {/snippet}
              </SettingRow>
            </SettingGroup>
            <SettingGroup>
              <SettingRow icon="undo" title={tr("groupReset")} desc={tr("resetHint")}>
                {#if resetAsk !== "ask"}
                  <button class="small-btn" disabled={resetAsk === "done"} onclick={() => (resetAsk = "ask")}>{tr("resetSettings")}</button>
                {/if}
                {#snippet body()}
                  {#if resetAsk === "ask"}
                    <div class="ask" role="alertdialog" aria-labelledby="reset-ask-title">
                      <b id="reset-ask-title">{tr("resetAsk")}</b>
                      <div class="ask-btns">
                        <button class="small-btn" onclick={() => (resetAsk = null)}>{tr("cancel")}</button>
                        <button class="small-btn sure" onclick={resetSettings}>{tr("resetYes")}</button>
                      </div>
                    </div>
                  {:else if resetAsk === "done"}<p class="sub">✓&nbsp; {tr("reset_done")}</p>{/if}
                {/snippet}
              </SettingRow>
            </SettingGroup>
          </div>
        {:else if settingsPage === "appearance"}
          <div class="spage">
            <h2 class="ptitle">{tr("appearance")}</h2>
            <SettingGroup>
              <SettingRow icon="contrast" title={tr("theme")} desc={tr("themeDesc")}>
                <div class="seg wrap" role="group" aria-label={tr("theme")}>
                  {#each themes as [id, key] (id)}
                    <button
                      class:on={settings.theme === id}
                      aria-pressed={settings.theme === id}
                      onclick={() => {
                        if (settings.theme === id) return;
                        settings.theme = id;
                        settings.save();
                      }}>{tr(key)}</button
                    >
                  {/each}
                </div>
              </SettingRow>
              <SettingRow icon="layers" title={tr("style")} desc={tr("styleDesc")} tip={tr("styleTip")}>
                <div class="seg wrap" role="group" aria-label={tr("style")}>
                  {#each STYLE_MODES as id (id)}
                    <button
                      class:on={settings.style === id}
                      aria-pressed={settings.style === id}
                      onclick={() => {
                        if (settings.style === id) return;
                        settings.style = id;
                        settings.save();
                      }}>{tr(styleKey[id])}</button
                    >
                  {/each}
                </div>
              </SettingRow>
            </SettingGroup>
            <SettingGroup>
              <SettingRow icon="tray" title={tr("trayIcon")} desc={tr("trayIconTip")} tip={tr("trayIconMore")}>
                <div class="seg wrap" role="group" aria-label={tr("trayIcon")}>
                  {#each TRAY_ICONS as id (id)}
                    <button
                      class:on={settings.trayIcon === id}
                      aria-pressed={settings.trayIcon === id}
                      onclick={() => {
                        settings.trayIcon = id;
                        settings.save();
                      }}>{tr(trayIconKey[id])}</button
                    >
                  {/each}
                </div>
                {#snippet body()}
                  {#if trayNoTemp}<p class="sub warnline">{tr("trayNoTemp")}</p>{/if}
                {/snippet}
              </SettingRow>
              <SettingRow icon="history" title={tr("chartHistory")} desc={tr("chartHistoryDesc")} tip={tr("chartHistoryTip")}>
                <div class="seg wrap" role="group" aria-label={tr("chartHistory")}>
                  {#each HISTORY_CHOICES as secs (secs)}
                    <button
                      class:on={settings.historySecs === secs}
                      aria-pressed={settings.historySecs === secs}
                      onclick={() => {
                        settings.historySecs = secs;
                        settings.save();
                      }}>{tr(historyKey[secs])}</button
                    >
                  {/each}
                </div>
              </SettingRow>
            </SettingGroup>
          </div>
        {:else if settingsPage === "modules"}
          <div class="spage" bind:this={modulesEl}>
            <div class="phead">
              <h2 class="ptitle">{tr("modules")}</h2>
              <div class="seg" role="tablist" aria-label={tr("modules")}>
                {#each [["classic", "viewClassic"], ["advanced", "viewAdvanced"]] as [id, key] (id)}
                  <button
                    class:on={modTab === id}
                    role="tab"
                    aria-selected={modTab === id}
                    onclick={() => {
                      modTab = id as ViewMode;
                      openDetail = null;
                    }}>{tr(key as Key)}</button
                  >
                {/each}
              </div>
            </div>
            <p class="pdesc">{tr("modulesHint")}</p>
            <SettingGroup>
              {#each settings.tileSets[modTab] as tile, i (tile.id)}
                {#if !unlisted(tile.id)}
                {@const missingHw = absent(tile.id)}
                <SettingRow icon={tile.id} title={tr(tileKey[tile.id])} desc={missingHw ? tr(missingHw) : tile.id === "gpu" && gpuLimitOff ? tr("gpuLimitOff") : ""}>
                  {#if DETAIL[tile.id] && modTab === "advanced"}
                    <button
                      class="icon-btn sm"
                      class:pinned={openDetail === tile.id}
                      aria-expanded={openDetail === tile.id}
                      aria-label={tr("detailOpen")}
                      use:tip={tr("detailOpen")}
                      onclick={() => (openDetail = openDetail === tile.id ? null : tile.id)}
                    >
                      <Icon name="sliders" size={14} />
                    </button>
                  {/if}
                  <button
                    class="icon-btn sm"
                    aria-label={tr("moveEarlier")}
                    disabled={tile.id === listed[0]}
                    onclick={() => settings.move(modTab, i, -1, unlisted)}
                  >
                    <Icon name="up" size={14} />
                  </button>
                  <button
                    class="icon-btn sm"
                    aria-label={tr("moveLater")}
                    disabled={tile.id === listed[listed.length - 1]}
                    onclick={() => settings.move(modTab, i, 1, unlisted)}
                  >
                    <Icon name="down" size={14} />
                  </button>
                  <button
                    class="switch"
                    class:on={tile.visible}
                    role="switch"
                    aria-checked={tile.visible}
                    aria-label={tr(tileKey[tile.id])}
                    onclick={() => settings.toggle(modTab, tile.id)}><i></i></button
                  >
                </SettingRow>
                {#if openDetail === tile.id && DETAIL[tile.id] && modTab === "advanced"}
                  {@const def = DETAIL[tile.id]}
                  {@const lost = caps.gone(tile.id, tr)}
                  {@const rowStates = def.rows.map(([id]) => caps.rowChip(tile.id, id))}
                  <div class="detail">
                    <!-- The tile as it looks with the current choices, live, so nobody has to go back to the main view. -->
                    <div class="dprev">
                      <span class="dl">{tr("detailPreview")}</span>
                      <div class="dprev-card">
                        {#if m}
                          {@render tileOf(tile.id, m, true, 0, () => {})}
                        {:else}
                          <p class="empty">{tr("waiting")}</p>
                        {/if}
                      </div>
                    </div>
                    <div class="dopts">
                    <p class="sub">{tr("detailHint")}</p>
                    <span class="dl">{tr("detailRows")}</span>
                    <div class="chips">
                      {#each def.rows as [id, key] (id)}
                        {@const why = caps.why(tile.id, id)}
                        {@const state = caps.rowChip(tile.id, id)}
                        <!-- "elsewhere": on, but the card leaves it out because the badge (or another row) shows it -->
                        <button
                          class="chip"
                          class:on={!why && settings.shown(tile.id, id)}
                          class:off={why}
                          class:elsewhere={state === "badge" || state === "covered"}
                          aria-pressed={!why && settings.shown(tile.id, id)}
                          aria-disabled={!!why}
                          use:tip={rowChipTip(tile.id, id, state)}
                          onclick={() => !why && settings.toggleRow(tile.id, id)}
                          >{#if state === "badge"}<i class="where pill" aria-hidden="true"></i>{:else if state === "covered"}<i
                              class="where list"
                              aria-hidden="true"
                            ></i>{/if}{tr(key)}</button
                        >
                      {/each}
                    </div>
                    <!-- what the two marks mean, while a chip has one (the tooltips say more) -->
                    {#if rowStates.includes("badge")}
                      <p class="chipnote"><i class="where pill" aria-hidden="true"></i>{tr("rowInBadgeNote")}</p>
                    {/if}
                    {#if rowStates.includes("covered")}
                      <p class="chipnote"><i class="where list" aria-hidden="true"></i>{tr("rowCoveredNote")}</p>
                    {/if}
                    {#if def.badges}
                      <span class="dl">{tr("detailBadge")}</span>
                      <div class="chips" role="radiogroup" aria-label={tr("detailBadge")}>
                        {#each def.badges as [id, key] (id)}
                          {@const why = caps.why(tile.id, id)}
                          <button
                            class="chip"
                            class:on={caps.badge(tile.id) === id}
                            class:off={why}
                            role="radio"
                            aria-checked={caps.badge(tile.id) === id}
                            aria-disabled={!!why}
                            use:tip={why ? tr(why) : ""}
                            onclick={() => !why && settings.setBadge(tile.id, id)}>{tr(key)}</button
                          >
                        {/each}
                      </div>
                    {/if}
                    {#if def.charts}
                      <span class="dl">{tr("detailChart")}</span>
                      <div class="chips" role="group" aria-label={tr("detailChart")} use:tip={tr("detailChartHint")}>
                        {#each def.charts as [id, key] (id)}
                          {@const why = caps.why(tile.id, id)}
                          {#if id === "none"}
                            <button
                              class="chip"
                              class:on={caps.charts(tile.id).length === 0}
                              role="checkbox"
                              aria-checked={caps.charts(tile.id).length === 0}
                              onclick={() => caps.clearCharts(tile.id)}>{tr(key)}</button
                            >
                          {:else}
                            <button
                              class="chip"
                              class:on={caps.hasChart(tile.id, id)}
                              class:off={why}
                              role="checkbox"
                              aria-checked={caps.hasChart(tile.id, id)}
                              aria-disabled={!!why}
                              use:tip={why ? tr(why) : ""}
                              onclick={() => !why && caps.toggleChart(tile.id, id)}>{tr(key)}</button
                            >
                          {/if}
                        {/each}
                      </div>
                      {#if caps.charts(tile.id).length > 1}
                        {@const order = caps.charts(tile.id)}
                        <span class="dl">{tr("chartOrder")}</span>
                        <ol class="order">
                          {#each order as id, n (id)}
                            <li>
                              <span class="oname">{tr(def.charts.find(([o]) => o === id)?.[1] ?? "detailChart")}</span>
                              <button
                                class="icon-btn sm"
                                disabled={n === 0}
                                aria-label={tr("moveEarlier")}
                                use:tip={tr("moveEarlier")}
                                onclick={() => caps.moveChart(tile.id, id, -1)}><Icon name="up" size={12} /></button
                              >
                              <button
                                class="icon-btn sm"
                                disabled={n === order.length - 1}
                                aria-label={tr("moveLater")}
                                use:tip={tr("moveLater")}
                                onclick={() => caps.moveChart(tile.id, id, 1)}><Icon name="down" size={12} /></button
                              >
                            </li>
                          {/each}
                        </ol>
                      {/if}
                    {/if}
                    {#each def.picks ?? [] as p (p.id)}
                      <span class="dl">{tr(p.label)}</span>
                      <div class="chips" role="radiogroup" aria-label={tr(p.label)}>
                        {#each p.options as [id, key] (id)}
                          <button
                            class="chip"
                            class:on={settings.pickOf(tile.id, p.id) === id}
                            role="radio"
                            aria-checked={settings.pickOf(tile.id, p.id) === id}
                            use:tip={key === "lenAuto" ? tr("lenAutoTip") : ""}
                            onclick={() => settings.setPick(tile.id, p.id, id)}>{tr(key)}</button
                          >
                        {/each}
                      </div>
                    {/each}
                    {#if lost.length}
                      <div class="capnote">
                        <span>{tr("capNote")}</span>
                        {#each lost as g (g.why)}
                          <span><b>{g.labels.join(", ")}:</b> {tr(g.why)}</span>
                        {/each}
                      </div>
                    {/if}
                    <button class="small-btn wide" onclick={() => settings.resetDetail(tile.id)}>{tr("detailReset")}</button>
                    </div>
                  </div>
                {/if}
                {/if}
              {/each}
            </SettingGroup>

            {#if pingOn}
              <SettingGroup caption={tr("pingTargets")} desc={tr("pingHint")}>
                {#each settings.pingTargets as t (t)}
                  <SettingRow icon="ping" title={t === "gateway" ? tr("gateway") : t}>
                    <button class="icon-btn sm" aria-label={tr("removeTarget")} use:tip={tr("removeTarget")} onclick={() => removeTarget(t)}
                      ><Icon name="x" size={14} /></button
                    >
                  </SettingRow>
                {/each}
                {#if settings.pingTargets.length < 6}
                  <SettingRow icon="plus" title={tr("pingNewTarget")}>
                    <form
                      class="row add"
                      onsubmit={(e) => {
                        e.preventDefault();
                        addTarget();
                      }}
                    >
                      <input bind:value={pingInput} placeholder={tr("hostPlaceholder")} maxlength="60" spellcheck="false" />
                      <button class="small-btn" type="submit">{tr("addTarget")}</button>
                    </form>
                  </SettingRow>
                {/if}
              </SettingGroup>
              <button class="small-btn wide" onclick={resetTargets}>{tr("resetTargets")}</button>
            {/if}
          </div>
        {:else if settingsPage === "hud"}
          <div class="spage">
            <h2 class="ptitle">{tr("hudTitle")}</h2>
            <SettingGroup>
              <SettingRow icon="gauge" title={tr("hudOn")} desc={tr("hudOnDesc")} tip={tr("hudTip")}>
                <button
                  class="switch"
                  class:on={settings.hud.on}
                  role="switch"
                  aria-checked={settings.hud.on}
                  aria-label={tr("hudOn")}
                  onclick={() => setHud({ on: !settings.hud.on })}><i></i></button
                >
              </SettingRow>
            </SettingGroup>
            {#if settings.hud.on}
              <SettingGroup>
                <SettingRow icon="fit" title={tr("hudCompact")} desc={tr("hudCompactDesc")}>
                  <button
                    class="switch"
                    class:on={settings.hud.compact}
                    role="switch"
                    aria-checked={settings.hud.compact}
                    aria-label={tr("hudCompact")}
                    onclick={() => setHud({ compact: !settings.hud.compact })}><i></i></button
                  >
                </SettingRow>
                <SettingRow icon="gauge" title={tr("hudRings")} desc={tr("hudRingsDesc")}>
                  <div class="seg wrap" role="group" aria-label={tr("hudRings")}>
                    {#each HUD_RINGS as id (id)}
                      <button class:on={settings.hud.rings.includes(id)} aria-pressed={settings.hud.rings.includes(id)} onclick={() => toggleRing(id)}
                        >{hudLabel(id)}</button
                      >
                    {/each}
                  </div>
                </SettingRow>
              </SettingGroup>
              <SettingGroup>
                <SettingRow icon="sliders" title={tr("hudItems")} desc={tr("hudItemsDesc")}>
                  <div class="seg wrap" role="group" aria-label={tr("hudItems")}>
                    {#each HUD_ITEMS as id (id)}
                      <button class:on={settings.hud.items.includes(id)} aria-pressed={settings.hud.items.includes(id)} onclick={() => toggleHud(id)}
                        >{hudLabel(id)}</button
                      >
                    {/each}
                  </div>
                  {#snippet body()}
                    {#if settings.hud.items.includes("fps")}
                      <p class="sub hint">{tr("fpsHint")}</p>
                      {#if settings.hud.hideFullscreen}<p class="sub hint">{tr("fpsHideFsHint")}</p>{/if}
                      {#if m?.fps?.error}<p class="sub warnline">{tr(m.fps.error === "denied" ? "fpsDenied" : "fpsFailed")}</p>{/if}
                      {#if m?.fps?.error === "denied"}<AdminRestart />{/if}
                    {/if}
                  {/snippet}
                </SettingRow>
                {#if hudRows.length > 1}
                  <SettingRow icon="processes" title={tr("hudOrder")} desc={tr("hudOrderTip")}>
                    <div class="hud-order">
                      {#each hudRows as id, i (id)}
                        <span class="chip">
                          <button
                            type="button"
                            disabled={i === 0}
                            aria-label={`${hudLabel(id)}: ${tr("hudEarlier")}`}
                            onclick={() => moveHud(id, -1)}>‹</button
                          >{hudLabel(id)}<button
                            type="button"
                            disabled={i === hudRows.length - 1}
                            aria-label={`${hudLabel(id)}: ${tr("hudLater")}`}
                            onclick={() => moveHud(id, 1)}>›</button
                          >
                        </span>
                      {/each}
                    </div>
                  </SettingRow>
                {/if}
                <SettingRow icon="contrast" title={tr("hudOpacity")} desc={tr("hudOpacityDesc")}>
                  <div class="seg wrap" role="group" aria-label={tr("hudOpacity")}>
                    {#each HUD_OPACITY as op (op)}
                      <button
                        class:on={Math.abs(settings.hud.opacity - op) < 0.01}
                        aria-pressed={Math.abs(settings.hud.opacity - op) < 0.01}
                        onclick={() => setHud({ opacity: op })}>{pcText(Math.round(op * 100))}</button
                      >
                    {/each}
                  </div>
                </SettingRow>
                <SettingRow icon="lock" title={tr("hudLocked")} desc={tr("hudLockedTip")}>
                  <button
                    class="switch"
                    class:on={settings.hud.locked}
                    role="switch"
                    aria-checked={settings.hud.locked}
                    aria-label={tr("hudLocked")}
                    onclick={() => setHud({ locked: !settings.hud.locked })}><i></i></button
                  >
                </SettingRow>
                <SettingRow icon="eyeoff" title={tr("hudHideFs")} desc={tr("hudHideFsDesc")}>
                  <button
                    class="switch"
                    class:on={settings.hud.hideFullscreen}
                    role="switch"
                    aria-checked={settings.hud.hideFullscreen}
                    aria-label={tr("hudHideFs")}
                    onclick={() => setHud({ hideFullscreen: !settings.hud.hideFullscreen })}><i></i></button
                  >
                </SettingRow>
              </SettingGroup>
            {/if}
          </div>
        {:else if settingsPage === "alerts"}
          <div class="spage">
            <h2 class="ptitle">{tr("alertsTitle")}</h2>
            <p class="pdesc">{tr("alertsHint")}</p>
            <SettingGroup>
              {#each ALERT_ROWS as a (a.id)}
                {@const on = settings.alerts[a.id]}
                <SettingRow icon={a.icon} title={tr(a.label)} desc={tr(a.sub)}>
                  <button
                    class="switch"
                    class:on
                    role="switch"
                    aria-checked={on}
                    aria-label={tr(a.label)}
                    onclick={() => settings.setAlerts({ [a.id]: !on } as Partial<AlertSettings>)}><i></i></button
                  >
                  {#snippet body()}
                    {#if on && a.choice}
                      {@const c = a.choice}
                      <div class="row choice">
                        <span class="sub">{tr(c.label)}</span>
                        <div class="seg">
                          {#each c.options as v (v)}
                            <button
                              class:on={settings.alerts[c.key] === v}
                              onclick={() => settings.setAlerts({ [c.key]: v } as Partial<AlertSettings>)}>{c.text(v)}</button
                            >
                          {/each}
                        </div>
                      </div>
                    {/if}
                  {/snippet}
                </SettingRow>
              {/each}
            </SettingGroup>
          </div>
        {:else}
          <div class="spage">
            <!-- who this is: the name, the version, the site -->
            <section class="card hero">
              <span class="logo" aria-hidden="true"><span class="dot"></span></span>
              <div class="names">
                <h2 class="ptitle">PulseTray</h2>
                <span class="sub">{tr("version")} {version}</span>
                <button class="sitelink" onclick={() => invoke("open_site", { url: SITE })}>macik.com.tr</button>
              </div>
            </section>
            <!-- the two update boxes of every app of the family; Install needs Check (greyed out without it, its own
                 choice kept) -->
            <SettingGroup caption={tr("updates")}>
              <SettingRow icon="history" title={tr("autoCheck")} desc={tr("autoCheckDesc")}>
                <button
                  class="switch"
                  class:on={settings.autoCheck}
                  role="switch"
                  aria-checked={settings.autoCheck}
                  aria-label={tr("autoCheck")}
                  onclick={() => {
                    settings.autoCheck = !settings.autoCheck;
                    settings.save();
                  }}><i></i></button
                >
              </SettingRow>
              <SettingRow icon="arrowDown" title={tr("autoUpdate")} desc={tr("autoUpdateHint")} dim={!settings.autoCheck}>
                <button
                  class="switch"
                  class:on={settings.autoUpdate}
                  role="switch"
                  aria-checked={settings.autoUpdate}
                  aria-label={tr("autoUpdate")}
                  disabled={!settings.autoCheck}
                  onclick={() => {
                    settings.autoUpdate = !settings.autoUpdate;
                    settings.save();
                  }}><i></i></button
                >
              </SettingRow>
              <SettingRow icon="update" title={tr("updateCheck")} desc={tr("updateCheckDesc")}>
                <button class="small-btn check" disabled={checkBusy} onclick={checkNow}>
                  {#if checkBusy}<span class="spin" aria-hidden="true"></span>{/if}
                  {checkBusy ? tr("checking") : tr("checkNow")}
                </button>
                {#snippet body()}
                  {#if update.offer}
                    <button class="upd-open" use:tip={tr("updateTip")} onclick={() => (view = "update")}>
                      ↑&nbsp;&nbsp;{tr("menuUpdate").replace("{v}", update.offer.version)}
                    </button>
                  {:else if updateText}<p class="sub st {updateState}" class:fade={!checkBusy}>{updateText}</p>{/if}
                {/snippet}
              </SettingRow>
            </SettingGroup>
            <button class="quit" onclick={() => invoke("quit_app")}>{tr("quit")}</button>
          </div>
        {/if}
      </main>
    </div>
  {/if}
</div>

<Tooltip />

{#if tileMenu && view === "main"}
  <TileMenu
    x={tileMenu.x}
    y={tileMenu.y}
    title={tr(tileKey[tileMenu.id])}
    onaction={tileAction}
    onclose={() => (tileMenu = null)}
  />
{/if}

<style>
  .notice {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 18px 6px;
    padding: 6px 8px 6px 12px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
    font-size: 11.5px;
    line-height: 1.3;
    color: var(--text);
  }
  .notice.warn {
    color: var(--warn-text);
  }
  .ntext {
    flex: 1;
    min-width: 0;
    text-align: left;
    background: transparent;
    cursor: pointer;
  }
  .notice.upd {
    box-shadow: var(--raised-sm);
    padding: 3px 8px;
  }
  .notice.upd:active {
    box-shadow: var(--inset-sm);
  }
  .upd .ntext {
    font-weight: 700;
    color: var(--net-text);
    text-align: center;
    padding: 4px 0;
  }
  /* Settings: the result of "Check" when an update is on offer; opens the update screen. */
  .upd-open {
    align-self: flex-start;
    max-width: 100%;
    padding: 6px 12px;
    border-radius: 10px;
    box-shadow: var(--raised-sm);
    font-size: 12px;
    font-weight: 700;
    color: var(--net-text);
    text-align: left;
  }
  .upd-open:active {
    box-shadow: var(--inset-sm);
  }
  .small-btn.sure {
    color: var(--bad-text);
    font-weight: 650;
  }
  .small-btn.check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .spin {
    width: 11px;
    height: 11px;
    border-radius: 50%;
    border: 2px solid currentColor;
    border-right-color: transparent;
    opacity: 0.8;
    animation: spin 0.7s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .st {
    font-weight: 600;
  }
  .st.ok {
    color: var(--ok-text);
  }
  .st.failed {
    color: var(--warn-text);
  }
  .st.fade {
    animation: fadein 0.35s ease-out;
  }
  @keyframes fadein {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }
  .ntext:disabled {
    cursor: default;
  }
  .nclose {
    flex: none;
    width: 22px;
    height: 22px;
    border-radius: 8px;
    background: transparent;
    color: var(--muted);
  }
  .nclose:hover {
    color: var(--text);
  }
  .sitelink {
    align-self: flex-start;
    background: transparent;
    color: var(--net-text);
    text-decoration: underline;
    font-size: 12px;
    padding: 2px 0;
  }
  .grip {
    position: fixed;
    z-index: 50;
  }
  .grip.n,
  .grip.s {
    left: 24px;
    right: 24px;
    height: 22px;
    cursor: ns-resize;
  }
  .grip.e,
  .grip.w {
    top: 24px;
    bottom: 24px;
    width: 22px;
    cursor: ew-resize;
  }
  .grip.n {
    top: 0;
  }
  .grip.s {
    bottom: 0;
  }
  .grip.e {
    right: 0;
  }
  .grip.w {
    left: 0;
  }
  .grip.ne,
  .grip.nw,
  .grip.se,
  .grip.sw {
    width: 30px;
    height: 30px;
  }
  .grip.ne {
    top: 0;
    right: 0;
    cursor: nesw-resize;
  }
  .grip.sw {
    bottom: 0;
    left: 0;
    cursor: nesw-resize;
  }
  .grip.nw {
    top: 0;
    left: 0;
    cursor: nwse-resize;
  }
  .grip.se {
    bottom: 0;
    right: 0;
    cursor: nwse-resize;
  }
  /* files held over the window */
  .drop {
    position: absolute;
    inset: 0;
    z-index: 80;
    display: grid;
    place-items: center;
    border-radius: inherit;
    background: color-mix(in srgb, var(--bg) 88%, transparent);
    box-shadow: inset 0 0 0 2px color-mix(in srgb, var(--cpu) 70%, transparent);
    pointer-events: none;
  }
  .drop p {
    display: inline-flex;
    align-items: center;
    gap: 9px;
    font-size: 14px;
    font-weight: 600;
  }
  .shell {
    position: relative;
    margin: 14px;
    height: calc(100vh - 28px);
    background: var(--bg);
    border-radius: 28px;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    container: shell / inline-size;
    box-shadow:
      0 0 0 1px color-mix(in srgb, var(--lo) 45%, transparent),
      0 8px 28px rgba(0, 0, 0, 0.28);
  }
  .top {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 16px 18px 8px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
  }
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--net);
    box-shadow: 0 0 8px var(--net);
  }
  h1 {
    font-size: 15px;
    font-weight: 650;
  }
  .adv-toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 11.5px;
    color: var(--muted);
    margin-left: auto;
  }
  /* A narrow popup (dragged small) gives up the header's text first, so every button, Settings included, stays reachable. */
  @container shell (max-width: 440px) {
    .brand h1 {
      display: none;
    }
  }
  /* (the look stays in Settings) */
  @container shell (max-width: 400px) {
    .look {
      display: none;
    }
  }
  @container shell (max-width: 330px) {
    .top {
      gap: 6px;
    }
    .adv-toggle span {
      display: none;
    }
  }
  @container shell (max-width: 260px) {
    .top {
      padding-left: 12px;
      padding-right: 12px;
    }
    .brand {
      display: none;
    }
    .top .icon-btn {
      width: 28px;
      height: 28px;
      border-radius: 10px;
    }
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  main {
    flex: 1;
    overflow-y: auto;
    /* Without this the scroll area is repainted on the main thread for every scrolled pixel, and the blurred
       neumorphic shadows make that slow (measured: raster time during a scroll fell from ~2.4 s to none). With it
       the page scrolls as a ready-made layer. */
    will-change: scroll-position;
    /* room for the tile shadows so they aren't clipped by the scroll area */
    padding: 10px 18px 22px;
  }
  .masonry {
    display: grid;
    grid-template-columns: repeat(var(--cols), minmax(0, 1fr));
    gap: 16px;
    align-items: start;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 16px;
    min-width: 0;
  }
  .empty {
    text-align: center;
    color: var(--muted);
    margin-top: 60px;
  }

  /* the battery history and update screens (and Settings' page area) */
  .settings {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .card {
    background: var(--bg);
    border-radius: 20px;
    box-shadow: var(--raised);
    padding: 13px 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  /* Settings: the sidebar (SettingsNav.svelte) beside the scrolling page; groups and rows are SettingGroup.svelte and
     SettingRow.svelte. No backdrop-filter anywhere here: the page scrolls (glass.css explains why). */
  .sbody {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  main.spane {
    min-width: 0;
    container: spane / inline-size;
    padding: 10px 18px 22px 12px;
  }
  .spage {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .ptitle {
    padding: 0 4px;
    font-size: 16px;
    font-weight: 700;
  }
  .phead {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 12px;
  }
  .pdesc {
    margin-top: -8px;
    padding: 0 4px;
    font-size: 11.5px;
    line-height: 1.4;
    color: var(--muted);
  }
  /* About: the app's name, version and site */
  .hero {
    flex-direction: row;
    align-items: center;
    gap: 14px;
    padding: 14px 16px;
  }
  .logo {
    flex: none;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 14px;
    box-shadow: var(--inset-sm);
  }
  .logo .dot {
    width: 14px;
    height: 14px;
  }
  .names {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    min-width: 0;
  }
  .names .ptitle {
    padding: 0;
  }
  .hint {
    line-height: 1.4;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .seg {
    display: flex;
    padding: 3px;
    border-radius: 12px;
    box-shadow: var(--inset-sm);
    gap: 2px;
  }
  /* a choice too wide for its row wraps; it starts where the row's title starts */
  .seg.wrap {
    flex-wrap: wrap;
    min-width: 0;
  }
  /* the mini gauge's rows in their order, each with ‹ › to move it */
  .hud-order {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    min-width: 0;
  }
  .hud-order .chip {
    display: inline-flex;
    align-items: center;
    padding: 2px;
    border-radius: 10px;
    box-shadow: var(--inset-sm);
    font-size: 12px;
    white-space: nowrap;
  }
  .hud-order button {
    width: 20px;
    height: 20px;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: 14px;
    line-height: 1;
    cursor: pointer;
  }
  .hud-order button:hover:not(:disabled) {
    color: var(--text);
    box-shadow: var(--raised-sm);
  }
  .hud-order button:disabled {
    opacity: 0.25;
    cursor: default;
  }
  /* Live preview on the left, the choices on the right; a narrow page stacks them (preview first). Under its row,
     inside the module group. */
  .detail {
    display: grid;
    grid-template-columns: minmax(300px, 1fr) minmax(0, 1fr);
    align-items: start;
    gap: 14px;
    margin: 0 12px 12px;
    padding: 10px 12px 12px;
    border-radius: 14px;
    box-shadow: var(--inset-sm);
  }
  .dopts,
  .dprev {
    display: flex;
    flex-direction: column;
    gap: 7px;
    min-width: 0;
  }
  /* stays in view while a long list of choices scrolls */
  .dprev {
    position: sticky;
    top: 6px;
  }
  @container spane (max-width: 640px) {
    .detail {
      grid-template-columns: minmax(0, 1fr);
    }
    .dprev {
      position: static;
    }
  }
  .order {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .order li {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 2px 4px 2px 10px;
    border-radius: 9px;
    box-shadow: var(--inset-sm);
    font-size: 11.5px;
  }
  .oname {
    flex: 1;
    min-width: 0;
  }
  .dl {
    font-size: 11px;
    font-weight: 600;
    color: var(--muted);
    margin-top: 2px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chip {
    padding: 4px 10px;
    border-radius: 9px;
    font-size: 11.5px;
    color: var(--muted);
    box-shadow: var(--raised-sm);
  }
  .chip.on {
    color: var(--net-text);
    font-weight: 600;
    box-shadow: var(--inset-sm);
  }
  /* on, but the card leaves it out for now: the header badge (or another row) already shows the value. Pressed like
     an "on" chip, but faded, with a small mark of where the value is (a badge pill / a list); the tooltip explains. */
  .chip.on.elsewhere {
    color: color-mix(in srgb, var(--net-text) 55%, var(--muted));
    font-weight: 500;
    outline: 1px dashed color-mix(in srgb, var(--net-text) 45%, transparent);
    outline-offset: -1px;
  }
  .chipnote {
    margin: 0;
    font-size: 11px;
    line-height: 1.4;
    color: var(--muted);
  }
  .where {
    display: inline-block;
    vertical-align: -1px;
    margin-right: 5px;
    box-sizing: border-box;
  }
  /* a tiny header badge */
  .where.pill {
    width: 11px;
    height: 7px;
    border-radius: 4px;
    border: 1.5px solid currentColor;
  }
  /* a tiny list (the row that shows it) */
  .where.list {
    width: 9px;
    height: 7px;
    border-top: 1.5px solid currentColor;
    border-bottom: 1.5px solid currentColor;
    background: linear-gradient(currentColor, currentColor) center / 100% 1.5px no-repeat;
  }
  /* can't be measured on this PC: flat and faded, the tooltip / the note below say why */
  .chip.off {
    opacity: 0.45;
    box-shadow: none;
    outline: 1px dashed color-mix(in srgb, var(--muted) 45%, transparent);
    outline-offset: -1px;
    cursor: default;
  }
  .capnote {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 11px;
    line-height: 1.4;
    color: var(--muted);
    margin-top: 2px;
  }
  .capnote b {
    font-weight: 600;
    color: var(--text);
  }
  /* an option that belongs to the row above it (a threshold, the sensor port): under its title, label and control */
  .row.choice {
    justify-content: flex-start;
    flex-wrap: wrap;
    gap: 6px 10px;
  }
  .seg button {
    padding: 5px 10px;
    border-radius: 9px;
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
  .seg button.on {
    box-shadow: var(--raised-sm);
    color: var(--text);
    font-weight: 600;
  }
  .warnline {
    color: var(--warn-text);
    margin-top: -4px;
  }
  .shell.pinned {
    border-radius: 28px 5px 5px 28px;
  }
  .mark {
    position: absolute;
    right: 5px;
    z-index: 5;
    fill: none;
    stroke: var(--muted);
    stroke-width: 1.4;
    stroke-linecap: round;
    opacity: 0.8;
    pointer-events: none;
  }
  .mark.ne {
    top: 5px;
  }
  .mark.se {
    bottom: 5px;
  }
  .add {
    gap: 8px;
  }
  .add input {
    flex: 1;
    min-width: 0;
  }
  /* a question asked in place, before something is started or downloaded */
  .ask {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding: 11px 12px;
    border-radius: 14px;
    box-shadow: var(--inset-sm);
  }
  .ask b {
    font-size: 12.5px;
  }
  .ask .sub {
    line-height: 1.4;
  }
  .ask .working {
    color: var(--text);
    font-weight: 600;
  }
  .ask-btns {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 2px;
  }
  .ask-btns .go {
    color: var(--net-text);
    font-weight: 600;
  }
  /* what sensor support is doing, with its one button */
  .lhm-line {
    gap: 10px;
  }
  .lhm-line .warnline {
    margin-top: 0;
  }
  /* the LibreHardwareMonitor port: five digits */
  .port {
    flex: none;
    width: 64px;
    text-align: center;
  }
  .add input,
  .port {
    padding: 7px 10px;
    border: 0;
    border-radius: 10px;
    background: var(--bg);
    box-shadow: var(--inset-sm);
    color: var(--text);
    font: inherit;
    font-size: 12px;
    user-select: text;
    -webkit-user-select: text;
    outline: none;
  }
  .quit {
    margin-top: 2px;
    padding: 10px;
    border-radius: 13px;
    box-shadow: var(--raised-sm);
    color: var(--bad-text);
    font-weight: 600;
  }
  .quit:active {
    box-shadow: var(--inset-sm);
  }
</style>
