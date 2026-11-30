// Tidying speakers split far beyond the people there (#224): which speakers
// are the main ones, and who each of the rest probably is, from how the
// talk goes back and forth.

/** Without attendees written down, a speaker is a main one when it said at
 *  least this share of what the speaker who said most did (in lines). */
const MAIN_OF_TOP = 0.2;
/** Without attendees, at least this many more speakers than main ones for
 *  the offer to show: one quiet person is no sign of a split. */
const EXTRA_WITHOUT_PEOPLE = 2;
/** A suggestion needs at least this share of a speaker's votes. */
const VOTE_SHARE = 2 / 3;
/** …and votes from at least this share of its lines: a speaker of many
 *  lines is not given away on one or two. */
const VOTED_LINES = 0.25;

/** How many lines each speaker said. */
export function lineCounts(order: number[]): Map<number, number> {
  const counts = new Map<number, number>();
  for (const id of order) counts.set(id, (counts.get(id) ?? 0) + 1);
  return counts;
}

/**
 * The main speakers, most lines first: as many as the people written down
 * for the meeting (`people`); with none, those that said a good part of
 * what the one who said most did. Speakers without a line are not counted.
 */
export function mainSpeakers(order: number[], people: number): number[] {
  const counts = lineCounts(order);
  const ranked = [...counts.entries()]
    .sort((a, b) => b[1] - a[1] || a[0] - b[0])
    .map(([id]) => id);
  if (people > 0) return ranked.slice(0, people);
  const top = counts.get(ranked[0]) ?? 0;
  return ranked.filter((id) => (counts.get(id) ?? 0) >= top * MAIN_OF_TOP);
}

/**
 * Whether to offer tidying, and to how many: there are more speakers with a
 * line than people written down, or (with none written down) clearly more
 * than the main ones. Null when not.
 */
export function tidyOffer(
  order: number[],
  people: number,
): { speakers: number; to: number } | null {
  const speakers = lineCounts(order).size;
  if (speakers < 2) return null;
  const to = mainSpeakers(order, people).length;
  const extra = people > 0 ? 1 : EXTRA_WITHOUT_PEOPLE;
  return speakers - to >= extra ? { speakers, to } : null;
}

/**
 * Who each speaker that is not a main one probably is, as a main speaker's
 * id, or null to keep it as it is. People in a talk take turns: a line
 * with the same main speaker on both sides (the nearest main lines before
 * and after, past other small speakers) is most likely another main
 * speaker's. Each such line gives a vote to the other main speakers; a
 * line between two different main speakers says nothing. A speaker goes to
 * the main speaker with most votes when they are clearly most and come
 * from a fair part of its lines; otherwise (no votes, split, or few for
 * its lines) it stays.
 */
export function suggestJoins(
  order: number[],
  main: number[],
): Map<number, number | null> {
  const isMain = new Set(main);
  const votes = new Map<number, Map<number, number>>();
  const mainBefore: (number | null)[] = [];
  let last: number | null = null;
  for (const id of order) {
    mainBefore.push(last);
    if (isMain.has(id)) last = id;
  }
  const mainAfter: (number | null)[] = new Array<number | null>(order.length);
  last = null;
  for (let i = order.length - 1; i >= 0; i--) {
    mainAfter[i] = last;
    if (isMain.has(order[i])) last = order[i];
  }
  order.forEach((id, i) => {
    if (isMain.has(id)) return;
    const mine = votes.get(id) ?? new Map<number, number>();
    votes.set(id, mine);
    const before = mainBefore[i];
    if (before === null || before !== mainAfter[i]) return;
    const others = main.filter((m) => m !== before);
    for (const other of others) {
      mine.set(other, (mine.get(other) ?? 0) + 1 / others.length);
    }
  });
  const counts = lineCounts(order);
  const suggested = new Map<number, number | null>();
  votes.forEach((mine, id) => {
    const total = [...mine.values()].reduce((a, b) => a + b, 0);
    let best: number | null = null;
    let most = 0;
    mine.forEach((count, to) => {
      if (count > most) [best, most] = [to, count];
    });
    const strong =
      total > 0 &&
      most >= total * VOTE_SHARE &&
      most >= (counts.get(id) ?? 0) * VOTED_LINES;
    suggested.set(id, strong ? best : null);
  });
  return suggested;
}
