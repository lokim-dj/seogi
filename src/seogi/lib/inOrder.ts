// The same question asked again before the first answer came can be answered
// out of order. The older answer is then of no use: it would undo the newer.

/**
 * Numbers the times something is asked. Call it when asking; what it returns
 * is called with the answer in hand, and says whether to use it: not when a
 * later question has been answered already.
 */
export function inOrder(): () => () => boolean {
  let asked = 0;
  let used = 0;
  return () => {
    const mine = ++asked;
    return () => {
      if (mine < used) return false;
      used = mine;
      return true;
    };
  };
}
