// bun src/seogi/lib/again.test.ts

import assert from "node:assert/strict";
import type { Meeting } from "@/bindings";
import {
  againNote,
  draftState,
  readSpan,
  partsToSay,
  noMinutesWord,
  rewriteState,
  whatAgain,
} from "./again";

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
// Too short to hold speech: transcribing it again would only fail again.
assert.deepEqual(
  whatAgain({ ...meeting("failed", null), error: "too_short" }),
  { speech: false, minutes: false },
);
// A file that could not be read may be read later (still being downloaded,
// locked, a full disk, ffmpeg installed since), and nothing tries it again
// by itself: the key is the only way on.
assert.deepEqual(
  whatAgain({ ...meeting("failed", null), error: "cannot_decode" }),
  { speech: true, minutes: false },
);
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

// The note under the keys belongs to the state it was said in: "queued
// again" holds while the meeting is on its way (requeue clears the error),
// and goes once it fails again; a note that the key itself failed holds only
// while nothing has queued the meeting since.
const queuedNote = {
  id: "a",
  note: "줄을 세웠습니다",
  queuedAt: 1,
  failed: false,
};
const at = (
  id: string,
  status: Meeting["status"],
  error: string,
  queued_at_ms: number,
) => againNote(queuedNote, { id, status, error, queued_at_ms });
assert.equal(at("a", "queued", "", 2), "줄을 세웠습니다");
assert.equal(at("a", "working", "", 2), "줄을 세웠습니다");
assert.equal(at("a", "transcribed", "", 2), "줄을 세웠습니다");
// Failed again: the note is gone.
assert.equal(at("a", "failed", "cannot_decode", 2), "");
assert.equal(at("a", "transcribed", "summary_model", 2), "");
// Another meeting.
assert.equal(at("b", "queued", "", 2), "");
const keyFailed = {
  id: "a",
  note: "하지 못했습니다",
  queuedAt: 1,
  failed: true,
};
assert.equal(
  againNote(keyFailed, {
    id: "a",
    status: "failed",
    error: "cannot_decode",
    queued_at_ms: 1,
  }),
  "하지 못했습니다",
);
assert.equal(
  againNote(keyFailed, {
    id: "a",
    status: "queued",
    error: "",
    queued_at_ms: 5,
  }),
  "",
);
console.log("again: ok");

// #210: minutes asked to be written again keep the old ones on the screen
// until the new ones are saved; the screen says where the rewrite stands.
const rewriting = (
  status: Meeting["status"],
  error = "",
  retry_at_ms = 0,
  rewrite_minutes = true,
  hasMinutes = true,
) =>
  rewriteState({
    status,
    error,
    retry_at_ms,
    rewrite_minutes,
    minutes: hasMinutes ? ([{}] as unknown as Meeting["minutes"]) : [],
  });
// Asked for: requeued as transcribed, its error cleared (app/library.rs).
assert.equal(rewriting("transcribed"), "waiting");
assert.equal(rewriting("queued"), "waiting");
assert.equal(rewriting("working"), "writing");
// Failed, to be tried again later.
assert.equal(
  rewriting("transcribed", "summary_offline", Date.now() + 60_000),
  "retrying",
);
// Failed and given up on: said in red, with the key to try again.
assert.equal(rewriting("transcribed", "summary_key", 0), "failed");
assert.equal(rewriting("failed", "summary_model", 0), "failed");
// Not asked for again, or no old minutes to keep: nothing to say here.
assert.equal(rewriting("done", "", 0, false), "");
assert.equal(rewriting("queued", "", 0, true, false), "");

// #227: a draft stands in for the minutes while they are checked; the
// screen says so, and where the checking stands.
const drafted = (
  status: Meeting["status"],
  error = "",
  retry_at_ms = 0,
  draft = true,
) =>
  draftState({
    status,
    error,
    retry_at_ms,
    minutes: [{ draft }] as unknown as Meeting["minutes"],
  });
assert.equal(drafted("working"), "checking");
assert.equal(drafted("transcribed"), "waiting");
assert.equal(
  drafted("transcribed", "summary_offline", Date.now() + 60_000),
  "retrying",
);
assert.equal(drafted("transcribed", "summary_key", 0), "failed");
assert.equal(drafted("done", "", 0, false), "");
assert.equal(draftState({ status: "working", error: "", minutes: [] }), "");
console.log("draft: ok");

// #227: a draft says how far the meeting was read, and the minutes say
// which part could not be read.
const parts = [
  { from_ms: 0, to_ms: 3_480_000, state: "read" as const },
  { from_ms: 3_400_000, to_ms: 7_000_000, state: "full" as const },
  { from_ms: 6_900_000, to_ms: 10_260_000, state: "waiting" as const },
];
assert.deepEqual(readSpan(parts), { from: 0, to: 7_000_000 });
assert.equal(readSpan([]), null);
assert.equal(readSpan(undefined), null);
assert.equal(readSpan([{ ...parts[2] }]), null);
const toSay = partsToSay([
  parts[0],
  parts[1],
  { ...parts[2], state: "unread" as const },
]);
assert.deepEqual(
  toSay.unread.map((p) => p.from_ms),
  [6_900_000],
);
assert.deepEqual(
  toSay.full.map((p) => p.from_ms),
  [3_400_000],
);
console.log("parts: ok");
