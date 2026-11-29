// Why something did not work, in the user's words.
//
// The backend's errors are text for its log. One the user is meant to read
// carries `[seogi:<code>]` (`src-tauri/src/seogi/refusal.rs`), and the screen
// says that code's sentence. Words already in Korean are shown as they are.
// English is never shown: the user did not write it and cannot act on it.

/** The codes the backend sends, each with its own sentence (`refused.*`). */
export const TROUBLE_CODES = [
  "no_way",
  "no_answer",
  "busy",
  "changed",
  "not_transcribed",
  "recording",
] as const;

export type TroubleCode = (typeof TROUBLE_CODES)[number];

export interface Trouble {
  /** The code, when the error carries one the screen knows. */
  code: TroubleCode | null;
  /** The error itself, when it is already in Korean. */
  korean?: string;
}

const CODE = /\[seogi:([a-z_]+)\]/;
const HANGUL = /[가-힣]/;

/** What the screen can say about `reason`, an error from the backend. */
export function troubleOf(reason: string): Trouble {
  const found = CODE.exec(reason)?.[1];
  if (found) {
    const code = TROUBLE_CODES.find((known) => known === found) ?? null;
    return { code };
  }
  const words = reason.trim();
  return HANGUL.test(words) ? { code: null, korean: words } : { code: null };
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
