// The one-page summary ("한 장 요약"): what the summary shows, taken from
// the minutes alone. Nothing is made up and nothing is guessed at: a part
// the minutes have nothing for is left out, a line the checks doubt is not
// set down as a fact but goes to "확인 필요", and every line keeps the
// moment of the recording it rests on. It is not cut to fit one page
// (#260): every line of the minutes is in it, once, under the matter of
// the meeting it was said in.

import { hasTimes } from "./sound";
import type {
  CheckReason,
  Entry,
  Meeting,
  MinutesSection,
  TalkStats,
} from "@/bindings";
import { doubted, faintly, settled } from "./doubts";
import { shareBar, speakerTones } from "./speakers";
import { sideOf, taskLine } from "./tasks";

/** The most matters the strip of the meeting's flow names. */
const FLOW_MOST = 8;

/** `most` positions out of `count`, spread evenly, the first always in. */
function spread(count: number, most: number): number[] {
  return Array.from({ length: most }, (_, n) => Math.floor((n * count) / most));
}

/** The two shapes it is saved in: a phone picture 1080 wide, as long as
 *  it needs, and A4 pages, as many as it needs. */
export type CardFormat = "kakao" | "a4";

/** One line of the summary. */
export interface CardLine {
  text: string;
  /** Where in the recording it was said; null when the minutes cite none. */
  ms: number | null;
  /** Who and by when, for a task; the reason, for a line to check. */
  note: string;
  /** The checks doubt it: its time is drawn in red. */
  doubted: boolean;
  /** A line the summary cannot vouch for (a small doubt, or a task with no
   *  moment of the recording behind it): marked "확인 필요" where it
   *  stands. */
  flagged?: boolean;
}

/** What a line under a matter is, shown by its mark: settled, a figure or
 *  fact, what the other side wished, what they worried about, or not
 *  settled yet. */
export type ItemKind = "decided" | "fact" | "wish" | "worry" | "open";

export interface CardItem extends CardLine {
  kind: ItemKind;
}

/** A matter of the meeting and what came of it: the story's heading and
 *  paragraph, then every line of the minutes said about it. */
export interface CardTopic {
  /** Its number, the same as on the flow strip. */
  n: number;
  title: string;
  /** The story's paragraph; empty for a part of the minutes with no story. */
  text: string;
  /** The first moment it cites. */
  ms: number | null;
  items: CardItem[];
}

/** A part of the summary that lists lines. */
export interface CardList {
  title: string;
  lines: CardLine[];
}

/** The figures at the top: the budget drawn large when the minutes give
 *  one, and how much was settled, left open and to be done. */
export interface CardFigures {
  lead: { value: string; unit: string; line: CardLine } | null;
  decided: number;
  open: number;
  ours: number;
  theirs: number;
  /** Whether every task is known to be ours or theirs: the split is shown
   *  only then (a template's one "할 일" part says no side). */
  sided: boolean;
}

/** The story of the meeting along its length, from the minutes' own story
 *  parts and the moments they cite. */
export interface CardFlow {
  parts: { n: number; title: string; startMs: number; endMs: number }[];
  totalMs: number;
  /** Marks above the band: decisions (ink) and lines to check (red). */
  ticks: { ms: number; red: boolean }[];
}

export interface CardPerson {
  name: string;
  /** The speaker's tone (1 … 4), or null for a name the minutes know only
   *  from the meeting's people. */
  tone: number | null;
}

export interface CardShare {
  name: string;
  tone: number;
  percent: number;
}

export interface Card {
  title: string;
  sub: string | null;
  /** The kind of minutes (the template's name). */
  kind: string | null;
  startedAtMs: number;
  durationMs: number;
  people: CardPerson[];
  /** The minutes' summary in a sentence or two. */
  summary: string | null;
  /** Every line to be checked, shown or not: those the checks put to the
   *  person and the lines marked "확인 필요" where they stand. */
  checkCount: number;
  figures: CardFigures;
  flow: CardFlow | null;
  topics: CardTopic[];
  /** Lines that belong to no matter (no moment, or no story to put them
   *  under). */
  rest: CardItem[];
  /** Every group of tasks: ours first, then theirs, then the others. */
  tasks: CardList[];
  checks: CardList | null;
  /** Who talked how much; empty when fewer than two talked. */
  share: CardShare[];
}

/** What the card needs from the screens' words. */
export interface CardWords {
  untitled: string;
  /** "도하린 고객" from a customer's name. */
  customer: (name: string) => string;
  /** A speaker's name as shown ("화자 2" → "말한 사람 2"). */
  speaker: (name: string) => string;
  /** The reason a line is to be checked, in words. */
  reason: (reason: CheckReason) => string;
}

/** The longest title the masthead takes before it is cut with "…" (two
 *  lines of the large type). */
export const TITLE_MAX = 34;

/** `text` cut to `max` letters with "…", on a word's end when one is near. */
export function shorten(text: string, max: number): string {
  const letters = Array.from(text.trim());
  if (letters.length <= max) return letters.join("");
  const cut = letters.slice(0, max - 1).join("");
  const space = cut.lastIndexOf(" ");
  const kept = space >= max * 0.6 ? cut.slice(0, space) : cut;
  return `${kept.replace(/[\s,.·:;-]+$/, "")}…`;
}

/** A line as the card writes it: whole, without the sentence's last full
 *  stop. */
const tidy = (text: string) => text.trim().replace(/\.\s*$/, "");

const firstMs = (entry: Entry) =>
  entry.sources.length > 0
    ? Math.min(...entry.sources.map((source) => source.ms))
    : null;

/** Doubted, or with the small doubt the minutes show faintly: not set down
 *  on the card as decided or as a number. */
const unsure = (entry: Entry) => doubted(entry) || faintly(entry);
/** Put to the person first, under 확인 필요; a faint doubt (past the few
 *  put first) keeps its reasons but is marked where it stands instead. */
const putFirst = (entry: Entry) => doubted(entry) && !faintly(entry);
/** A task marked where it stands: a faint doubt, or no moment behind it
 *  that the user has not vouched for. */
const marked = (entry: Entry) =>
  faintly(entry) || (firstMs(entry) === null && !settled(entry));

/** One amount of money as said, whole: "4500만원", "1억 2천만 원",
 *  "3억 5000만원", "280만 원". Every number but the last ends in its unit,
 *  so the pattern reads a line only one way (no runaway backtracking). */
const MONEY =
  /(?=\d)(?:\d[\d,]*(?:\.\d+)?\s*(?:억|천만|만|천)\s*)*(?:\d[\d,]*(?:\.\d+)?\s*)?원/g;
/** How much of a line is read for its amount. */
export const MONEY_SPAN = 500;
/** A price per something ("평당 250만 원", "㎡당", "단가"): not the whole. */
const PER =
  /(?:평|㎡|m²|제곱미터|미터|m|개|장|대|명|시간|일|롤|박스)\s*당|단가/;
/** A range between two numbers: "4500~5000만원", "4천-5천만 원". */
const RANGE = /\d\s*(?:(?:억|천만|만|천)\s*)?(?:~|∼|〜|–|—|-|부터)\s*\d/;

/**
 * The one amount of money a line says, split for drawing large: "1억
 * 2천만 원" → "1억 2천" + "만 원". None when the line says no amount, more
 * than one ("5000만 원에서 4500만 원으로"), or a range: then which one
 * stands is not for the card to pick.
 */
export function moneyOf(said: string): { value: string; unit: string } | null {
  // A budget is said early in a line; a cap keeps the patterns short work.
  const text = said.slice(0, MONEY_SPAN);
  if (RANGE.test(text)) return null;
  const found = text.match(MONEY) ?? [];
  if (found.length !== 1) return null;
  const parts = [
    ...found[0].matchAll(/(\d[\d,]*(?:\.\d+)?)\s*(억|천만|만|천)?/g),
  ].map(([, digits, unit]) => ({ digits: grouped(digits), unit: unit ?? "" }));
  const last = parts[parts.length - 1];
  // "천만" is 천 of 만: the 천 stays with the number, the 만 goes to the unit.
  const tail =
    last.unit === "천만"
      ? { inValue: "천", unit: "만 원" }
      : last.unit === "천"
        ? { inValue: "천", unit: "원" }
        : { inValue: "", unit: last.unit ? `${last.unit} 원` : "원" };
  const value = [
    ...parts.slice(0, -1).map((part) => `${part.digits}${part.unit}`),
    `${last.digits}${tail.inValue}`,
  ].join(" ");
  return { value, unit: tail.unit };
}
/** Words that make an amount the whole of it: the budget, the total. Only a
 *  line that says one of them is drawn large: another amount in the budget
 *  part ("욕실 4500만 원") is one part of it, not the whole. */
const TOTAL = /예산|총액|총\s*공사비|전체\s*(?:금액|공사비)|합계/;
/** A number with what it counts: money, a size, an area, a share. */
const AMOUNT =
  /\d[\d,]*(?:\.\d+)?\s*(?:억|천만|만\s*원|만원|천\s*원|원|mm|밀리|cm|센티|미터|m²|㎡|평|%|퍼센트)/;

/** A heading that says its lines are not settled: "아직 안 정한 것",
 *  "결정 보류", "결정할 것", "합의 안 된 것", "결정 전", "미정". "안"
 *  counts only as its own word: "제안한 것", "안내한 것" are settled. */
const NOT_SETTLED =
  /보류|할\s*것|(?:^|\s)(?:안|못)\s*(?:된|한|정한|정해진)(?:\s|$)|않은|정하지|미정|아직|(?:결정|합의|확정)\s*전/;
type Heading = { key: string; title: string; kind?: string };
const isOpen = (section: Heading) =>
  section.key === "open" || NOT_SETTLED.test(section.title);
/** A part of the minutes that lists what was settled (not what is still open).
 *  The design choices ("시안 결정") hold open rows too: not this. */
export const isDecisions = (section: Heading) =>
  !isOpen(section) &&
  section.key !== "choices" &&
  (section.key === "decisions" ||
    /결정|정한|합의|약속한|확정/.test(section.title));
const isBudget = (section: Heading) =>
  section.key === "budget" || /예산|금액|비용/.test(section.title);
/** "4500" → "4,500": the digits as said, grouped. */
function grouped(digits: string): string {
  const [whole, part] = digits.replace(/,/g, "").split(".");
  const withCommas = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return part ? `${withCommas}.${part}` : withCommas;
}

/** A speaker's id → tone, the same as the minutes screen gives. */
function tonesOf(meeting: Meeting) {
  const transcript = meeting.transcript;
  const order = (transcript?.segments ?? []).map((line) => line.speaker);
  return speakerTones(
    [...(transcript?.speakers ?? []).map((speaker) => speaker.id), ...order],
    order,
  );
}

/** The people of a meeting, whose names a task line may leave out. */
const peopleOf = (meeting: Meeting) => [
  ...(meeting.people ?? []),
  ...(meeting.transcript?.speakers ?? []).map((speaker) => speaker.name),
];

/** What a line of `section` is, by its heading: the minutes' own parts
 *  have keys, a template's parts only titles. */
function kindOf(section: MinutesSection, entry: Entry): ItemKind {
  if (section.key === "choices") {
    // "거실 천장 — 정함: 1번", "주방 수납 — 미정: …"
    if (/미정|보류/.test(entry.text.split(":")[0])) return "open";
    if (/정함|확정/.test(entry.text.split(":")[0])) return "decided";
    return "fact";
  }
  if (isOpen(section)) return "open";
  if (isDecisions(section)) return "decided";
  if (section.kind === "quotes" || /우려|걱정/.test(section.title))
    return "worry";
  if (section.key === "requests" || /요청|바람|희망/.test(section.title))
    return "wish";
  return "fact";
}

/** The order the lines of a matter are read in: what was settled first,
 *  what is still open last. */
const KIND_ORDER: Record<ItemKind, number> = {
  decided: 0,
  fact: 1,
  wish: 2,
  worry: 3,
  open: 4,
};

/** Two lines that say the same, told apart from spaces and stops. */
const sameWords = (text: string) =>
  text.normalize("NFC").replace(/[\s.,·!?~]/g, "");

/** What the summary shows for `meeting`, from its minutes and `talk`. */
export function cardOf(
  meeting: Meeting,
  talk: TalkStats | null,
  words: CardWords,
): Card {
  // Text brought in without times (#216): its lines' times only keep them
  // in order, so the summary gives none.
  const timed = hasTimes(meeting);
  const at = (entry: Entry) => (timed ? firstMs(entry) : null);
  const minutes = meeting.minutes?.[0];
  const sections = minutes?.sections ?? [];

  // The masthead: the customer when the meeting has one, else its title.
  const customer = (meeting.customer ?? "").trim();
  const ownTitle = meeting.title.trim();
  const headline = customer
    ? words.customer(customer)
    : ownTitle || words.untitled;
  const subs = (customer ? [minutes?.title, ownTitle] : [minutes?.title])
    .map((text) => (text ?? "").trim())
    .filter((text) => text && text !== headline && text !== ownTitle);
  const sub =
    subs[0] ?? (customer && ownTitle && ownTitle !== headline ? ownTitle : "");

  // People: the speakers in their tones, else the meeting's names.
  const tones = tonesOf(meeting);
  const speakers = meeting.transcript?.speakers ?? [];
  const spoke = new Set(
    (meeting.transcript?.segments ?? []).map((line) => line.speaker),
  );
  const people: CardPerson[] =
    speakers.length > 0
      ? speakers
          .filter((speaker) => spoke.has(speaker.id))
          .map((speaker) => ({
            name: words.speaker(speaker.name),
            tone: tones.get(speaker.id) ?? null,
          }))
      : (meeting.people ?? [])
          .filter((name) => name.trim())
          .map((name) => ({ name, tone: null }));

  // What the checks put to the person, in the order of the recording.
  const toCheck = sections
    .flatMap((section) => section.entries.filter(putFirst))
    .sort((a, b) => (firstMs(a) ?? 0) - (firstMs(b) ?? 0));
  const checks: CardList | null =
    toCheck.length > 0
      ? {
          title: "",
          lines: toCheck.map((entry) => ({
            text: tidy(entry.text),
            ms: at(entry),
            note: words.reason(entry.reasons[0]),
            doubted: true,
          })),
        }
      : null;

  // Every line of the minutes but the tasks and those put to the person,
  // once: the settled and the open first, so a line under two headings
  // keeps the mark that says the most.
  const lineSections = sections
    .filter((section) => section.kind !== "actions")
    .map((section, index) => ({ section, index }))
    .sort(
      (a, b) =>
        Number(!isDecisions(a.section) && !isOpen(a.section)) -
          Number(!isDecisions(b.section) && !isOpen(b.section)) ||
        a.index - b.index,
    );
  const seen = new Set<string>();
  const lines: { item: CardItem; entry: Entry; section: MinutesSection }[] = [];
  for (const { section } of lineSections) {
    for (const entry of section.entries) {
      if (putFirst(entry) || !entry.text.trim()) continue;
      const key = sameWords(entry.text);
      if (seen.has(key)) continue;
      seen.add(key);
      const flagged = faintly(entry);
      lines.push({
        entry,
        section,
        item: {
          kind: kindOf(section, entry),
          text: tidy(entry.text),
          ms: at(entry),
          note: flagged ? words.reason(entry.reasons[0]) : "",
          doubted: flagged,
          flagged: flagged || undefined,
        },
      });
    }
  }

  // The matters: the story's parts, each with every line said nearest to
  // a moment it cites. Minutes without a story keep their own parts.
  const story = (minutes?.story ?? []).filter(
    (part) => part.title.trim() || part.text.trim(),
  );
  const told = story.some((part) => part.sources.length > 0);
  const byOrder = (a: CardItem, b: CardItem) =>
    KIND_ORDER[a.kind] - KIND_ORDER[b.kind] ||
    (a.ms ?? Infinity) - (b.ms ?? Infinity);
  const rest: CardItem[] = [];
  let topics: CardTopic[];
  if (told) {
    topics = story.map((part, index) => ({
      n: index + 1,
      title: part.title.trim(),
      text: part.text.trim(),
      ms:
        timed && part.sources.length > 0
          ? Math.min(...part.sources.map((source) => source.ms))
          : null,
      items: [],
    }));
    for (const { item, entry } of lines) {
      const ms = firstMs(entry);
      let best = -1;
      let gap = Infinity;
      if (ms !== null) {
        story.forEach((part, index) => {
          for (const source of part.sources) {
            const away = Math.abs(source.ms - ms);
            if (away < gap) {
              gap = away;
              best = index;
            }
          }
        });
      }
      if (best >= 0) topics[best].items.push(item);
      else rest.push(item);
    }
  } else {
    const parts = new Map<MinutesSection, CardItem[]>();
    for (const { item, section } of lines) {
      parts.set(section, [...(parts.get(section) ?? []), item]);
    }
    topics = sections
      .filter((section) => parts.has(section))
      .map((section, index) => ({
        n: index + 1,
        title: section.title,
        text: "",
        ms: null,
        items: parts.get(section) ?? [],
      }));
  }
  // A matter with nothing to say is left out, and the rest numbered again,
  // so the strip and the matters below agree.
  topics = topics
    .filter((topic) => topic.text || topic.items.length > 0)
    .map((topic, index) => ({ ...topic, n: index + 1 }));
  for (const topic of topics) topic.items.sort(byOrder);
  rest.sort(byOrder);

  // The budget, drawn large only when a line says it is the budget or the
  // total, and says one amount, not two, a range or a price per something.
  const budget = sections.find(
    (section) => section.kind === "items" && isBudget(section),
  );
  const leadEntry = budget?.entries.find(
    (entry) =>
      !unsure(entry) &&
      TOTAL.test(entry.text) &&
      !PER.test(entry.text) &&
      moneyOf(entry.text) !== null,
  );
  const leadMoney = leadEntry ? moneyOf(leadEntry.text) : null;
  const lead: CardFigures["lead"] =
    leadEntry && leadMoney
      ? {
          ...leadMoney,
          line: {
            text: tidy(leadEntry.text),
            ms: at(leadEntry),
            note: "",
            doubted: false,
          },
        }
      : null;

  // Tasks: every group, ours first, then the other side's.
  const names = peopleOf(meeting);
  const order = { us: 0, customer: 1, them: 1 } as const;
  const groups = sections
    .filter((section) => section.kind === "actions")
    .filter((section) => section.entries.length > 0)
    .map((section, index) => ({ section, index, side: sideOf(section) }))
    .sort(
      (a, b) =>
        (a.side ? order[a.side] : 2) - (b.side ? order[b.side] : 2) ||
        a.index - b.index,
    );
  // A task the checks doubt is listed under 확인 필요, like any line; one
  // with a faint doubt or no moment behind it stays, marked.
  const tasks = groups
    .map(({ section, side }) => ({
      side,
      list: {
        title: section.title,
        lines: section.entries
          .filter((entry) => !putFirst(entry))
          .map((entry) => {
            const { who, text } = taskLine(section, entry, names);
            const flagged = marked(entry);
            return {
              text: tidy(text),
              ms: at(entry),
              note: [who, entry.due.trim()].filter(Boolean).join(" · "),
              doubted: flagged,
              flagged,
            };
          }),
      },
    }))
    .filter((group) => group.list.lines.length > 0);
  // Tasks marked where they stand count among what is to be checked, so
  // the number at the top agrees with every red mark below and the home's.
  const flaggedTasks = groups
    .flatMap(({ section }) => section.entries)
    .filter((entry) => !putFirst(entry) && marked(entry)).length;
  const listed = new Set(groups.map(({ section }) => section));
  const pastElsewhere = sections
    .filter((section) => !listed.has(section))
    .flatMap((section) => section.entries)
    .filter((entry) => doubted(entry) && faintly(entry)).length;

  const shown = [...topics.flatMap((topic) => topic.items), ...rest];
  const settled = (kind: ItemKind) =>
    shown.filter((item) => item.kind === kind && !item.flagged).length;
  const figures: CardFigures = {
    lead,
    decided: settled("decided"),
    open: shown.filter((item) => item.kind === "open").length,
    ours: tasks
      .filter((group) => group.side === "us")
      .reduce((n, group) => n + group.list.lines.length, 0),
    theirs: tasks
      .filter((group) => group.side !== "us")
      .reduce((n, group) => n + group.list.lines.length, 0),
    sided: tasks.every((group) => group.side !== null),
  };

  // The flow: the matters that cite a moment, from the first moment each
  // cites to the next one's. Fewer than two say nothing about how the
  // meeting went. A long meeting's strip names about eight, spread.
  const total = Math.max(1, meeting.duration_ms);
  const starts = topics
    .filter(
      (topic): topic is CardTopic & { ms: number } =>
        told && topic.ms !== null && topic.title !== "" && topic.ms < total,
    )
    .map((topic) => ({ n: topic.n, title: topic.title, startMs: topic.ms }))
    .sort((a, b) => a.startMs - b.startMs)
    .filter(
      (part, index, all) =>
        index === 0 || part.startMs > all[index - 1].startMs,
    )
    .filter(
      (_, index, all) =>
        all.length <= FLOW_MOST ||
        spread(all.length, FLOW_MOST).includes(index),
    );
  const decidedAt = shown
    .filter((item) => item.kind === "decided" && !item.flagged)
    .map((item) => item.ms);
  const flow: CardFlow | null =
    timed && starts.length >= 2
      ? {
          parts: starts.map((part, index) => ({
            ...part,
            endMs: starts[index + 1]?.startMs ?? total,
          })),
          totalMs: total,
          ticks: [
            ...decidedAt.map((ms) => ({ ms, red: false })),
            ...toCheck.map((entry) => ({ ms: at(entry), red: true })),
          ]
            .filter(
              (tick): tick is { ms: number; red: boolean } =>
                tick.ms !== null && tick.ms <= total,
            )
            .sort((a, b) => a.ms - b.ms),
        }
      : null;

  // Who talked how much, in the speakers' tones.
  const pieces = shareBar(talk?.speakers ?? []);
  const share =
    pieces.length >= 2
      ? pieces.map((piece) => ({
          name: words.speaker(
            speakers.find((speaker) => speaker.id === piece.speaker)?.name ??
              `화자 ${piece.speaker}`,
          ),
          tone: tones.get(piece.speaker) ?? 1,
          percent: piece.percent,
        }))
      : [];

  return {
    title: shorten(headline, TITLE_MAX),
    sub: sub ? sub.trim() : null,
    kind: minutes?.template_name?.trim() || null,
    startedAtMs: meeting.started_at_ms,
    durationMs: meeting.duration_ms,
    people,
    summary: minutes?.summary?.trim() || null,
    checkCount: toCheck.length + flaggedTasks + pastElsewhere,
    figures,
    flow,
    topics,
    rest,
    tasks: tasks.map((group) => group.list),
    checks,
    share,
  };
}
