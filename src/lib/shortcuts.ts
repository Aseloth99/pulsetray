/**
 * The popup's own keyboard shortcuts (they work while the popup has the focus; Ctrl+Alt+P, which opens it from
 * anywhere, is registered in Rust): Ctrl+, opens Settings and Ctrl+Q exits the app, as in the other apps of the family.
 */
export type PopupShortcut = "settings" | "quit";

type KeyPress = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey"> & { repeat?: boolean };

/**
 * Which shortcut a key press is, if any. Ctrl alone: on Windows AltGr arrives as Ctrl+Alt, and AltGr+Q types "@" on a
 * Turkish keyboard, which must never close the app. A key that is held down counts once.
 */
export function popupShortcut(e: KeyPress): PopupShortcut | null {
  if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey || e.repeat) return null;
  // What the key types decides, so the shortcut follows the layout (on a Turkish Q keyboard the comma sits next to
  // Enter, and the US comma position types "ö"). The key's position only counts where the layout types no Latin
  // letter, digit or punctuation mark there at all (Cyrillic, Greek ...).
  const key = e.key.length === 1 ? e.key.toLocaleLowerCase("en-US") : "";
  const byPosition = !/^[\p{Script=Latin}\p{N}\p{P}\p{S}]$/u.test(key);
  if (key === "," || (byPosition && e.code === "Comma")) return "settings";
  if (key === "q" || (byPosition && e.code === "KeyQ")) return "quit";
  return null;
}
