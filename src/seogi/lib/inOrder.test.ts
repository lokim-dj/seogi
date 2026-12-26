// bun src/seogi/lib/inOrder.test.ts

import assert from "node:assert/strict";
import { inOrder } from "./inOrder";

// Answered in the order asked: every answer is used.
const ask = inOrder();
const first = ask();
const second = ask();
assert.equal(first(), true);
assert.equal(second(), true);

// The later one answered first: the earlier answer is dropped.
const older = ask();
const newer = ask();
assert.equal(newer(), true);
assert.equal(older(), false);

// One that never answers does not hold the next ones up.
ask();
assert.equal(ask()(), true);

console.log("inOrder: ok");
