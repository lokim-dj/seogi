// bun src/seogi/lib/doubts.test.ts
//
// The minutes screen shows the same number of doubts as the home, the
// banner and the tray: the few put first and the faint ones past them.

import assert from "node:assert/strict";
import type { Entry } from "@/bindings";
import { doubtCount } from "./doubts";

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

console.log("doubts: ok");
