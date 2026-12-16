/**
 * What the Wi-Fi tile shows for a reading (tiles/WifiTile.svelte draws it, tests/wifiview.test.mjs checks it).
 *
 * From Windows 11 24H2 on, Windows gives the network name, the signal and the networks around only while location
 * access is on for desktop apps. PulseTray never asks for it (asking makes Windows show its location prompt), so the
 * backend then sends what needs no permission, with `locationNeeded` (wifi.rs / wifiaccess.rs): the adapter,
 * connected or not, and the link rates. The tile says so in one line and offers Windows' location settings.
 */
import type { Key } from "./i18n";
import type { Wifi } from "./metrics.svelte";

export interface WifiLook {
  /** Connected (with or without the name and signal). */
  connected: boolean;
  /** The ring with the signal, the network name and the standard: only when Windows gives them. */
  signal: boolean;
  /** The state line ("Connected", "Off", "Not connected"); null for a full connection (its name says it). */
  state: Key | null;
  /** The networks around (how many, the strongest). */
  nearby: boolean;
  /** The link rates without the rest (connected, no permission): from IP Helper, shown when known. */
  rates: boolean;
  /** The note that Windows needs location access, with the button for its settings. */
  locationNote: boolean;
  /** The header badge: the signal, or the state in words. */
  badge: "signal" | "state";
  tone: "ok" | "warn" | "bad" | "neutral";
}

export function signalTone(signal: number): "ok" | "warn" | "bad" {
  return signal >= 60 ? "ok" : signal >= 35 ? "warn" : "bad";
}

export function wifiLook(w: Wifi): WifiLook {
  const withheld = w.locationNeeded === true;
  const base = { nearby: false, rates: false, locationNote: false, signal: false, badge: "state", tone: "neutral" } as const;
  if (w.connected && !withheld) {
    return { ...base, connected: true, signal: true, state: null, badge: "signal", tone: signalTone(w.signal) };
  }
  if (w.connected) {
    return { ...base, connected: true, state: "wifiConnected", rates: w.rxMbps > 0 || w.txMbps > 0, locationNote: true };
  }
  // the radio is off: there is nothing to see, with or without the permission
  if (w.radioOff) return { ...base, connected: false, state: "wifiOff" };
  if (withheld) return { ...base, connected: false, state: "wifiNotConnected", locationNote: true };
  return { ...base, connected: false, state: "wifiNotConnected", nearby: true };
}
