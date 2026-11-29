// What can be tried again for a meeting that has no minutes and is not on
// its way to them: transcribing it from the original recording, or writing
// the minutes from the lines already transcribed (issue #139). The original
// recording is never touched either way.

import type { Meeting } from "@/bindings";

/** Which way to try again a meeting with no minutes offers. */
export function whatAgain(meeting: Pick<Meeting, "status" | "transcript">): {
  speech: boolean;
  minutes: boolean;
} {
  // Being recorded, waiting its turn or worked on: the minutes are coming.
  const settled =
    meeting.status === "failed" ||
    meeting.status === "transcribed" ||
    meeting.status === "done";
  if (!settled) return { speech: false, minutes: false };
  const heard = (meeting.transcript?.segments.length ?? 0) > 0;
  return { speech: !heard, minutes: heard };
}

/** Which words say why there are no minutes, a key under `minutes.`. Read
 *  from the state the queue writes (app/queue.rs): a meeting whose minutes
 *  failed stays `transcribed` with its error kept, waiting for `retry_at_ms`;
 *  once that is 0 it has been given up on. Only a recording that could not
 *  be read or was too short becomes `failed`. */
export function noMinutesWord(
  meeting: Pick<Meeting, "status" | "transcript" | "error" | "retry_at_ms">,
): "rewriting" | "speechFailed" | "minutesFailed" | "notReady" {
  if (meeting.status === "working") return "rewriting";
  const offer = whatAgain(meeting);
  if (meeting.status === "failed") {
    if (offer.speech) return "speechFailed";
    if (offer.minutes) return "minutesFailed";
  }
  const gaveUp =
    meeting.status === "transcribed" &&
    !!meeting.error &&
    (meeting.retry_at_ms ?? 0) === 0;
  if (gaveUp && offer.minutes) return "minutesFailed";
  return "notReady";
}
