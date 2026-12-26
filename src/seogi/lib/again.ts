// What can be tried again for a meeting that has no minutes and is not on
// its way to them: transcribing it from the original recording, or writing
// the minutes from the lines already transcribed (issue #139). The original
// recording is never touched either way.

import type { Meeting, ReadPart } from "@/bindings";

/** Whether transcribing the recording again can only fail as it did. */
export function failsAgain(
  meeting: Pick<Meeting, "status"> & Partial<Pick<Meeting, "error">>,
): boolean {
  return (
    meeting.status === "failed" &&
    (meeting.error === "too_short" || meeting.error === "cannot_decode")
  );
}

/** Which way to try again a meeting with no minutes offers. */
export function whatAgain(
  meeting: Pick<Meeting, "status" | "transcript"> &
    Partial<Pick<Meeting, "error">>,
): {
  speech: boolean;
  minutes: boolean;
} {
  // Being recorded, waiting its turn or worked on: the minutes are coming.
  const settled =
    meeting.status === "failed" ||
    meeting.status === "transcribed" ||
    meeting.status === "done";
  if (!settled) return { speech: false, minutes: false };
  // Under a second of sound (app/recording.rs), or a file nothing here can
  // read (app/queue.rs): transcribing it again only fails the same way, so
  // there is nothing to offer.
  if (failsAgain(meeting)) return { speech: false, minutes: false };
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
    if (offer.speech || meeting.error === "cannot_decode")
      return "speechFailed";
    if (offer.minutes) return "minutesFailed";
  }
  const gaveUp =
    meeting.status === "transcribed" &&
    !!meeting.error &&
    (meeting.retry_at_ms ?? 0) === 0;
  if (gaveUp && offer.minutes) return "minutesFailed";
  return "notReady";
}

/** What a try-again key said, and the state it was said in. */
export type AgainNote = {
  id: string;
  note: string;
  /** The meeting's `queued_at_ms` when the key was pressed. */
  queuedAt: number;
  /** The key itself failed, so nothing was queued. */
  failed: boolean;
};

/** The note to show under the try-again keys, or "" once the meeting has
 *  moved on from the state it describes: "queued again" holds while the
 *  meeting is on its way (requeueing clears its error) and goes when it fails
 *  again; a note that the key failed holds while nothing has queued it since. */
export function againNote(
  said: AgainNote,
  meeting: Pick<Meeting, "id" | "status" | "error" | "queued_at_ms">,
): string {
  if (!said.note || said.id !== meeting.id) return "";
  if (said.failed)
    return (meeting.queued_at_ms ?? 0) === said.queuedAt ? said.note : "";
  const onItsWay = !meeting.error && meeting.status !== "failed";
  return onItsWay ? said.note : "";
}

/** Where minutes asked to be written again stand, while the old ones stay
 *  on the screen until the new ones are saved (#177, #210): waiting their
 *  turn, being written, failed and to be tried again later, or failed and
 *  given up on. "" when no rewrite is pending, or there are no old minutes
 *  (the "no minutes" lines say it then). */
export function rewriteState(
  meeting: Pick<Meeting, "status" | "error" | "retry_at_ms" | "minutes"> &
    Partial<Pick<Meeting, "rewrite_minutes">>,
): "" | "waiting" | "writing" | "retrying" | "failed" {
  if (!meeting.rewrite_minutes || (meeting.minutes?.length ?? 0) === 0)
    return "";
  if (meeting.status === "working") return "writing";
  if (meeting.status === "failed") return "failed";
  if (meeting.error)
    return (meeting.retry_at_ms ?? 0) > 0 ? "retrying" : "failed";
  return "waiting";
}

/** Where a draft of the minutes stands (#227): being checked against the
 *  transcript, waiting its turn, failed and to be tried again later, or
 *  failed and given up on. "" when the minutes are not a draft. */
export function draftState(
  meeting: Pick<Meeting, "status" | "error" | "retry_at_ms" | "minutes">,
): "" | "checking" | "waiting" | "retrying" | "failed" {
  if (!meeting.minutes?.[0]?.draft) return "";
  if (meeting.status === "working") return "checking";
  if (meeting.status === "failed") return "failed";
  if (meeting.error)
    return (meeting.retry_at_ms ?? 0) > 0 ? "retrying" : "failed";
  return "waiting";
}

type Parts = ReadPart[];

/** The stretch of the recording the minutes were read from so far (#227):
 *  from the start of the first part to the end of the last one read, or
 *  null when the minutes say nothing of their parts. */
export function readSpan(
  parts: Parts | undefined,
): { from: number; to: number } | null {
  const read = (parts ?? []).filter(
    (p) => p.state === "read" || p.state === "full",
  );
  if (read.length === 0) return null;
  return {
    from: Math.min(...read.map((p) => p.from_ms)),
    to: Math.max(...read.map((p) => p.to_ms)),
  };
}

/** The parts of the recording that could not be read, and those read but
 *  with as many items as a read may give (some may be missing). */
export function partsToSay(parts: Parts | undefined): {
  unread: Parts;
  full: Parts;
} {
  const all = parts ?? [];
  return {
    unread: all.filter((p) => p.state === "unread"),
    full: all.filter((p) => p.state === "full"),
  };
}
