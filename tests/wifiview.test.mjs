import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const { wifiLook, signalTone } = await lib("wifiview");
const { dict } = await lib("i18n");

/** A reading as the backend sends it (wifi.rs WifiInfo, camelCase). */
const wifi = (over = {}) => ({
  connected: false,
  adapter: "Intel(R) Wi-Fi 6E AX211 160MHz",
  radioOff: false,
  ssid: "",
  signal: 0,
  rxMbps: 0,
  txMbps: 0,
  standard: "",
  networks: 0,
  bestSsid: "",
  bestSignal: 0,
  locationNeeded: false,
  ...over,
});

test("connected with location access: the ring, the name and the signal badge, as before", () => {
  const look = wifiLook(wifi({ connected: true, ssid: "Ev_5G", signal: 86, rxMbps: 866, txMbps: 780, standard: "Wi-Fi 6 (802.11ax)" }));
  assert.deepEqual(look, {
    connected: true,
    signal: true,
    state: null,
    nearby: false,
    rates: false,
    locationNote: false,
    badge: "signal",
    tone: "ok",
  });
  // the tone follows the signal (the thresholds the tile always had)
  assert.equal(wifiLook(wifi({ connected: true, signal: 40 })).tone, "warn");
  assert.equal(wifiLook(wifi({ connected: true, signal: 20 })).tone, "bad");
  assert.deepEqual([signalTone(60), signalTone(59), signalTone(35), signalTone(34)], ["ok", "warn", "warn", "bad"]);
});

test("connected without location access: 'Connected', the link rates, no ring or name, and the note", () => {
  const look = wifiLook(wifi({ connected: true, rxMbps: 1201, txMbps: 960, locationNeeded: true }));
  assert.deepEqual(look, {
    connected: true,
    signal: false,
    state: "wifiConnected",
    nearby: false,
    rates: true,
    locationNote: true,
    badge: "state",
    tone: "neutral",
  });
  // IP Helper had no rate for it: the line is left out
  assert.equal(wifiLook(wifi({ connected: true, locationNeeded: true })).rates, false);
});

test("not connected without location access: the state and the note, no networks around", () => {
  const look = wifiLook(wifi({ locationNeeded: true }));
  assert.deepEqual(look, {
    connected: false,
    signal: false,
    state: "wifiNotConnected",
    nearby: false,
    rates: false,
    locationNote: true,
    badge: "state",
    tone: "neutral",
  });
});

test("not connected with access: the networks around, no note", () => {
  const look = wifiLook(wifi({ networks: 6, bestSsid: "Komsu", bestSignal: 84 }));
  assert.equal(look.state, "wifiNotConnected");
  assert.equal(look.nearby, true);
  assert.equal(look.locationNote, false);
  assert.equal(look.signal, false);
  // an older backend without the field: the same
  const { locationNeeded, ...old } = wifi({ networks: 2 });
  assert.equal(locationNeeded, false);
  assert.equal(wifiLook(old).nearby, true);
  assert.equal(wifiLook(old).locationNote, false);
});

test("radio off: 'Off' and nothing else, with or without the permission (no note: there is nothing to show)", () => {
  for (const locationNeeded of [false, true]) {
    const look = wifiLook(wifi({ radioOff: true, locationNeeded }));
    assert.equal(look.state, "wifiOff");
    assert.equal(look.nearby, false);
    assert.equal(look.locationNote, false);
    assert.equal(look.badge, "state");
  }
});

test("every state names a text that exists in both languages", () => {
  for (const w of [wifi({ connected: true, locationNeeded: true }), wifi({ radioOff: true }), wifi({ locationNeeded: true }), wifi()]) {
    const key = wifiLook(w).state;
    assert.ok(key && key in dict.en && key in dict.tr, String(key));
  }
  for (const k of ["wifiConnected", "wifiLocationNote", "wifiLocationOpen", "wifiLocationTip", "capWifiLocation"]) {
    assert.ok(dict.en[k] && dict.tr[k] && dict.en[k] !== dict.tr[k], k);
  }
  assert.equal(dict.tr.wifiConnected, "Bağlı");
  // a plain sentence that says what Windows needs, and the way to its page (both languages name the same page)
  assert.match(dict.tr.wifiLocationNote, /konum izni/);
  assert.match(dict.en.wifiLocationNote, /location access/);
  assert.match(dict.tr.wifiLocationTip, /Ayarlar > Gizlilik ve güvenlik > Konum/);
  assert.match(dict.en.wifiLocationTip, /Settings > Privacy & security > Location/);
  assert.equal(dict.tr.wifiLocationOpen, "Konum Ayarları");
});

test("the tile draws the states from wifiLook and only opens Windows' settings page (no prompt, no balloon)", () => {
  const tile = read("src/lib/tiles/WifiTile.svelte");
  assert.match(tile, /import \{ wifiLook \} from "\.\.\/wifiview";/);
  assert.match(tile, /const look = \$derived\(w \? wifiLook\(w\) : null\);/);
  assert.match(tile, /\{#if look\.signal\}/, "the ring only with the signal");
  assert.match(tile, /\{#if look\.locationNote\}\{@render locationNote\(\)\}\{\/if\}/);
  assert.match(tile, /invoke\("open_location_settings"\)/);
  assert.match(tile, /use:tip=\{tr\("wifiLocationTip"\)\}/);
  assert.doesNotMatch(tile, /<(button|span|div|p|b)[^>]*\stitle=/, "tooltips go through use:tip, never title=");
  assert.doesNotMatch(tile, /toast|notify|announce/i, "no notification about it");
  // the note and its button are no readings: "Copy Values" leaves them out
  assert.match(tile, /<p data-nocopy>\{tr\("wifiLocationNote"\)\}<\/p>/);
  assert.match(tile, /<button class="small-btn" data-nocopy /);
  // the backend: a fixed settings address, registered as a command; the popup's show asks the registry again
  const rs = read("src-tauri/src/lib.rs");
  assert.match(rs, /fn open_location_settings\(\) -> bool \{[\s\S]*?admin::open_address\("ms-settings:privacy-location"\)/);
  assert.match(rs, /\n\s+open_location_settings,\n/);
  assert.match(rs.match(/\nfn open_popup\([\s\S]*?\n\}\n/)?.[0] ?? "", /wifiaccess::recheck\(\);/);
  // Settings asks whether there is an adapter with the tile off: only the adapter list, never the connection
  const metrics = read("src-tauri/src/metrics.rs");
  assert.match(metrics, /c\.wifi_present = wifi::present\(\);/);
  assert.equal(metrics.match(/wifi::read\(\)/g)?.length, 1, "the connection is read only for the tile itself");
});

test("Customize greys out what Windows withholds (name, signal, standard), not the rate", async () => {
  const caps = read("src/lib/caps.svelte.ts");
  assert.match(caps, /if \(m\.wifi\?\.locationNeeded\) \{\s+for \(const id of \["ssid", "signal", "standard"\]\) next\[`wifi\.\$\{id\}`\] = "capWifiLocation";/);
  // those are the Wi-Fi tile's own rows (and "signal" its badge too); "rate" is not among them
  const { DETAIL } = await lib("tiledetail");
  const rows = DETAIL.wifi.rows.map(([id]) => id);
  for (const id of ["ssid", "signal", "standard"]) assert.ok(rows.includes(id), id);
  assert.ok(rows.includes("rate"));
  assert.ok(DETAIL.wifi.badges.some(([id]) => id === "signal"));
});
