// Whether a meeting is still waiting for its minutes or has stopped.

/** Whether the minutes of a transcribed meeting were tried many times and
 *  stopped: nothing tries again until the user asks, so the meeting must
 *  not read as waiting (#140). */
export function minutesStopped(meeting: {
  status: string;
  error?: string | null;
}): boolean {
  return (
    meeting.status === "transcribed" && meeting.error === "summary_stopped"
  );
}
