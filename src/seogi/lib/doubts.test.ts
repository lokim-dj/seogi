// bun src/seogi/lib/doubts.test.ts
//
// The minutes screen shows the same number of doubts as the home, the
// banner and the tray: the few put first and the faint ones past them.

import assert from "node:assert/strict";
import type { Entry } from "@/bindings";
import {
  doubtCount,
  doubted,
  faintly,
  reasonsByWeight,
  sameLines,
  settled,
} from "./doubts";

const entry = (reasons: Entry["reasons"], faint = false) =>
  ({ reasons, faint }) as Entry;

const sections = [
  {
    entries: [
      entry(["unsure_speech"]),
      entry(["weak_support"], true),
      entry([]),
    ],
  },
  { entries: [entry(["loose_quote"], true), entry([], true)] },
];

// Two faint doubts past the one put first, and a faint line with no reason
// left (the old shape) that is not a doubt.
assert.equal(doubtCount(sections), 3);
assert.equal(doubtCount([]), 0);

// One the user answered is no doubt any more, nor faint; one never doubted
// is not among the answered.
sections[0].entries[1].settled = "가";
assert.equal(doubtCount(sections), 2);
assert.equal(doubted(sections[0].entries[1]), false);
assert.equal(faintly(sections[0].entries[1]), false);
assert.equal(settled(sections[0].entries[1]), true);
assert.equal(settled(sections[0].entries[2]), false);

// Every reason is shown, those about amounts, dates and conflicts first.
assert.deepEqual(
  reasonsByWeight(
    entry(["unsure_speech", "conflicting", "loose_quote", "numbers_differ"]),
  ),
  ["numbers_differ", "conflicting", "unsure_speech", "loose_quote"],
);

// A line being fixed is found again by its id, wherever it stands. The
// minutes that take a draft's place give every line a new id: then it is the
// one of the same section, words and moments. No other is taken for it.
const line = (id: string, text: string, ms: number, key = "decisions") => ({
  section: { key },
  entry: { id, text, sources: [{ ms, quote: "" }] } as unknown as Entry,
});
const sameLine = (lines: ReturnType<typeof line>[], one: typeof began) =>
  sameLines(lines, [one])[0];
const began = line("a", "가", 1);
const moved = [line("b", "가", 1), line("a", "나", 1)];
assert.equal(sameLine(moved, began), moved[1]);
const renewed = [
  line("c", "가", 2),
  line("d", "가", 1, "budget"),
  line("e", "가", 1),
  line("f", "나", 1),
];
assert.equal(sameLine(renewed, began), renewed[2]);
assert.equal(sameLine([renewed[0], renewed[1], renewed[3]], began), undefined);
const old = [line("", "나", 1), line("", "가", 1)];
assert.equal(sameLine(old, line("", "가", 1)), old[1]);
// Two told alike on the same moment: the one doubted for the same things, for
// the same person and time, else the first that is there.
const twin = (id: string, over: Partial<Entry>) => {
  const { section, entry } = line(id, "가", 1);
  return { section, entry: { ...entry, reasons: ["due_unclear"], ...over } };
};
const twins = [
  twin("g", { reasons: ["loose_quote"] }),
  twin("h", { owner: "김서윤" }),
  twin("i", { due: "금요일" }),
  twin("j", {}),
] as ReturnType<typeof line>[];
for (const at of [0, 1, 2, 3]) {
  const before = { ...twins[at], entry: { ...twins[at].entry, id: "old" } };
  assert.equal(sameLine(twins, before), twins[at]);
  const rest = twins.filter((_, index) => index !== at);
  assert.equal(sameLine(rest, before), rest[0]);
}
// Of several being fixed, one that is only like a line does not take it from
// the one that is it, whichever was opened first.
const gone = {
  ...twins[1],
  entry: { ...twins[1].entry, id: "old", due: "내일" },
};
assert.deepEqual(sameLines([twins[0]], [gone, twins[0]]), [
  undefined,
  twins[0],
]);
const renamed = { ...twins[2], entry: { ...twins[2].entry, id: "old" } };
assert.deepEqual(sameLines([twins[2], twins[3]], [gone, renamed]), [
  twins[3],
  twins[2],
]);

console.log("doubts: ok");
