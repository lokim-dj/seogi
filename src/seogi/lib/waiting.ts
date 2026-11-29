// Whether a meeting is still waiting for its minutes or has stopped.

/** Whether the minutes of a transcribed meeting were tried and stopped:
 *  nothing tries again until the user asks, so the meeting must not read as
 *  waiting (#140). Read from the state the queue writes (app/queue.rs): the
 *  meeting stays `transcribed` with its error kept, and `retry_at_ms` is 0
 *  once nothing is waiting for another try. */
export function minutesStopped(meeting: {
  status: string;
  error?: string | null;
  retry_at_ms?: number | null;
}): boolean {
  return (
    meeting.status === "transcribed" &&
    !!meeting.error &&
    (meeting.retry_at_ms ?? 0) === 0
  );
}

/** Which words say why there are no minutes, a key under `trouble.`, or ""
 *  for none. A limit that stopped (a paid key's) is not waited out, so its
 *  words do not promise the minutes once it lifts. */
export function troubleWord(meeting: {
  status: string;
  error?: string | null;
  retry_at_ms?: number | null;
}): string {
  if (!meeting.error) return "";
  if (meeting.error === "summary_limit" && minutesStopped(meeting))
    return "summary_limit_stopped";
  return meeting.error;
}
