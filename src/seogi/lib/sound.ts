// Whether a meeting has a recording to hear, and times worth showing.
//
// A meeting brought in as another app's transcript (#216) has only that
// `.txt`: nothing to play, so the keys that play are hidden or greyed. Its
// lines keep the times the other app wrote (Clova Note's export has them),
// shown as plain times; text that came without times has none to show.

import type { Meeting } from "@/bindings";

/** What `Transcript::model` says for words brought in without times
 *  (`text_in::MODEL_PLAIN` in the backend). */
export const UNTIMED_TEXT_MODEL = "text:plain";

/** Whether the meeting has a recording; a `.txt` brought in has none. */
export function hasRecording(meeting: Pick<Meeting, "audio_file">): boolean {
  return !/\.txt$/i.test(meeting.audio_file);
}

/** Whether the transcript came from another app's text. */
export function fromText(meeting: Pick<Meeting, "transcript">): boolean {
  return meeting.transcript?.model.startsWith("text:") ?? false;
}

/** Whether the lines' times say when they were said. */
export function hasTimes(meeting: Pick<Meeting, "transcript">): boolean {
  return meeting.transcript?.model !== UNTIMED_TEXT_MODEL;
}

/** What the screen can do with a meeting's moments: hear them, show them. */
export interface Sound {
  audio: boolean;
  times: boolean;
}

export function soundOf(
  meeting: Pick<Meeting, "audio_file" | "transcript">,
): Sound {
  return { audio: hasRecording(meeting), times: hasTimes(meeting) };
}
