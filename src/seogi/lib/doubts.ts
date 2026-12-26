// What the checks doubt in the minutes. The few weightiest are put to the
// person first; the rest are shown faintly where they stand, but keep their
// reasons and are doubts all the same.

import type { Entry } from "@/bindings";

/** The user answered what the checks doubted: said it is right, or gave it
 *  their words. The reasons stay in the record. */
export const settled = (entry: Entry) =>
  (entry.reasons ?? []).length > 0 && typeof entry.settled === "string";

/** The checks doubt it and the user has not answered: to be checked. */
export const doubted = (entry: Entry) =>
  (entry.reasons ?? []).length > 0 && !settled(entry);

/** Shown faintly: a small doubt, not answered yet. */
export const faintly = (entry: Entry) =>
  Boolean(entry.faint) && !settled(entry);

/** Every doubt in the minutes, faint or not: the number the home, the
 *  banner and the tray show (the backend's `to_check`). */
export const doubtCount = (sections: { entries: Entry[] }[]) =>
  sections.reduce(
    (n, section) => n + section.entries.filter(doubted).length,
    0,
  );
