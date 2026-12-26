// Reading something slow without piling reads up: what is ready on this
// computer starts two command-line tools and may ask the keychain.

/** `read`, one at a time. Asked for while one is under way, it is read once
 *  more after that one, whose answer may be from before whatever changed;
 *  everyone who asked meanwhile shares that read. So answers come in the
 *  order they were asked for, and the last one is the newest. */
export function oneAtATime(read: () => Promise<void>): () => Promise<void> {
  let going: Promise<void> | null = null;
  let next: Promise<void> | null = null;
  const start = () => {
    going = read().finally(() => {
      going = null;
    });
    return going;
  };
  return () => {
    if (next) return next;
    if (!going) return start();
    next = going
      .catch(() => {})
      .then(() => {
        next = null;
        return start();
      });
    return next;
  };
}

/** The least time between two looks at what is ready made only because the
 *  window came back: while something is missing, and while nothing is (a
 *  plan may have been signed out meanwhile). */
export const LOOK_GAP_MS = 60_000;
export const READY_GAP_MS = 10 * 60_000;

/** The window came back: how long until what is ready is looked at again,
 *  0 for now. While something is missing a look too soon is put off to the
 *  end of the gap, once, so a sign-in just finished elsewhere still shows;
 *  `null` when there is no need. */
export function lookIn(
  somethingMissing: boolean,
  lookedAt: number,
  now: number,
): number | null {
  const since = now - lookedAt;
  // A clock set back must not keep it from looking.
  if (since < 0) return 0;
  if (!somethingMissing) return since >= READY_GAP_MS ? 0 : null;
  return Math.max(0, LOOK_GAP_MS - since);
}
