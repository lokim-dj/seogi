// What the checks doubt in the minutes. The few weightiest are put to the
// person first; the rest are shown faintly where they stand, but keep their
// reasons and are doubts all the same.

import type { Entry } from "@/bindings";

/** The checks doubt it: it has a reason to be checked. */
export const doubted = (entry: Entry) => (entry.reasons ?? []).length > 0;

/** Every doubt in the minutes, faint or not: the number the home, the
 *  banner and the tray show (the backend's `to_check`). */
export const doubtCount = (sections: { entries: Entry[] }[]) =>
  sections.reduce(
    (n, section) => n + section.entries.filter(doubted).length,
    0,
  );
