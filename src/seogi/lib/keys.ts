// The meeting shortcuts are picked from a list, like the dictation one: a
// key picked from a list cannot be mistyped. A list rather than "press the
// new key" because the current key is registered with the system, so
// pressing it would start a recording instead of reaching the screen.

/** The keys offered for each meeting shortcut, the default first. Written
 *  the way the system's shortcut registration reads them. */
export const MEETING_KEYS = {
  record: ["Ctrl+Alt+R", "Ctrl+Alt+Shift+R", "Ctrl+Alt+F9"],
  mark: ["Ctrl+Alt+M", "Ctrl+Alt+Shift+M", "Ctrl+Alt+F10"],
} as const;

/** Keys in one form, so `Ctrl+Alt+R` and `option+ctrl+r` compare equal. */
function keySet(keys: string): string {
  return keys
    .toLowerCase()
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) =>
      part === "option" || part === "opt"
        ? "alt"
        : part === "control"
          ? "ctrl"
          : ["command", "meta", "super", "win"].includes(part)
            ? "cmd"
            : part,
    )
    .sort()
    .join("+");
}

/** Whether two ways of writing keys name the same keys; nothing is never
 *  the same as anything. */
export function sameKeys(a: string, b: string): boolean {
  const set = keySet(a);
  return set !== "" && set === keySet(b);
}

/** The keys to list: the offered ones, then the key set now when it is not
 *  one of them (set before the list existed), so it is not lost. */
export function keyChoices(
  offered: readonly string[],
  current: string,
): string[] {
  const listed = [...offered];
  if (current.trim() && !listed.some((keys) => sameKeys(keys, current))) {
    listed.push(current);
  }
  return listed;
}
