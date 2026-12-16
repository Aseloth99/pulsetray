/**
 * The pages of Settings (the layout of the family's Settings windows, after Lumina 1.3): a sidebar with a monochrome
 * icon per page, and on each page groups of rows, every row an icon, a title, one short line of description and its
 * control on the right. routes/+page.svelte draws the pages, SettingsNav.svelte the sidebar, SettingGroup.svelte and
 * SettingRow.svelte the groups and rows; tests/settingspages.test.mjs checks that every setting is on its page.
 */
import type { Key } from "./i18n";

export type SettingsPage = "general" | "appearance" | "modules" | "hud" | "alerts" | "about";

export interface PageDef {
  id: SettingsPage;
  /** The page's name in the sidebar and its title. */
  label: Key;
  /** Icon.svelte name. */
  icon: string;
}

export const SETTINGS_PAGES: readonly PageDef[] = [
  { id: "general", label: "general", icon: "gear" },
  { id: "appearance", label: "appearance", icon: "palette" },
  { id: "modules", label: "modules", icon: "grid" },
  { id: "hud", label: "hudTitle", icon: "gauge" },
  { id: "alerts", label: "alertsTitle", icon: "bell" },
  { id: "about", label: "about", icon: "info" },
];

/** Settings opens on this page (the tile menu's "Edit Modules" and a tile's sensor offer go to their own). */
export const FIRST_PAGE: SettingsPage = "general";

/**
 * Below this width of the Settings area (a popup dragged narrow) the sidebar keeps only its icons; their names then
 * show as tooltips. The popup's own widths (564 / 736) keep the names.
 */
export const COMPACT_NAV_BELOW = 470;

export const navCompact = (width: number): boolean => width > 0 && width < COMPACT_NAV_BELOW;

export const pageDef = (id: SettingsPage): PageDef => SETTINGS_PAGES.find((p) => p.id === id) ?? SETTINGS_PAGES[0];
