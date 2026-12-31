import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const pages = await lib("settingspages");
const { dict } = await lib("i18n");
const page = read("src/routes/+page.svelte");
const icons = read("src/lib/Icon.svelte");

/** The Settings view of the page (between its title and the tooltip layer). */
const view = page.slice(page.indexOf('<h1 class="grow">{tr("settings")}</h1>'), page.indexOf("<Tooltip />"));
/** One page of it: from its `{#if}` / `{:else if}` to the next one. */
function pageBlock(id) {
  const ids = pages.SETTINGS_PAGES.map((p) => p.id);
  const i = ids.indexOf(id);
  const open = i === 0 ? `{#if settingsPage === "${id}"}` : i === ids.length - 1 ? null : `{:else if settingsPage === "${id}"}`;
  // the last page is the {:else} branch
  const start = open ? view.indexOf(open) : view.lastIndexOf("\n        {:else}\n");
  assert.ok(start >= 0, `${id}: block`);
  const next = i === ids.length - 1 ? view.indexOf("\n        {/if}\n      </main>", start) : view.indexOf(i + 1 === ids.length - 1 ? "\n        {:else}\n" : `{:else if settingsPage === "${ids[i + 1]}"}`, start);
  assert.ok(next > start, `${id}: end of block`);
  return view.slice(start, next);
}

test("six pages in the sidebar, each with a name in both languages and an icon that exists", () => {
  assert.deepEqual(
    pages.SETTINGS_PAGES.map((p) => p.id),
    ["general", "appearance", "modules", "hud", "alerts", "about"],
  );
  for (const p of pages.SETTINGS_PAGES) {
    assert.ok(dict.en[p.label] && dict.tr[p.label], p.label);
    assert.match(icons, new RegExp(`\\n\\s+${p.icon}:\\s*\\n?\\s*'<`), `icon ${p.icon}`);
  }
  assert.deepEqual(
    pages.SETTINGS_PAGES.map((p) => dict.tr[p.label]),
    ["Genel", "Görünüm", "Modüller", "Mini Gösterge", "Uyarılar", "Hakkında"],
  );
  assert.deepEqual(
    pages.SETTINGS_PAGES.map((p) => dict.en[p.label]),
    ["General", "Appearance", "Modules", "Mini Gauge", "Alerts", "About"],
  );
  assert.equal(pages.FIRST_PAGE, "general");
  assert.equal(pages.pageDef("hud").label, "hudTitle");
  assert.equal(pages.pageDef("nope").id, "general", "an unknown page falls back to the first");
});

test("a narrow popup keeps only the sidebar's icons; the popup's own widths keep the names", () => {
  assert.equal(pages.navCompact(0), false, "not measured yet");
  assert.equal(pages.navCompact(564 - 28), false, "classic popup");
  assert.equal(pages.navCompact(736 - 28), false, "advanced popup");
  assert.equal(pages.navCompact(440), true);
  assert.equal(pages.navCompact(pages.COMPACT_NAV_BELOW), false);
  assert.equal(pages.navCompact(pages.COMPACT_NAV_BELOW - 1), true);
  const nav = read("src/lib/SettingsNav.svelte");
  assert.match(nav, /use:tip=\{compact \? name : ""\}/, "the names as tooltips only when they are hidden");
  assert.match(nav, /aria-current=\{page === p\.id \? "page" : undefined\}/);
  assert.match(page, /<SettingsNav page=\{settingsPage\} compact=\{compactNav\} \{version\} onselect=\{openPage\} \/>/);
});

test("every setting is on its page, once", () => {
  const where = {
    general: ["LANG_PREFS as id", "setAutostart(!autostart)", "settings.hotkey = !settings.hotkey", "settings.diskMonitor = !settings.diskMonitor", "onclick={toggleLhm}", '<span class="sub">{tr("lhmPort")}</span>', "onclick={confirmLhm}", "settings.csvLog = !settings.csvLog", "settings.keepHistory = !settings.keepHistory", "onclick={clearHistory}", "CSV_EVERY as secs", 'invoke("open_csv_folder")'],
    appearance: ["themes as [id, key]", "STYLE_MODES as id", "TRAY_ICONS as id", "HISTORY_CHOICES as secs"],
    modules: ["settings.tileSets[modTab] as tile", "settings.toggle(modTab, tile.id)", "openDetail = openDetail === tile.id", "settings.resetDetail(tile.id)", "removeTarget(t)", "addTarget();", "onclick={resetTargets}"],
    hud: ["setHud({ on: !settings.hud.on })", "HUD_ITEMS as id", "HUD_RINGS as id", "setHud({ compact: !settings.hud.compact })", "moveHud(id, -1)", "HUD_OPACITY as op", "setHud({ locked: !settings.hud.locked })", "setHud({ hideFullscreen: !settings.hud.hideFullscreen })"],
    alerts: ["ALERT_ROWS as a", "settings.setAlerts({ [a.id]: !on }", "settings.setAlerts({ [c.key]: v }"],
    about: ["settings.autoCheck = !settings.autoCheck", "settings.autoUpdate = !settings.autoUpdate", "onclick={checkNow}", 'invoke("open_site", { url: SITE })', 'invoke("quit_app")', 'tr("menuUpdate")'],
  };
  for (const [id, needles] of Object.entries(where)) {
    const block = pageBlock(id);
    for (const n of needles) {
      assert.ok(block.includes(n), `${id}: ${n}`);
      assert.equal(view.split(n).length - 1, 1, `${n}: exactly once in Settings`);
    }
  }
  // Install Updates Automatically still needs Check for Updates Automatically, greyed out without it
  assert.match(pageBlock("about"), /desc=\{tr\("autoUpdateHint"\)\} dim=\{!settings\.autoCheck\}>[\s\S]*?disabled=\{!settings\.autoCheck\}/);
  // the ping targets only while the latency tile is on (as before)
  assert.match(pageBlock("modules"), /\{#if pingOn\}\s+<SettingGroup caption=\{tr\("pingTargets"\)\}/);
  // the mini gauge's options only while it is on
  assert.match(pageBlock("hud"), /\{#if settings\.hud\.on\}\s+<SettingGroup>/);
  // Sensor Support stays on General: the "can't be measured" notes point there
  assert.match(dict.en.capCpuTemp, /Settings > General/);
  assert.ok(pageBlock("general").includes('icon="sensors" title={tr("lhm")}'));
});

test("every row has an icon, a title and one short line of description in both languages", () => {
  const rows = [...view.matchAll(/<SettingRow\b([^>]*?)>/g)].map((m) => m[1]);
  assert.ok(rows.length >= 22, `${rows.length} rows`);
  for (const r of rows) assert.match(r, /\bicon=/, r);
  const descs = [...view.matchAll(/<SettingRow\b[^>]*?desc=\{tr\("([A-Za-z]+)"\)\}/g)].map((m) => m[1]);
  for (const k of new Set(descs)) {
    assert.ok(dict.en[k] && dict.tr[k] && dict.en[k] !== dict.tr[k], k);
    assert.ok(dict.en[k].length <= 120 && dict.tr[k].length <= 120, `${k} is one short line`);
  }
  // the new texts exist in both languages; captions and button-like titles are Title Case
  for (const k of ["about", "measuring", "updates", "updateCheck", "pingNewTarget", "removeTarget"]) {
    for (const [lang, locale] of [["en", "en-US"], ["tr", "tr-TR"]]) {
      const v = dict[lang][k];
      assert.ok(v, `${lang}.${k}`);
      for (const w of v.split(/\s+/)) assert.equal(w[0], w[0].toLocaleUpperCase(locale), `${lang}.${k}: ${w}`);
    }
  }
  // the names that every app of the family shares stay as they are
  assert.equal(dict.tr.autostart, "Açılışta Başlat");
  assert.deepEqual([dict.tr.autoCheck, dict.tr.autoUpdate], ["Güncellemeleri Otomatik Denetle", "Güncellemeleri Otomatik Kur"]);
});

test("the row and group components: use:tip, no native tooltips, no blur on the scrolling page", () => {
  for (const file of ["src/lib/SettingRow.svelte", "src/lib/SettingGroup.svelte", "src/lib/SettingsNav.svelte"]) {
    const src = read(file);
    assert.doesNotMatch(src, /<(button|span|div|p|b|section|nav|h3)[^>]*\stitle=/, `${file}: tooltips go through use:tip, never title=`);
    assert.doesNotMatch(src, /backdrop-filter\s*:/, `${file}: nothing that scrolls is blurred`);
  }
  assert.doesNotMatch(page.slice(page.indexOf("<style>")), /backdrop-filter\s*:/);
  const row = read("src/lib/SettingRow.svelte");
  assert.match(row, /<span class="stitle" use:tip=\{tipText\}/);
  // the control drops under the title when the row is narrow, and then starts where the title starts
  assert.match(row, /\.shead \{[^}]*flex-wrap: wrap;[^}]*justify-content: space-between;/);
  // the group is a "card": the glass style fills it like every other card of the popup
  assert.match(read("src/lib/SettingGroup.svelte"), /<section class="card group" bind:this=\{el\}>/);
  assert.match(read("src/glass.css"), /:root\[data-style="glass"\] \.shell \.card \{\s*background: var\(--g-card\);/);
  // the page area scrolls as its own layer (charts.test.mjs checks the rule itself)
  assert.match(page, /<main class="settings spane" bind:this=\{paneEl\}/);
});

test("the ways into Settings land on the right page", () => {
  // every visit of the popup starts on the first page (only a "Why Is It Slow?" measurement still to be seen comes first)
  assert.match(page, /listen\("popup-shown", \(\) => \{\s+view = diag\.resume\(\) \? "diagnose" : "main";\s+settingsPage = FIRST_PAGE;/);
  // a tile's "Edit Modules" opens Modules, a tile's sensor offer General (where Sensor Support is)
  assert.match(page, /settingsPage = "modules";\s+view = "settings";\s+await tick\(\);\s+modulesEl\?\.scrollIntoView/);
  assert.match(page, /settingsPage = "general";\s+view = "settings";\s+await tick\(\);\s+sensorsEl\?\.scrollIntoView/);
  assert.match(pageBlock("modules"), /<div class="spage" bind:this=\{modulesEl\}>/);
  // a new page starts at its top
  assert.match(page, /function openPage\(id: SettingsPage\) \{\s+if \(settingsPage === id\) return;\s+settingsPage = id;\s+if \(paneEl\) paneEl\.scrollTop = 0;/);
  // the Customize preview's tile is measured only while its page shows it
  assert.match(page, /\(view === "settings" && settingsPage === "modules" && openDetail === id\)/);
});
