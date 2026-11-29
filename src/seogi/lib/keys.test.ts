// bun src/seogi/lib/keys.test.ts

import assert from "node:assert/strict";
import { keyChoices, sameKeys, MEETING_KEYS } from "./keys";

// Written either way, the same keys.
assert.ok(sameKeys("Ctrl+Alt+R", "option+ctrl+r"));
assert.ok(sameKeys("Cmd+Shift+5", "shift+command+5"));
assert.ok(!sameKeys("Ctrl+Alt+R", "Ctrl+Alt+M"));
assert.ok(!sameKeys("", ""));

// The keys offered are keys; the default first.
assert.equal(MEETING_KEYS.record[0], "Ctrl+Alt+R");
assert.equal(MEETING_KEYS.mark[0], "Ctrl+Alt+M");
for (const keys of [...MEETING_KEYS.record, ...MEETING_KEYS.mark]) {
  assert.match(keys, /^(Ctrl|Alt|Shift)(\+(Ctrl|Alt|Shift))*\+(F\d+|[A-Z])$/);
}
// No key is offered for both.
assert.ok(
  !MEETING_KEYS.record.some((r) =>
    MEETING_KEYS.mark.some((m) => sameKeys(r, m)),
  ),
);

// A key set earlier stays listed, last; one of the offered ones is not
// listed twice however it was written.
assert.deepEqual(keyChoices(MEETING_KEYS.record, "ctrl+alt+r"), [
  ...MEETING_KEYS.record,
]);
assert.deepEqual(keyChoices(MEETING_KEYS.record, "Ctrl+Shift+F12"), [
  ...MEETING_KEYS.record,
  "Ctrl+Shift+F12",
]);
// Nothing set: only the offered ones.
assert.deepEqual(keyChoices(MEETING_KEYS.mark, " "), [...MEETING_KEYS.mark]);

console.log("keys: ok");
