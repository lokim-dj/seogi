// What the checks doubt in the minutes. The few weightiest are put to the
// person first; the rest are shown faintly where they stand, but keep their
// reasons and are doubts all the same.

import type { CheckReason, Entry } from "@/bindings";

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

/** Reasons about amounts, dates and words that disagree: what is dear to get
 *  wrong. */
const WEIGHTY: CheckReason[] = [
  "numbers_differ",
  "number_not_in_source",
  "sums_disagree",
  "unit_odd",
  "due_unclear",
  "conflicting",
];

/** Every reason an entry is doubted for, the weighty ones first: an answer
 *  is an answer to all of them. */
export const reasonsByWeight = (entry: Entry): CheckReason[] => {
  const reasons = [...new Set(entry.reasons ?? [])];
  return [
    ...WEIGHTY.filter((reason) => reasons.includes(reason)),
    ...reasons.filter((reason) => !WEIGHTY.includes(reason)),
  ];
};

/** Where the line that read as `began` stands among `lines` now, if it is
 *  still there: by its id, or by its words for one saved before ids. */
export const sameLine = <T extends { entry: Entry }>(
  lines: T[],
  began: Entry,
): T | undefined =>
  began.id
    ? lines.find(({ entry }) => entry.id === began.id)
    : (lines.find(({ entry }) => entry === began) ??
      lines.find(
        ({ entry }) =>
          entry.text === began.text &&
          JSON.stringify(entry.sources) === JSON.stringify(began.sources),
      ));
