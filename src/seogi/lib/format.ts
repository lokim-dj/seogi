// Times, dates and lengths as the screens write them.

const two = (n: number) => String(n).padStart(2, "0");

/** A clock time of day: 13:48. */
export function hm(ms: number): string {
  const d = new Date(ms);
  return `${two(d.getHours())}:${two(d.getMinutes())}`;
}

/** A clock time of day with seconds: 14:00:07. */
export function hms(ms: number): string {
  const d = new Date(ms);
  return `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}

/** A place in a recording: 08:14, or 1:08:30 past the hour. */
export function clock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor(total / 60) % 60;
  const s = total % 60;
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
}

export function sameDay(a: number, b: number): boolean {
  const x = new Date(a);
  const y = new Date(b);
  return (
    x.getFullYear() === y.getFullYear() &&
    x.getMonth() === y.getMonth() &&
    x.getDate() === y.getDate()
  );
}

const DAY_MS = 24 * 60 * 60 * 1000;

/** How a day stands to today: 0 today, 1 yesterday, more for earlier. */
export function daysAgo(ms: number, now: number): number {
  const start = (t: number) => {
    const d = new Date(t);
    return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  };
  return Math.round((start(now) - start(ms)) / DAY_MS);
}

/** 11월 24일 화요일 */
export function longDay(ms: number, lang: string): string {
  return new Intl.DateTimeFormat(lang, {
    month: "long",
    day: "numeric",
    weekday: "long",
  }).format(new Date(ms));
}

/** 2026년 11월 24일 (화) */
export function fullDay(ms: number, lang: string): string {
  const d = new Date(ms);
  const weekday = new Intl.DateTimeFormat(lang, { weekday: "short" }).format(d);
  const date = new Intl.DateTimeFormat(lang, {
    year: "numeric",
    month: "long",
    day: "numeric",
  }).format(d);
  return `${date} (${weekday})`;
}

/** 2026-11-24 */
export function isoDay(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

/** The last part of a path, whichever way its slashes lean. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** A path as people say it: Google Drive (whose) › 내 드라이브 › 녹음함. */
export function friendlyPath(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  const drive = parts.findIndex((part) => part.startsWith("GoogleDrive-"));
  if (drive >= 0) {
    const account = parts[drive].slice("GoogleDrive-".length);
    return [`Google Drive (${account})`, ...parts.slice(drive + 1)].join(" › ");
  }
  const home = parts.findIndex((part) => part === "Users");
  if (home >= 0 && parts.length > home + 2) {
    return parts.slice(home + 2).join(" › ");
  }
  return parts.join(" › ");
}

/** The words for a key of one side only, from the screen's language. */
export interface KeySides {
  left: string;
  right: string;
}

/** A shortcut in words, as people say it: Control+Option+R on a Mac,
 *  Ctrl+Alt+R on Windows. Words rather than the Mac's menu symbols (⌃⌥R):
 *  ⌃ is easily read as Shift, and then the key "does nothing". */
export function keysLabel(
  shortcut: string,
  mac: boolean,
  sides: KeySides,
): string {
  return shortcut
    .split("+")
    .map((key) => key.trim())
    .filter(Boolean)
    .map((key) => {
      const side = /_(left|right)$/i.exec(key)?.[1].toLowerCase();
      const name = keyName(key.replace(/_(left|right)$/i, ""), mac);
      if (!side) return name;
      // A key of one side only: the other one does not work for it.
      return `${side === "left" ? sides.left : sides.right} ${name}`;
    })
    .join("+");
}

/** One key of a shortcut by its name: Option, Ctrl, Space, F13. */
function keyName(key: string, mac: boolean): string {
  const lower = key.toLowerCase();
  if (lower === "alt" || lower === "option" || lower === "opt")
    return mac ? "Option" : "Alt";
  if (lower === "ctrl" || lower === "control") return mac ? "Control" : "Ctrl";
  if (["cmd", "command", "super", "meta", "win"].includes(lower))
    return mac ? "Command" : "Win";
  // Tauri's "the system's main key": Command on a Mac, Ctrl on Windows.
  if (lower === "cmdorctrl" || lower === "commandorcontrol")
    return mac ? "Command" : "Ctrl";
  if (lower === "shift") return "Shift";
  if (lower === "fn") return "fn"; // as the key is printed
  if (lower === "esc" || lower === "escape") return "Esc";
  if (/^f\d{1,2}$/.test(lower)) return lower.toUpperCase();
  if (key.length === 1) return key.toUpperCase();
  // Space, Return, Tab, Up, Backspace: a named key starts with a capital.
  return key.charAt(0).toUpperCase() + key.slice(1);
}

/** A model as people know it: whisper-large-v3-turbo, without the file's
 *  folder, ending and quantization tag. */
export function shortModel(id: string): string {
  const file = id.split("/").pop() ?? id;
  return file.replace(/\.gguf$/i, "").replace(/-(Q\d\w*|F16|F32|BF16)$/i, "");
}
