// The meeting report ("회의 보고서"): what goes in it, taken from the
// minutes and the transcript alone. Page 1 is the one-page summary; then the
// tasks, the design choices when options were compared, the story of the
// meeting, and a few lines as they were said. It is
// meant to be read by someone who was not there, so it stays short: every
// part has a cap, and what is cut is marked with "…". Nothing is written
// anew — no model is asked — and a line quoted from the transcript keeps
// every word as it is; at most the ends of a long line are left off.

import type { Entry, Meeting, MinutesSection, Segment } from "@/bindings";
import { isDecisions, shorten } from "./card";
import { choiceOf, isChoices } from "./choices";
import { doubted, faintly, settled } from "./doubts";
import { sideOf, taskLine, titleNeeded } from "./tasks";
import { pieces } from "./wordfix";

/** The most tasks listed; the rest are counted ("외 N건"). */
export const TASKS_MAX = 16;
/** The longest task, in letters, before it is cut with "…". */
export const TASK_TEXT_MAX = 90;
/** The longest owner or due date in the table. */
export const TASK_NOTE_MAX = 24;
/** The most rows of design choices; the rest are counted. */
export const CHOICES_MAX = 12;
/** The most parts of the story. */
export const STORY_PARTS_MAX = 8;
/** The longest paragraph of the story, in letters. */
export const STORY_TEXT_MAX = 220;
/** The most lines as said. The report takes up to this many from what the
 *  minutes cite (tasks, decisions, then the story and the rest), and fewer
 *  only when the minutes point at fewer: no line is quoted unasked. */
export const KEY_LINES_MAX = 12;
/** The longest speaker's name beside a line, in letters. */
export const SPEAKER_MAX = 16;
/** The longest line as said, in letters; a longer one keeps the part
 *  around what the minutes quote, its other ends left off with "…". */
export const KEY_LINE_MAX = 120;
/** Lines shorter than this say too little alone ("네, 맞습니다"). */
export const KEY_LINE_SHORTEST = 8;
/** The most names in the header; the rest are counted. */
export const PEOPLE_MAX = 8;

const ELLIPSIS = "…";

/** What the report needs from the screens' words. */
export interface ReportWords {
  untitled: string;
  /** "도하린 고객" from a customer's name. */
  customer: (name: string) => string;
  /** A speaker's name as shown ("화자 2" → "말한 사람 2"). */
  speaker: (name: string) => string;
}

export interface ReportTask {
  text: string;
  who: string;
  due: string;
  ms: number | null;
  /** Marked "확인 필요": the checks doubt it, or no moment backs it. */
  flagged: boolean;
  done: boolean;
}

export interface ReportTaskGroup {
  /** Shown only when it is needed to say whose tasks they are. */
  title: string | null;
  tasks: ReportTask[];
}

/** One area where options were compared (#239). */
export interface ReportChoice {
  area: string;
  /** "정함: 3번", "미정: 정하지 않음", as the minutes write it. */
  status: string;
  decided: boolean;
  /** The words it rests on, as transcribed. */
  quote: string;
  ms: number | null;
  /** Marked "확인 필요". */
  flagged: boolean;
}

export interface ReportStoryPart {
  title: string;
  text: string;
  ms: number | null;
}

/** Why a line as said is in the report. */
export type KeyReason = "task" | "decision" | "story" | "minutes";

export interface KeyLine {
  ms: number;
  speaker: string;
  /** The words as the transcript has them (with the user's fixes), at most
   *  with "…" where a long line's ends are left off. */
  text: string;
  why: KeyReason;
}

export interface Report {
  title: string;
  /** The customer, when the meeting has one. */
  customer: string | null;
  startedAtMs: number;
  durationMs: number;
  place: string;
  people: string[];
  /** Names left out of the header for room. */
  morePeople: number;
  /** Null when the minutes have no tasks: the part is left out. */
  tasks: { groups: ReportTaskGroup[]; more: number } | null;
  /** Null when no options were compared: the part is left out. */
  choices: { rows: ReportChoice[]; more: number } | null;
  /** Null when the minutes tell no story. */
  story: { parts: ReportStoryPart[]; more: number } | null;
  /** Empty when nothing in the minutes points at a line. */
  lines: KeyLine[];
}

/** Letters as people count them (code points). */
const letters = (text: string) => Array.from(text);

/** Spaces and line breaks run together: the report sets running text. */
const flat = (text: string) => text.replace(/\s+/g, " ").trim();

/**
 * A paragraph cut to `max` letters: at the end of a sentence when one ends
 * in the last half, else on a word's end, and "…" where it was cut.
 */
export function trimParagraph(text: string, max: number): string {
  const all = letters(flat(text));
  if (all.length <= max) return all.join("");
  const head = all.slice(0, max - 1).join("");
  const ends = [...head.matchAll(/[.!?。](?=\s)/g)];
  for (let index = ends.length - 1; index >= 0; index--) {
    const kept = head.slice(0, ends[index].index! + 1);
    if (letters(kept).length >= max * 0.5) return `${kept} ${ELLIPSIS}`;
  }
  return shorten(all.join(""), max);
}

/**
 * A line as said, kept whole when it is at most `max` letters. A longer one
 * keeps a window of its words around `quote` (the part the minutes cite;
 * the start when it is not found), with "…" for each end left off. The
 * words themselves are never changed: what is kept is a piece of `text`.
 */
export function trimQuote(text: string, quote: string, max: number): string {
  const all = letters(text.trim());
  if (all.length <= max) return all.join("");
  const room = max - 2; // with an ellipsis at both ends
  const wanted = quote.trim();
  const found = wanted ? all.join("").indexOf(wanted) : -1;
  // The quote's place in letters, not in UTF-16 units.
  const at = found < 0 ? 0 : letters(all.join("").slice(0, found)).length;
  const length = found < 0 ? 0 : letters(wanted).length;
  // A little of what comes before the quote, so it reads as part of the line.
  const before = length >= room ? 0 : Math.floor((room - length) / 3);
  let start = Math.max(0, Math.min(at - before, all.length - room));
  let end = start === 0 ? max - 1 : Math.min(all.length, start + room);
  if (start > 0 && end === all.length) {
    start = all.length - (max - 1);
  }
  // Begin and end on a word when a space is near and the quote stays in.
  if (start > 0) {
    const space = all.slice(start, start + 10).indexOf(" ");
    if (space >= 0 && start + space + 1 <= at) start += space + 1;
  }
  if (end < all.length) {
    const space = all.slice(start, end).lastIndexOf(" ");
    if (space > (end - start) * 0.6 && start + space >= at + length) {
      end = start + space;
    }
  }
  const kept = all.slice(start, end).join("").trim();
  return `${start > 0 ? ELLIPSIS : ""}${kept}${end < all.length ? ELLIPSIS : ""}`;
}

/** A line of the transcript as the screen reads it: with the user's
 *  fixes, word by word or whole. */
export const lineText = (line: Segment) =>
  pieces(line)
    .map((piece) => piece.text)
    .join("");

const firstMs = (entry: { sources: { ms: number }[] }) =>
  entry.sources.length > 0
    ? Math.min(...entry.sources.map((source) => source.ms))
    : null;

/** Quotes compared without spaces and marks, as the minutes copy them
 *  loosely. */
const bare = (text: string) => text.replace(/[\s.,!?·…"'「」『』“”‘’()-]/g, "");

/**
 * The line of the transcript a cited moment points at: one that holds the
 * moment and says the quote, else one that says the quote within a minute,
 * else the one that holds the moment.
 */
export function lineAt(
  segments: Segment[],
  source: { ms: number; quote: string },
): Segment | null {
  const quote = bare(source.quote);
  const says = (line: Segment) =>
    quote.length > 0 && bare(lineText(line)).includes(quote);
  const holds = (line: Segment) =>
    line.start_ms - 500 <= source.ms && source.ms <= line.end_ms + 500;
  const near = segments.filter(
    (line) => Math.abs(line.start_ms - source.ms) <= 60_000 || holds(line),
  );
  const distance = (line: Segment) => Math.abs(line.start_ms - source.ms);
  const closest = (lines: Segment[]) =>
    lines.reduce<Segment | null>(
      (best, line) => (!best || distance(line) < distance(best) ? line : best),
      null,
    );
  return (
    closest(near.filter((line) => holds(line) && says(line))) ??
    closest(near.filter(says)) ??
    closest(segments.filter(holds))
  );
}

/**
 * The lines as said that the report quotes: first the lines the tasks and
 * the decisions rest on, taking turns, then the story's and the rest of the
 * minutes',
 * until `KEY_LINES_MAX`; in the order they were said. Lines too short to
 * say anything alone are passed over; nothing is picked that the minutes do
 * not point at.
 */
export function keyLines(meeting: Meeting, words: ReportWords): KeyLine[] {
  const transcript = meeting.transcript;
  const segments = transcript?.segments ?? [];
  const minutes = meeting.minutes?.[0];
  if (!minutes || segments.length === 0) return [];
  const sections = minutes.sections ?? [];

  type Cited = { ms: number; quote: string; why: KeyReason };
  const cites = (entries: { sources: Entry["sources"] }[], why: KeyReason) =>
    entries.flatMap((entry) =>
      entry.sources.map((source): Cited => ({ ...source, why })),
    );
  const tasks = cites(
    sections
      .filter((section) => section.kind === "actions")
      .flatMap((section) => section.entries),
    "task",
  );
  const decisions = cites(
    sections.filter(isDecisions).flatMap((section) => section.entries),
    "decision",
  );
  // Tasks and decisions take turns, so many tasks do not crowd out every
  // decision; then the story's lines and the rest of the minutes'.
  const cited: Cited[] = [];
  for (let at = 0; at < Math.max(tasks.length, decisions.length); at++) {
    if (at < tasks.length) cited.push(tasks[at]);
    if (at < decisions.length) cited.push(decisions[at]);
  }
  cited.push(
    ...cites(minutes.story ?? [], "story"),
    ...cites(
      sections
        .filter(
          (section) => section.kind !== "actions" && !isDecisions(section),
        )
        .flatMap((section) => section.entries),
      "minutes",
    ),
  );

  const names = new Map(
    (transcript?.speakers ?? []).map((speaker) => [speaker.id, speaker.name]),
  );
  const picked = new Map<Segment, { quote: string; why: KeyReason }>();
  const said = new Set<string>();
  for (const source of cited) {
    if (picked.size >= KEY_LINES_MAX) break;
    const line = lineAt(segments, source);
    if (!line || picked.has(line)) continue;
    const text = flat(lineText(line));
    // A line said again word for word is quoted once.
    if (letters(text).length < KEY_LINE_SHORTEST || said.has(text)) continue;
    said.add(text);
    picked.set(line, { quote: source.quote, why: source.why });
  }
  return [...picked]
    .sort(([a], [b]) => a.start_ms - b.start_ms)
    .map(([line, { quote, why }]) => ({
      ms: line.start_ms,
      speaker: shorten(
        words.speaker(names.get(line.speaker) ?? `화자 ${line.speaker}`),
        SPEAKER_MAX,
      ),
      text: trimQuote(flat(lineText(line)), flat(quote), KEY_LINE_MAX),
      why,
    }));
}

/** The people of a meeting, whose names a task line may leave out. */
const peopleOf = (meeting: Meeting) => [
  ...(meeting.people ?? []),
  ...(meeting.transcript?.speakers ?? []).map((speaker) => speaker.name),
];

/** Who was there: the names the meeting was given, else the speakers who
 *  spoke, by the names they were given. */
function attendees(meeting: Meeting, words: ReportWords): string[] {
  const given = (meeting.people ?? [])
    .map((name) => name.trim())
    .filter(Boolean);
  if (given.length > 0) return [...new Set(given)];
  const spoke = new Set(
    (meeting.transcript?.segments ?? []).map((l) => l.speaker),
  );
  return (meeting.transcript?.speakers ?? [])
    .filter((speaker) => spoke.has(speaker.id))
    .map((speaker) => words.speaker(speaker.name));
}

function tasksOf(meeting: Meeting, words: ReportWords): Report["tasks"] {
  const sections = meeting.minutes?.[0]?.sections ?? [];
  const order = { us: 0, customer: 1, them: 1 } as const;
  const groups = sections
    .filter(
      (section) => section.kind === "actions" && section.entries.length > 0,
    )
    .map((section, index) => ({ section, index, side: sideOf(section) }))
    .sort(
      (a, b) =>
        (a.side ? order[a.side] : 2) - (b.side ? order[b.side] : 2) ||
        a.index - b.index,
    );
  if (groups.length === 0) return null;
  const names = peopleOf(meeting);
  let room = TASKS_MAX;
  let more = 0;
  const out: ReportTaskGroup[] = [];
  for (const { section } of groups) {
    const kept = section.entries.slice(0, room);
    more += section.entries.length - kept.length;
    room -= kept.length;
    if (kept.length === 0) continue;
    out.push({
      title: titleNeeded(section, groups.length) ? section.title.trim() : null,
      tasks: kept.map((entry) => taskOf(section, entry, names, words)),
    });
  }
  return { groups: out, more };
}

/** The checks doubt it, or no moment backs it, and the user has not said it
 *  is right. */
const isFlagged = (entry: Entry) =>
  doubted(entry) ||
  faintly(entry) ||
  (firstMs(entry) === null && !settled(entry));

function taskOf(
  section: MinutesSection,
  entry: Entry,
  names: string[],
  words: ReportWords,
): ReportTask {
  const { who, text } = taskLine(section, entry, names);
  return {
    text: shorten(flat(text).replace(/\.$/, ""), TASK_TEXT_MAX),
    who: who ? shorten(words.speaker(who), TASK_NOTE_MAX) : "",
    due: shorten(flat(entry.due), TASK_NOTE_MAX),
    ms: firstMs(entry),
    flagged: isFlagged(entry),
    done: Boolean(entry.done),
  };
}

function choicesOf(meeting: Meeting): Report["choices"] {
  const entries = (meeting.minutes?.[0]?.sections ?? [])
    .filter(isChoices)
    .flatMap((section) => section.entries);
  if (entries.length === 0) return null;
  const rows = entries.slice(0, CHOICES_MAX).map((entry): ReportChoice => {
    const choice = choiceOf(flat(entry.text));
    return {
      area: shorten(choice.area, 40),
      status: shorten(choice.status, TASK_TEXT_MAX),
      decided: choice.decided,
      quote: shorten(flat(entry.sources[0]?.quote ?? ""), KEY_LINE_MAX),
      ms: firstMs(entry),
      flagged: isFlagged(entry),
    };
  });
  return { rows, more: entries.length - rows.length };
}

function storyOf(meeting: Meeting): Report["story"] {
  const minutes = meeting.minutes?.[0];
  const parts = (minutes?.story ?? [])
    .map((part) => ({
      title: shorten(flat(part.title), 60),
      text: trimParagraph(part.text, STORY_TEXT_MAX),
      ms: firstMs(part),
    }))
    .filter((part) => part.text);
  if (parts.length > 0) {
    return {
      parts: parts.slice(0, STORY_PARTS_MAX),
      more: Math.max(0, parts.length - STORY_PARTS_MAX),
    };
  }
  // Minutes from before the story was told: their summary, as one part.
  const summary = trimParagraph(minutes?.summary ?? "", STORY_TEXT_MAX * 2);
  return summary
    ? { parts: [{ title: "", text: summary, ms: null }], more: 0 }
    : null;
}

/** What the report holds for `meeting`, as it stands now (with the user's
 *  edits and the speakers' names). */
export function reportOf(meeting: Meeting, words: ReportWords): Report {
  const people = attendees(meeting, words);
  const customer = (meeting.customer ?? "").trim();
  return {
    title: shorten(flat(meeting.title) || words.untitled, 60),
    customer: customer ? words.customer(customer) : null,
    startedAtMs: meeting.started_at_ms,
    durationMs: meeting.duration_ms,
    place: flat(meeting.place ?? ""),
    people: people.slice(0, PEOPLE_MAX),
    morePeople: Math.max(0, people.length - PEOPLE_MAX),
    tasks: tasksOf(meeting, words),
    choices: choicesOf(meeting),
    story: storyOf(meeting),
    lines: keyLines(meeting, words),
  };
}
