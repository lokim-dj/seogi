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

/** A line and the section it stands in. */
interface Placed {
  section: { key: string };
  entry: Entry;
}

/** What tells two lines alike in words and moments apart. */
const apart = ({ reasons, owner, due }: Entry) =>
  JSON.stringify([reasons ?? [], owner ?? "", due ?? ""]);

/** Where the lines that read as `began` stand among `lines` now, each if it
 *  is still there: by its id, or, as the minutes that take a draft's place
 *  give every line a new one, by its section, words and moments. No line is
 *  given twice, and the surer match goes first: the same id, then doubted for
 *  the same things with the same person and time, then alike at all. */
export const sameLines = <T extends Placed>(
  lines: T[],
  began: Placed[],
): (T | undefined)[] => {
  const alike = (a: Placed, b: Placed) =>
    a.section.key === b.section.key &&
    a.entry.text === b.entry.text &&
    JSON.stringify(a.entry.sources) === JSON.stringify(b.entry.sources);
  const surest: ((a: Placed, b: Placed) => boolean)[] = [
    (a, b) => !!a.entry.id && a.entry.id === b.entry.id,
    (a, b) => alike(a, b) && apart(a.entry) === apart(b.entry),
    alike,
  ];
  const found = began.map((): T | undefined => undefined);
  for (const same of surest)
    began.forEach((one, at) => {
      found[at] ??= lines.find(
        (line) => !found.includes(line) && same(line, one),
      );
    });
  return found;
};
