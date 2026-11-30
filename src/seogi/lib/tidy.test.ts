// bun src/seogi/lib/tidy.test.ts

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { lineCounts, mainSpeakers, suggestJoins, tidyOffer } from "./tidy";

// Who said each block of a Clova-shaped text, in order ("참석자 3 01:02"
// above the words: speaker 3).
const speakersOf = (name: string) => {
  const path = fileURLToPath(
    new URL(`../../../eval/synthetic/texts/${name}`, import.meta.url),
  );
  return readFileSync(path, "utf8")
    .split("\n")
    .map((line) => /^참석자 (\d+) \d{1,2}:\d{2}(?::\d{2})?$/.exec(line.trim()))
    .filter((m): m is RegExpExecArray => m !== null)
    .map((m) => Number(m[1]));
};

// One talk of two people that came in as ten speakers. Who each small
// speaker really is (see eval/synthetic/texts/README.md); speaker 10 says
// one line between the two, which tells nothing.
const split = speakersOf("clova_split.txt");
const truth = new Map([
  [3, 2],
  [4, 1],
  [5, 2],
  [6, 1],
  [7, 2],
  [8, 1],
  [9, 2],
  [10, null],
]);
assert.equal(lineCounts(split).size, 10);
assert.deepEqual(mainSpeakers(split, 0), [1, 2]);
assert.deepEqual(mainSpeakers(split, 2), [1, 2]);
assert.deepEqual(tidyOffer(split, 0), { speakers: 10, to: 2 });
assert.deepEqual(tidyOffer(split, 2), { speakers: 10, to: 2 });
const suggested = suggestJoins(split, [1, 2]);
let right = 0;
for (const [id, who] of truth) {
  const guess = suggested.get(id);
  if (guess === who) right += 1;
  // Never sent to the wrong person: when unsure, it stays.
  assert.ok(guess === who || guess === null, `speaker ${id}: ${guess}`);
}
assert.ok(right >= 0.8 * truth.size, `${right} of ${truth.size}`);
assert.equal(suggested.get(10), null);
// The main speakers are never moved.
assert.equal(suggested.has(1), false);
assert.equal(suggested.has(2), false);

// A three-person talk heard as three: nothing to tidy.
const three = speakersOf("clova_note.txt");
assert.equal(lineCounts(three).size, 3);
assert.equal(tidyOffer(three, 0), null);
assert.equal(tidyOffer(three, 3), null);
// Written down as two people, the third is one too many.
assert.deepEqual(tidyOffer(three, 2), { speakers: 3, to: 2 });

// Without attendees, one quiet person is no sign of a split.
const quiet = [1, 2, 1, 2, 1, 2, 3, 1, 2, 1, 2];
assert.equal(tidyOffer(quiet, 0), null);
assert.equal(tidyOffer([1], 0), null);

// Weak evidence stays: a line between the two main speakers; a speaker of
// many lines with only one between the same speaker; votes split among
// three main speakers.
assert.equal(suggestJoins([1, 3, 2, 1, 2], [1, 2]).get(3), null);
assert.equal(
  suggestJoins([1, 3, 3, 3, 3, 3, 2, 1, 2, 1, 3, 1], [1, 2]).get(3),
  null,
);
assert.equal(suggestJoins([1, 4, 1, 2, 3, 2], [1, 2, 3]).get(4), null);
// Two small speakers in a row between the same one: both the other one.
const row = suggestJoins([1, 2, 1, 3, 4, 1, 2], [1, 2]);
assert.equal(row.get(3), 2);
assert.equal(row.get(4), 2);
// Contrary lines win when they are clearly more.
assert.equal(suggestJoins([1, 3, 1, 2, 3, 2, 2, 3, 2, 1, 2], [1, 2]).get(3), 1);

console.log("tidy: ok");
