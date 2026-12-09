// Finding words in the meeting that is open: the minutes and everything
// folded under them, the transcript first among it. Every place is marked
// as it is typed; Enter goes to the next, opening the fold it is in.

import { useEffect, useRef, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { CloseIcon, DownIcon, SearchIcon } from "../../components/icons";
import { NS } from "../../i18n";

/** Asks the open meeting to find in itself (편집 › 찾기 in the menu bar). */
export const FIND_HERE_EVENT = "seogi-find-here";

/** Words in keys and folds' titles are not what is looked for. */
const SKIP = "button, summary, input, textarea, select, script, style";

/** What a block is: text in different ones is never one match. */
const BLOCK = "p, div, li, h1, h2, h3, h4, h5, h6, section, article, details";

interface Piece {
  node: Text;
  /** Where its text starts in the joined text. */
  at: number;
}

/** Every place `words` are in the text under `root`, as ranges, in the
 *  order they are read. Case does not matter, nor how Korean letters are
 *  stored (put together, or apart). */
export function findIn(root: HTMLElement, words: string): Range[] {
  const wanted = words.trim();
  if (!wanted) return [];
  const pieces: Piece[] = [];
  let joined = "";
  let lastBlock: Element | null = null;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) =>
      node.parentElement?.closest(SKIP)
        ? NodeFilter.FILTER_REJECT
        : NodeFilter.FILTER_ACCEPT,
  });
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node as Text;
    if (!text.data) continue;
    const block = text.parentElement?.closest(BLOCK) ?? null;
    // A break between blocks, so words never run from one into the next.
    if (lastBlock && block !== lastBlock) joined += "\n";
    lastBlock = block;
    const lower = text.data.toLowerCase();
    pieces.push({ node: text, at: joined.length });
    // Lower case keeps the length for Korean and nearly everything; where
    // it would not, the text is matched as it is.
    joined += lower.length === text.data.length ? lower : text.data;
  }

  const forms = [
    ...new Set([
      wanted.normalize("NFC").toLowerCase(),
      wanted.normalize("NFD").toLowerCase(),
    ]),
  ];
  const starts: { at: number; length: number }[] = [];
  for (const form of forms) {
    for (
      let at = joined.indexOf(form);
      at >= 0;
      at = joined.indexOf(form, at + form.length)
    ) {
      starts.push({ at, length: form.length });
    }
  }
  starts.sort((a, b) => a.at - b.at);

  const pointAt = (offset: number, end: boolean) => {
    // The last piece starting at or before the offset (on an end, before).
    let low = 0;
    let high = pieces.length - 1;
    while (low < high) {
      const mid = (low + high + 1) >> 1;
      const at = pieces[mid].at;
      if (end ? at < offset : at <= offset) low = mid;
      else high = mid - 1;
    }
    const piece = pieces[low];
    return {
      node: piece.node,
      offset: Math.min(offset - piece.at, piece.node.data.length),
    };
  };

  return starts.map(({ at, length }) => {
    const start = pointAt(at, false);
    const end = pointAt(at + length, true);
    const range = document.createRange();
    range.setStart(start.node, start.offset);
    range.setEnd(end.node, end.offset);
    return range;
  });
}

/** The CSS highlights, where the web view has them (Safari 17.2 and later,
 *  WebView2); without them the place gone to is still shown. */
function paint(all: Range[], now: Range | null) {
  const marks = (globalThis as { CSS?: { highlights?: HighlightRegistry } }).CSS
    ?.highlights;
  if (!marks || typeof Highlight === "undefined") return;
  if (all.length) marks.set("seogi-find", new Highlight(...all));
  else marks.delete("seogi-find");
  if (now) marks.set("seogi-find-now", new Highlight(now));
  else marks.delete("seogi-find-now");
}

/** The boxes that scroll around `element`, the nearest first. */
function scrollers(element: Element): HTMLElement[] {
  const out: HTMLElement[] = [];
  for (let box = element.parentElement; box; box = box.parentElement) {
    const { overflowY } = getComputedStyle(box);
    if (
      (overflowY === "auto" || overflowY === "scroll") &&
      box.scrollHeight > box.clientHeight
    )
      out.push(box);
  }
  return out;
}

/** Shows the range: opens the folds it is in and brings the words
 *  themselves to the middle of each box they scroll in (a paragraph can be
 *  taller than the window). */
function goTo(range: Range) {
  const element = range.startContainer.parentElement;
  if (!element) return;
  for (
    let fold = element.closest("details");
    fold;
    fold = fold.parentElement?.closest("details") ?? null
  ) {
    if (!fold.open) fold.open = true;
  }
  const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const boxes = scrollers(element);
  boxes.forEach((box, at) => {
    const words = range.getBoundingClientRect();
    const view = box.getBoundingClientRect();
    const by = words.top + words.height / 2 - (view.top + view.height / 2);
    // The inner boxes at once, so the outer one is measured where they end.
    const last = at === boxes.length - 1;
    box.scrollBy({ top: by, behavior: last && !still ? "smooth" : "auto" });
  });
}

/** Where the place `before` was, among `ranges` found again: the first at
 *  or after it, else the last. */
export function sameOrNext(ranges: Range[], before: Range | null): number {
  if (!before || !ranges.length) return 0;
  const at = ranges.findIndex(
    (range) => range.compareBoundaryPoints(Range.START_TO_START, before) >= 0,
  );
  return at >= 0 ? at : ranges.length - 1;
}

export function FindHere({
  root,
  ask,
  onClose,
}: {
  /** What is looked through. */
  root: RefObject<HTMLElement | null>;
  /** Grows each time finding is asked for again, to come back to the field. */
  ask: number;
  onClose: () => void;
}) {
  const { t } = useTranslation(NS);
  const field = useRef<HTMLInputElement | null>(null);
  const [words, setWords] = useState("");
  const [found, setFound] = useState<Range[]>([]);
  const [index, setIndex] = useState(0);
  // The place shown, kept as the meeting changes under it.
  const shown = useRef<Range | null>(null);

  useEffect(() => {
    field.current?.focus();
    field.current?.select();
  }, [ask]);

  // Found again as typed, and whenever the meeting's text changes under it.
  useEffect(() => {
    const sheet = root.current;
    if (!sheet) return;
    let frame = 0;
    // A change elsewhere in the meeting only marks again; the place shown
    // stays where the person is.
    const look = (before: Range | null) => {
      const ranges = findIn(sheet, words);
      const at = sameOrNext(ranges, before);
      shown.current = ranges[at] ?? null;
      setFound(ranges);
      setIndex(at);
      return ranges;
    };
    const first = look(null)[0];
    if (first) goTo(first);
    const watch = new MutationObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => look(shown.current));
    });
    watch.observe(sheet, {
      subtree: true,
      childList: true,
      characterData: true,
    });
    return () => {
      cancelAnimationFrame(frame);
      watch.disconnect();
    };
  }, [root, words]);

  const now = found[index] ?? null;
  useEffect(() => paint(found, now), [found, now]);

  // Nothing stays marked once finding closes.
  useEffect(() => () => paint([], null), []);

  const step = (by: number) => {
    if (!found.length) return;
    const next = (index + by + found.length) % found.length;
    shown.current = found[next];
    setIndex(next);
    goTo(found[next]);
  };

  return (
    <div className="flex items-center gap-1.5 flex-1 min-w-0 max-w-[440px]">
      <SearchIcon className="w-4 h-4 t3 flex-none" />
      <input
        ref={field}
        type="search"
        value={words}
        onChange={(event) => setWords(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") {
            event.preventDefault();
            step(event.shiftKey ? -1 : 1);
          } else if (event.key === "Escape") {
            event.preventDefault();
            onClose();
          }
        }}
        placeholder={t("minutes.findHere")}
        aria-label={t("minutes.findHere")}
        className="ul flex-1 min-w-0"
      />
      <span
        className="t3 text-[12.5px] tabular-nums flex-none min-w-[3.2em] text-right"
        aria-live="polite"
      >
        {words.trim()
          ? found.length
            ? t("minutes.findAt", { at: index + 1, n: found.length })
            : t("minutes.findNone")
          : null}
      </span>
      <button
        type="button"
        className="ib"
        aria-label={t("minutes.findPrev")}
        title={t("minutes.findPrev")}
        disabled={found.length === 0}
        onClick={() => step(-1)}
      >
        <DownIcon className="rotate-180" />
      </button>
      <button
        type="button"
        className="ib"
        aria-label={t("minutes.findNext")}
        title={t("minutes.findNext")}
        disabled={found.length === 0}
        onClick={() => step(1)}
      >
        <DownIcon />
      </button>
      <button
        type="button"
        className="ib"
        aria-label={t("band.findClose")}
        onClick={onClose}
      >
        <CloseIcon />
      </button>
    </div>
  );
}
