// Run with: bun src/seogi/lib/latest.test.ts

import assert from "node:assert/strict";
import { LOOK_GAP_MS, lookIn, oneAtATime, READY_GAP_MS } from "./latest";

// One read at a time; those asked for meanwhile share one more after it, and
// the newest answer is the one that stays.
{
  let state = "old";
  let shown = "";
  let reads = 0;
  let under = 0;
  const ends: (() => void)[] = [];
  const read = oneAtATime(async () => {
    reads += 1;
    under += 1;
    assert.equal(under, 1);
    const answer = state;
    await new Promise<void>((resolve) => ends.push(resolve));
    under -= 1;
    shown = answer;
  });
  const first = read();
  state = "new";
  const second = read();
  assert.equal(read(), second);
  assert.equal(reads, 1);
  ends.shift()?.();
  await first;
  assert.equal(shown, "old");
  // Asked for just as the first ended: still no second one beside it.
  const third = read();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(reads, 2);
  ends.shift()?.();
  await Promise.all([second, third]);
  assert.equal(shown, "new");
  assert.equal(reads, 2);
  // Nothing under way: the next one is read at once.
  const fourth = read();
  assert.equal(reads, 3);
  ends.shift()?.();
  await fourth;
}

// One that fails does not stop the next.
{
  let reads = 0;
  const read = oneAtATime(async () => {
    reads += 1;
    if (reads === 1) throw new Error("no answer");
  });
  const first = read();
  const second = read();
  await assert.rejects(first);
  await second;
  await read();
  assert.equal(reads, 3);
}

// Coming back to the window.
const at = 1_800_000_000_000;
assert.equal(lookIn(true, at, at + LOOK_GAP_MS), 0);
assert.equal(lookIn(true, at, at + 10_000), LOOK_GAP_MS - 10_000);
assert.equal(lookIn(false, at, at + LOOK_GAP_MS), null);
assert.equal(lookIn(false, at, at + READY_GAP_MS), 0);
assert.equal(lookIn(true, at, at - 5_000), 0);

console.log("latest: ok");
