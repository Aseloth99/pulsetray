/**
 * The popup's own keyboard shortcuts (they work while the popup has the focus; Ctrl+Alt+P, which opens it from
 * anywhere, is registered in Rust): Ctrl+, opens Settings and Ctrl+Q exits the app, as in the other apps of the family;
 * Ctrl+F searches the running apps and Ctrl+H opens the history.
 */
export type PopupShortcut = "settings" | "quit" | "apps" | "history";

type KeyPress = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">;

/**
 * Which shortcut a key press is, if any. Ctrl alone: on Windows AltGr arrives as Ctrl+Alt, and AltGr+Q types "@" on a
 * Turkish keyboard, which must never close the app. A key that is held down counts once: the caller looks at `repeat`
 * (and still swallows the key, or the webview's own search bar would open on a held Ctrl+F).
 */
export function popupShortcut(e: KeyPress): PopupShortcut | null {
  if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return null;
  // What the key types decides, so the shortcut follows the layout (on a Turkish Q keyboard the comma sits next to
  // Enter, and the US comma position types "ö"). The key's position only counts where the layout types no Latin
  // letter, digit or punctuation mark there at all (Cyrillic, Greek ...).
  const key = e.key.length === 1 ? e.key.toLocaleLowerCase("en-US") : "";
  const byPosition = !/^[\p{Script=Latin}\p{N}\p{P}\p{S}]$/u.test(key);
  if (key === "," || (byPosition && e.code === "Comma")) return "settings";
  if (key === "q" || (byPosition && e.code === "KeyQ")) return "quit";
  if (key === "f" || (byPosition && e.code === "KeyF")) return "apps";
  if (key === "h" || (byPosition && e.code === "KeyH")) return "history";
  return null;
}
