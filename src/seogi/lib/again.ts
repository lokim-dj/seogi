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
