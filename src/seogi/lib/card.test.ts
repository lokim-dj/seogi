// bun src/seogi/lib/card.test.ts
//
// The summary shows what the minutes have, all of it and nothing more: a
// part with nothing is left out, a doubted line is not set down as a fact
// but put under 확인 필요, no line is cut or folded away, and every line
// stands under the matter of the meeting it was said in (#260).

import assert from "node:assert/strict";
import type { Entry, Meeting, MinutesSection, TalkStats } from "@/bindings";
import fixture from "../preview/fixtures/consult.json";
import {
  cardOf,
  MONEY_SPAN,
  moneyOf,
  shorten,
  TITLE_MAX,
  type Card,
  type CardItem,
  type CardWords,
} from "./card";
import { A4_POINTS, jpegPdf } from "./pdf";

const words: CardWords = {
  untitled: "제목 없는 녹음",
  customer: (name) => `${name} 고객`,
  speaker: (name) => name.replace(/^화자 (\d+)$/, "말한 사람 $1"),
  reason: (reason) => `이유:${reason}`,
};

const base = () => structuredClone(fixture) as unknown as Meeting;
const talk: TalkStats = {
  speakers: [
    {
      speaker: 1,
      talk_ms: 60000,
      share: 50,
      turns: 1,
      longest_ms: 1,
      longest_at_ms: 0,
      questions: 0,
      cut_ins: 0,
    },
    {
      speaker: 2,
      talk_ms: 40000,
      share: 33,
      turns: 1,
      longest_ms: 1,
      longest_at_ms: 0,
      questions: 0,
      cut_ins: 0,
    },
    {
      speaker: 3,
      talk_ms: 20000,
      share: 17,
      turns: 1,
      longest_ms: 1,
      longest_at_ms: 0,
      questions: 0,
      cut_ins: 0,
    },
  ],
  moments: [],
};
const without = (meeting: Meeting, keep: (s: MinutesSection) => boolean) => {
  const minutes = meeting.minutes![0];
  minutes.sections = minutes.sections.filter(keep);
  return meeting;
};

/** Every line under a matter, or under none. */
const itemsOf = (card: Card): CardItem[] => [
  ...card.topics.flatMap((topic) => topic.items),
  ...card.rest,
];
const textsOf = (card: Card, kind?: CardItem["kind"]) =>
  itemsOf(card)
    .filter((item) => !kind || item.kind === kind)
    .map((item) => item.text);
const section = (meeting: Meeting, key: string) =>
  meeting.minutes![0].sections.find((s) => s.key === key)!;
const bare = (text: string) => text.replace(/[\s.,·!?~]/g, "");

// The whole made-up consultation: every part is there.
{
  const meeting = base();
  const card = cardOf(meeting, talk, words);
  assert.equal(card.title, "이서진 고객");
  assert.equal(card.sub, "한빛아파트 1502호 상담");
  assert.equal(card.kind, "고객 상담");
  assert.match(card.summary ?? "", /한빛아파트 32평/);
  // The matters are the story's, in its order, each with its answer.
  assert.deepEqual(
    card.topics.map((topic) => [topic.n, topic.title, topic.ms]),
    [
      [1, "예산과 거실", 68020],
      [2, "현관과 중문", 180716],
      [3, "남은 것", 201644],
    ],
  );
  assert.ok(card.topics.every((topic) => topic.text.length > 20));
  // Every line of the minutes but the tasks and the doubted one is there,
  // once; none is cut.
  const said = new Set<string>();
  for (const part of meeting.minutes![0].sections) {
    if (part.kind === "actions") continue;
    for (const entry of part.entries) {
      if ((entry.reasons ?? []).length > 0 && !entry.faint) continue;
      said.add(bare(entry.text));
    }
  }
  const shown = textsOf(card).map(bare);
  assert.equal(shown.length, said.size);
  assert.deepEqual(new Set(shown), said);
  // The doubted decision (붙박이장 여닫이) is not set down as decided.
  assert.ok(
    textsOf(card, "decided").every((text) => !/여닫이로 하기로/.test(text)),
  );
  assert.equal(card.checkCount, 1);
  assert.equal(card.checks?.lines[0].ms, 148844);
  assert.equal(card.checks?.lines[0].note, "이유:unsure_speech");
  // What a line is, from its heading.
  const kind = (words: RegExp) =>
    itemsOf(card).find((item) => words.test(item.text))?.kind;
  assert.equal(kind(/방은 방마루로/), "decided");
  assert.equal(kind(/중문 설치 여부/), "open");
  assert.equal(kind(/중문을 꼭 달고 싶다/), "wish");
  assert.equal(kind(/너무 낮아 보이지/), "worry");
  assert.equal(kind(/평수는 32평/), "fact");
  assert.equal(kind(/주방 수납 — 미정/), "open");
  // Settled first, open last, under each matter.
  for (const topic of card.topics) {
    const order = topic.items.map((item) =>
      ["decided", "fact", "wish", "worry", "open"].indexOf(item.kind),
    );
    assert.deepEqual(
      order,
      [...order].sort((a, b) => a - b),
      topic.title,
    );
  }
  // A line stands under the matter whose moments it is nearest.
  const at = (words: RegExp) =>
    card.topics.find((topic) =>
      topic.items.some((item) => words.test(item.text)),
    )?.n;
  assert.equal(at(/계약금은 총액의 10%/), 2);
  assert.equal(at(/방은 방마루로/), 1);
  // The figures: the budget large, and the counts.
  assert.equal(card.figures.lead?.value, "4,500");
  assert.equal(card.figures.lead?.unit, "만 원");
  assert.equal(card.figures.lead?.line.ms, 15340);
  assert.equal(card.figures.decided, textsOf(card, "decided").length);
  assert.equal(card.figures.open, textsOf(card, "open").length);
  assert.equal(card.figures.ours, 6);
  assert.equal(card.figures.theirs, 2);
  // Every task, ours first, then the customer's.
  assert.deepEqual(
    card.tasks.map((group) => [group.title, group.lines.length]),
    [
      ["우리 숙제", 6],
      ["고객 숙제", 2],
    ],
  );
  assert.match(card.tasks[0].lines[0].note, /김서윤 · 금요일까지/);
  // The flow names the matters by their numbers.
  assert.ok(card.flow);
  assert.deepEqual(
    card.flow.parts.map((part) => [
      part.n,
      part.title,
      part.startMs,
      part.endMs,
    ]),
    [
      [1, "예산과 거실", 68020, 180716],
      [2, "현관과 중문", 180716, 201644],
      [3, "남은 것", 201644, 215875],
    ],
  );
  assert.ok(card.flow.ticks.some((tick) => tick.red && tick.ms === 148844));
  assert.equal(card.share.length, 3);
  assert.equal(
    card.share.reduce((n, piece) => n + piece.percent, 0),
    100,
  );
}

// A long line is set down whole.
{
  const meeting = base();
  const long = `${"거실 천장과 바닥을 다시 보기로 하고 ".repeat(8)}끝`;
  section(meeting, "decisions").entries[0].text = long;
  const card = cardOf(meeting, talk, words);
  assert.ok(textsOf(card).includes(long));
}

// Minutes without a story keep their own parts as the matters.
{
  const meeting = base();
  meeting.minutes![0].story = [];
  const card = cardOf(meeting, talk, words);
  assert.ok(card.topics.some((topic) => topic.title === "결정 사항"));
  assert.ok(card.topics.every((topic) => topic.text === ""));
  assert.ok(card.topics.every((topic) => topic.title !== "우리 숙제"));
  assert.equal(card.flow, null);
  assert.equal(card.rest.length, 0);
}

// A line with no moment behind it stands under no matter.
{
  const meeting = base();
  section(meeting, "site").entries[0].sources = [];
  const card = cardOf(meeting, talk, words);
  assert.deepEqual(
    card.rest.map((item) => item.text),
    ["현장은 한빛아파트 103동 1502호이다"],
  );
}

// No decisions and no numbers: nothing settled, nothing drawn large.
{
  const meeting = without(
    base(),
    (s) => s.kind === "actions" || s.key === "open" || s.key === "concerns",
  );
  const card = cardOf(meeting, talk, words);
  assert.equal(card.figures.decided, 0);
  assert.equal(card.figures.lead, null);
  assert.equal(card.tasks.length, 2);
}

// A decisions part whose every line is doubted shows nothing as decided;
// all of them are under 확인 필요, none folded away.
{
  const meeting = base();
  for (const entry of section(meeting, "decisions").entries) {
    entry.reasons = ["unsure_speech"];
  }
  const card = cardOf(meeting, talk, words);
  assert.ok(
    itemsOf(card).every(
      (item) =>
        !section(meeting, "decisions").entries.some((e) =>
          e.text.startsWith(item.text),
        ),
    ),
  );
  assert.equal(card.checkCount, 7);
  assert.equal(card.checks?.lines.length, 7);
}

// Once the user settled them, no line is to be checked, faint or not, with
// or without a moment behind it: they stand among the rest, as decided.
{
  const meeting = base();
  const settle = (entry: Entry) => {
    entry.reasons = ["unsure_speech"];
    entry.settled = entry.text;
  };
  for (const part of meeting.minutes![0].sections)
    for (const entry of part.entries)
      if ((entry.reasons ?? []).length > 0) settle(entry);
  const decided = section(meeting, "decisions").entries[0];
  settle(decided);
  decided.faint = true;
  const task = section(meeting, "our_tasks").entries[0];
  settle(task);
  task.sources = [];
  const card = cardOf(meeting, talk, words);
  assert.equal(card.checkCount, 0);
  assert.equal(card.checks, null);
  assert.ok(card.tasks[0].lines.every((line) => !line.flagged));
  assert.ok(
    itemsOf(card).some(
      (item) => decided.text.startsWith(item.text) && !item.flagged,
    ),
  );
}

// A line the minutes show faintly stays, marked, and is not counted as
// settled; a faint budget is not drawn large.
{
  const meeting = base();
  section(meeting, "decisions").entries[0].faint = true;
  section(meeting, "decisions").entries[0].reasons = ["unsure_speech"];
  section(meeting, "budget").entries[0].faint = true;
  const card = cardOf(meeting, talk, words);
  const faint = itemsOf(card).find((item) =>
    /100밀리 내리는 안으로/.test(item.text),
  );
  assert.equal(faint?.flagged, true);
  assert.equal(card.figures.decided, textsOf(card, "decided").length - 1);
  assert.equal(card.figures.lead, null);
}

// Nothing to check: no red list, the count is 0.
{
  const meeting = base();
  for (const part of meeting.minutes![0].sections) {
    for (const entry of part.entries) entry.reasons = [];
  }
  const card = cardOf(meeting, talk, words);
  assert.equal(card.checkCount, 0);
  assert.equal(card.checks, null);
  assert.ok(card.flow?.ticks.every((tick) => !tick.red));
}

// A long title is cut with "…".
{
  const meeting = base();
  meeting.customer = "";
  meeting.title =
    "한빛아파트 103동 1502호 거실 천장과 바닥 그리고 주방 상부장과 붙박이장까지 두 번째로 길게 이야기한 상담";
  const card = cardOf(meeting, talk, words);
  assert.ok(Array.from(card.title).length <= TITLE_MAX);
  assert.ok(card.title.endsWith("…"));
  assert.equal(shorten("짧은 제목", TITLE_MAX), "짧은 제목");
}

// Without a title or a customer, the untitled name.
{
  const meeting = base();
  meeting.customer = "";
  meeting.title = "";
  assert.equal(cardOf(meeting, null, words).title, "제목 없는 녹음");
}

// One story part: no flow. No talk measured: no share.
{
  const meeting = base();
  meeting.minutes![0].story = meeting.minutes![0].story!.slice(0, 1);
  const card = cardOf(meeting, null, words);
  assert.equal(card.flow, null);
  assert.deepEqual(card.share, []);
}

// No minutes at all: only the masthead.
{
  const meeting = base();
  meeting.minutes = [];
  const card = cardOf(meeting, null, words);
  assert.deepEqual(card.topics, []);
  assert.deepEqual(card.rest, []);
  assert.deepEqual(card.tasks, []);
  assert.equal(card.figures.lead, null);
  assert.equal(card.flow, null);
  assert.equal(card.checks, null);
  assert.equal(card.summary, null);
  assert.equal(card.kind, null);
}

// An amount is taken whole; two amounts or a range are not drawn large.
{
  assert.deepEqual(moneyOf("총 예산은 1억 2천만 원"), {
    value: "1억 2천",
    unit: "만 원",
  });
  assert.deepEqual(moneyOf("예산 3억 5000만원으로 확정"), {
    value: "3억 5,000",
    unit: "만 원",
  });
  assert.deepEqual(moneyOf("예산은 4500만원 안쪽"), {
    value: "4,500",
    unit: "만 원",
  });
  assert.deepEqual(moneyOf("예산 2억 원"), { value: "2", unit: "억 원" });
  assert.equal(moneyOf("예산은 4500~5000만원 사이"), null);
  assert.equal(moneyOf("예산을 5000만 원에서 4500만 원으로 줄임"), null);
  assert.equal(moneyOf("예산은 아직 모른다"), null);

  const said = (text: string) => {
    const meeting = base();
    section(meeting, "budget").entries[0].text = text;
    return cardOf(meeting, talk, words);
  };
  assert.equal(
    said("총 예산은 1억 2천만 원이다.").figures.lead?.value,
    "1억 2천",
  );
  assert.equal(
    said("전체 공사비는 9800만 원으로 본다.").figures.lead?.value,
    "9,800",
  );
  assert.equal(
    said("총액 6000만 원 선에서 맞춘다.").figures.lead?.value,
    "6,000",
  );
  assert.equal(
    said("예산 3억 5000만원으로 확정했다.").figures.lead?.value,
    "3억 5,000",
  );
  // An amount without a word that makes it the whole, two amounts, a range
  // or a price per 평 are not drawn large; the line is still there as said.
  for (const text of [
    "욕실 공사는 1200만 원으로 잡았다.",
    "공사비 중 주방이 2000만 원이다.",
    "예산은 4500~5000만원 사이로 생각한다.",
    "예산을 5000만 원에서 4500만 원으로 줄였다.",
    "예산은 평당 250만 원으로 잡았다.",
  ]) {
    const card = said(text);
    assert.equal(card.figures.lead, null, text);
    assert.ok(
      textsOf(card).some((line) => text.startsWith(line)),
      text,
    );
  }
  // Only the first MONEY_SPAN letters of a line are read for its amount.
  assert.equal(moneyOf(`${"가".repeat(MONEY_SPAN)} 예산 4500만 원`), null);
  assert.equal(moneyOf(`${"9 ".repeat(50000)}원`)?.unit ?? null, null);
}

// Headings that say "not settled" are open, even with 결정 or 합의; those
// that say settled are settled.
{
  const titled = (title: string) => {
    const meeting = base();
    const part = section(meeting, "decisions");
    part.key = "mine";
    part.title = title;
    return itemsOf(cardOf(meeting, talk, words)).find((item) =>
      /방은 방마루로/.test(item.text),
    )?.kind;
  };
  for (const title of [
    "결정 보류",
    "결정할 것",
    "합의 안 된 것",
    "결정 전",
    "결정 안 한 것",
  ]) {
    assert.equal(titled(title), "open", title);
  }
  for (const title of [
    "합의한 것",
    "약속한 것",
    "결정 사항",
    "합의 제안한 것",
    "결정 안내한 것",
  ]) {
    assert.equal(titled(title), "decided", title);
  }
}

// A doubted task goes under 확인 필요; a faint one (a doubt past the few
// put first, which keeps its reason) or one with no moment stays, marked,
// and each is counted once at the top.
{
  const meeting = base();
  const ours = section(meeting, "our_tasks");
  ours.entries[0].reasons = ["owner_unclear"];
  ours.entries[1].faint = true;
  ours.entries[1].reasons = ["unsure_speech"];
  ours.entries[2].sources = [];
  const card = cardOf(meeting, talk, words);
  const group = card.tasks[0];
  assert.equal(group.lines.length, 5);
  assert.ok(group.lines.every((line) => !/신발장/.test(line.text)));
  assert.ok(card.checks?.lines.some((line) => /신발장/.test(line.text)));
  assert.equal(group.lines[0].flagged, true);
  assert.equal(group.lines[1].flagged, true);
  assert.equal(group.lines[1].ms, null);
  assert.equal(group.lines[2].flagged, false);
  assert.equal(card.checks?.lines.length, 2);
  // Two under 확인 필요, two marked under 할 일.
  assert.equal(card.checkCount, 4);
}

// A faint doubt in another part is shown, marked, and counted, so the
// number agrees with the home's.
{
  const meeting = base();
  const first: Entry = section(meeting, "materials").entries[0];
  first.faint = true;
  first.reasons = ["unsure_speech"];
  const card = cardOf(meeting, talk, words);
  assert.equal(card.checks?.lines.length, 1);
  assert.equal(card.checkCount, 2);
  assert.equal(
    itemsOf(card).find((item) => first.text.startsWith(item.text))?.flagged,
    true,
  );
}

// A task with no moment behind it is counted at the top too.
{
  const meeting = base();
  for (const part of meeting.minutes![0].sections) {
    for (const entry of part.entries) entry.reasons = [];
  }
  section(meeting, "our_tasks").entries[0].sources = [];
  const card = cardOf(meeting, talk, words);
  assert.equal(card.checks, null);
  assert.equal(card.checkCount, 1);
}

// Tasks with no side (a template's one "할 일" part) are not split into
// ours and theirs: the minutes do not say whose they are.
{
  const meeting = base();
  const parts = meeting.minutes![0].sections;
  meeting.minutes![0].sections = [
    ...parts.filter((s) => s.kind !== "actions"),
    {
      ...section(meeting, "our_tasks"),
      key: "actions",
      title: "할 일",
    },
  ];
  const card = cardOf(meeting, talk, words);
  assert.equal(card.figures.sided, false);
  assert.equal(card.figures.ours + card.figures.theirs, 6);
  assert.equal(cardOf(base(), talk, words).figures.sided, true);
}

// Every group of tasks is there, not the first two only.
{
  const meeting = base();
  meeting.minutes![0].sections.push({
    ...section(meeting, "customer_tasks"),
    key: "designer_tasks",
    title: "디자이너 확인",
  });
  const card = cardOf(meeting, talk, words);
  assert.deepEqual(
    card.tasks.map((group) => group.title),
    ["우리 숙제", "고객 숙제", "디자이너 확인"],
  );
}

// A story part with nothing to say is left out, and the matters and the
// flow strip are numbered alike.
{
  const meeting = base();
  meeting.minutes![0].story!.splice(1, 0, {
    title: "빈 대목",
    text: "",
    sources: [{ ms: 170000, quote: "" }],
  });
  // Nothing said nearest to it: its moment is moved past every line.
  meeting.minutes![0].story![1].sources = [{ ms: 999999999, quote: "" }];
  const card = cardOf(meeting, talk, words);
  assert.deepEqual(
    card.topics.map((topic) => [topic.n, topic.title]),
    [
      [1, "예산과 거실"],
      [2, "현관과 중문"],
      [3, "남은 것"],
    ],
  );
  assert.deepEqual(
    card.flow?.parts.map((part) => [part.n, part.title]),
    [
      [1, "예산과 거실"],
      [2, "현관과 중문"],
      [3, "남은 것"],
    ],
  );
}

// The PDF: one A4 page whose cross-reference points at each object.
{
  const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xd9]);
  const pdf = jpegPdf(jpeg, 10, 14, A4_POINTS);
  const text = new TextDecoder("latin1").decode(pdf);
  assert.ok(text.startsWith("%PDF-1.4"));
  assert.ok(text.trimEnd().endsWith("%%EOF"));
  assert.match(text, /\/MediaBox \[0 0 595\.28 841\.89\]/);
  const xref = Number(/startxref\n(\d+)/.exec(text)![1]);
  assert.equal(text.slice(xref, xref + 4), "xref");
  const offsets = [...text.slice(xref).matchAll(/(\d{10}) 00000 n/g)].map(
    (match) => Number(match[1]),
  );
  assert.equal(offsets.length, 5);
  offsets.forEach((offset, index) =>
    assert.equal(
      text.slice(offset, offset + `${index + 1} 0 obj`.length),
      `${index + 1} 0 obj`,
    ),
  );
}

// Text brought in without times (#216): its lines' times only keep them in
// order, so the summary shows no time anywhere.
{
  const meeting = base();
  if (meeting.transcript) meeting.transcript.model = "text:plain";
  const card = cardOf(meeting, talk, words);
  const lines = [
    ...itemsOf(card),
    ...(card.checks?.lines ?? []),
    ...card.tasks.flatMap((group) => group.lines),
  ];
  assert.ok(lines.length > 0);
  for (const line of lines) assert.equal(line.ms, null);
  assert.ok(card.topics.every((topic) => topic.ms === null));
  assert.equal(card.flow, null);
  // With times, they are there.
  const timed = cardOf(base(), talk, words);
  assert.ok(timed.tasks.some((list) => list.lines.some((l) => l.ms !== null)));
}

console.log("card: ok");
