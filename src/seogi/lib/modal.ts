// What every question or panel opened over a screen does with the keyboard:
// Tab goes round inside it, Escape closes it (and nothing behind it), and
// closing gives the keyboard back to what had it.

import { useEffect, useRef, useState, type RefObject } from "react";

const CAN_FOCUS =
  "a[href], button, input, select, textarea, [tabindex]:not([tabindex='-1'])";

/** The key whose menu is open: a dialog chosen from a menu gives the
 *  keyboard back to that key, as the menu itself is gone by then. */
const MENU_KEY = '[aria-haspopup="menu"][aria-expanded="true"]';

/** The dialogs open now, the last on top: only that one takes the keys. */
const open: symbol[] = [];

/** For the dialog's own component: `panel` is the box Tab stays in. */
export function useModal(
  panel: RefObject<HTMLElement | null>,
  onClose: () => void,
) {
  // Read while it is first drawn: by the first effect the dialog's own key
  // has the keyboard (autoFocus), and the menu it came from is gone.
  const [before] = useState(
    () => document.querySelector(MENU_KEY) ?? document.activeElement,
  );
  const close = useRef(onClose);
  close.current = onClose;

  useEffect(() => {
    const me = Symbol();
    open.push(me);
    const onKey = (event: KeyboardEvent) => {
      if (open[open.length - 1] !== me) return;
      // A Korean syllable still being put together takes the key itself.
      if (event.isComposing) return;
      if (event.key === "Escape") {
        // Nor the dialog under this one, which listens in the same place.
        event.stopImmediatePropagation();
        close.current();
      }
      const box = panel.current;
      if (event.key !== "Tab" || !box) return;
      const keys = [...box.querySelectorAll<HTMLElement>(CAN_FOCUS)].filter(
        (key) => !key.matches(":disabled") && key.getClientRects().length > 0,
      );
      const now = document.activeElement;
      const way = event.shiftKey
        ? Node.DOCUMENT_POSITION_PRECEDING
        : Node.DOCUMENT_POSITION_FOLLOWING;
      const more =
        now !== null &&
        box.contains(now) &&
        keys.some((key) => now.compareDocumentPosition(key) & way);
      if (more) return;
      event.preventDefault();
      keys[event.shiftKey ? keys.length - 1 : 0]?.focus();
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      open.splice(open.indexOf(me), 1);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [panel]);

  useEffect(
    () => () => {
      // Not when something else took it since, as a box to type in does.
      const now = document.activeElement;
      if (now && now !== document.body && now.isConnected) return;
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    },
    [before],
  );
}
