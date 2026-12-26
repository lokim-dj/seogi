// Why something did not work, in the user's words.
//
// The backend's errors are text for its log. One the user is meant to read
// carries `[seogi:<code>]` (`src-tauri/src/seogi/refusal.rs`), and the screen
// says that code's sentence. A sentence written in Korean for the user is
// shown as it is: Hangul and no Latin letter. Any Latin letter means the text
// came from the system, a library or a path (`could not write …/서기/주간
// 회의/meeting.json: Permission denied`), even when it carries a Korean name.
// English is never shown: the user did not write it and cannot act on it.

/** The codes the backend sends, each with its own sentence (`refused.*`). */
export const TROUBLE_CODES = [
  "no_way",
  "no_answer",
  "here_no_answer",
  "codex_old",
  "busy",
  "changed",
  "not_transcribed",
  "recording",
  "text_unreadable",
  "text_empty",
  "no_recording",
  "cannot_redo",
  "recording_unreadable",
] as const;

export type TroubleCode = (typeof TROUBLE_CODES)[number];

export interface Trouble {
  /** The code, when the error carries one the screen knows. */
  code: TroubleCode | null;
  /** The error itself, when it is a Korean sentence with no Latin letter. */
  korean?: string;
}

const CODE = /\[seogi:([a-z_]+)\]/;
const HANGUL = /[가-힣]/;
const LATIN = /[A-Za-z]/;

/** What the screen can say about `reason`, an error from the backend. */
export function troubleOf(reason: string): Trouble {
  const found = CODE.exec(reason)?.[1];
  if (found) {
    const code = TROUBLE_CODES.find((known) => known === found) ?? null;
    return { code };
  }
  const words = reason.trim();
  const korean = HANGUL.test(words) && !LATIN.test(words);
  return korean ? { code: null, korean: words } : { code: null };
}

/** The text key (under `refused.`) and its values for `reason`. */
export function troubleText(reason: string): {
  key: string;
  values: { reason?: string };
} {
  const trouble = troubleOf(reason);
  if (trouble.code) return { key: `refused.${trouble.code}`, values: {} };
  if (trouble.korean)
    return { key: "refused.korean", values: { reason: trouble.korean } };
  return { key: "refused.unknown", values: {} };
}
