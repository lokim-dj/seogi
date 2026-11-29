// bun src/seogi/lib/again.test.ts

import assert from "node:assert/strict";
import type { Meeting } from "@/bindings";
import { whatAgain } from "./again";

const line = { start_ms: 0, end_ms: 1000, text: "네", speaker: 0 };
const meeting = (
  status: Meeting["status"],
  lines: number | null,
): Pick<Meeting, "status" | "transcript"> => ({
  status,
  transcript:
    lines === null
      ? null
      : ({
          segments: Array(lines).fill(line),
        } as unknown as Meeting["transcript"]),
});

// Could not be transcribed: transcribe again, nothing to write from.
assert.deepEqual(whatAgain(meeting("failed", null)), {
  speech: true,
  minutes: false,
});
// Transcribed, the minutes could not be written: write them again, or read
// what was transcribed.
assert.deepEqual(whatAgain(meeting("failed", 3)), {
  speech: false,
  minutes: true,
});
assert.deepEqual(whatAgain(meeting("transcribed", 3)), {
  speech: false,
  minutes: true,
});
// No speech found: transcribing again is the only way on.
assert.deepEqual(whatAgain(meeting("done", 0)), {
  speech: true,
  minutes: false,
});
// Under way: nothing to offer, it is coming.
for (const status of ["recording", "queued", "working"] as const) {
  assert.deepEqual(whatAgain(meeting(status, null)), {
    speech: false,
    minutes: false,
  });
}
console.log("again: ok");
