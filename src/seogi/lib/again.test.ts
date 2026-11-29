// bun src/seogi/lib/again.test.ts

import assert from "node:assert/strict";
import type { Meeting } from "@/bindings";
import { noMinutesWord, whatAgain } from "./again";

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

// What the sheet says where the minutes would be, from the state the queue
// really writes (app/queue.rs): a meeting whose minutes failed stays
// "transcribed" with the error kept, and is given up on once retry_at_ms is 0.
const said = (
  status: Meeting["status"],
  lines: number | null,
  error = "",
  retry_at_ms = 0,
) => noMinutesWord({ ...meeting(status, lines), error, retry_at_ms });
// Given up on writing the minutes: say they could not be written.
assert.equal(
  said("transcribed", 3, "summary_model_refused", 0),
  "minutesFailed",
);
// Failed, but tried again later: still waiting, not given up.
assert.equal(
  said("transcribed", 3, "summary_model", Date.now() + 60_000),
  "notReady",
);
// Waiting for a way to write them (no model signed in): it comes on its own.
assert.equal(
  said("transcribed", 3, "summary_unavailable", Date.now() + 60_000),
  "notReady",
);
// Transcribed and not tried yet: waiting.
assert.equal(said("transcribed", 3), "notReady");
// Could not be transcribed.
assert.equal(said("failed", null, "cannot_decode"), "speechFailed");
// Being worked on.
assert.equal(said("working", 3), "rewriting");
assert.equal(said("queued", null), "notReady");
console.log("again: ok");
