// bun src/seogi/lib/report.test.ts
//
// The meeting report quotes the transcript word for word: the lines picked
// are the ones the tasks and decisions rest on, first; a long line keeps
// the part the minutes cite and loses only its ends ("…"); every part has a
// cap; and a part with nothing in it is left out.

import assert from "node:assert/strict";
import type { Meeting, Segment } from "@/bindings";
import {
  KEY_LINE_MAX,
  KEY_LINES_MAX,
  keyLines,
  lineAt,
  lineText,
  reportOf,
  SPEAKER_MAX,
  STORY_PARTS_MAX,
  STORY_TEXT_MAX,
  TASK_TEXT_MAX,
  TASKS_MAX,
  trimParagraph,
  trimQuote,
  type ReportWords,
} from "./report";

const words: ReportWords = {
  untitled: "제목 없는 녹음",
  customer: (name) => `${name} 고객`,
  speaker: (name) => name.replace(/^화자 (\d+)$/, "말한 사람 $1"),
};

const letters = (text: string) => Array.from(text).length;
/** What is left of a trimmed line once its ellipses are taken off. */
const inner = (text: string) => text.replace(/^…/, "").replace(/…$/, "");

// trimQuote: a short line stays whole.
assert.equal(
  trimQuote("견적서는 목요일까지 보내겠습니다.", "목요일", 40),
  "견적서는 목요일까지 보내겠습니다.",
);

// trimQuote: a long line keeps the quote, is a piece of the line as said,
// and is no longer than the cap.
{
  const said =
    "그러니까 지난번에 말씀드린 것처럼 현장 상황이 좀 바뀌어서 일정을 다시 봐야 하는데요 " +
    "결론만 말씀드리면 견적서 두 가지 안은 제가 목요일까지 만들어서 공유하겠습니다 " +
    "그리고 나머지 자재 쪽은 다음 주에 업체랑 한 번 더 통화해 보고 정리해서 다시 말씀드릴게요";
  const quote = "견적서 두 가지 안은 제가 목요일까지";
  for (const max of [40, 60, 80, KEY_LINE_MAX]) {
    const out = trimQuote(said, quote, max);
    assert.ok(letters(out) <= max, `${max}: ${letters(out)} letters`);
    assert.ok(
      said.includes(inner(out)),
      `${max}: not a piece of the line: ${out}`,
    );
    assert.ok(out.includes(quote), `${max}: quote lost: ${out}`);
    assert.ok(out.startsWith("…") || out.endsWith("…"));
  }
  // The quote at the very start or end of the line.
  const start = trimQuote(said, "그러니까 지난번에", 50);
  assert.ok(!start.startsWith("…") && start.endsWith("…"), start);
  assert.ok(start.startsWith("그러니까 지난번에"));
  const end = trimQuote(said, "정리해서 다시 말씀드릴게요", 50);
  assert.ok(end.startsWith("…") && !end.endsWith("…"), end);
  assert.ok(end.endsWith("다시 말씀드릴게요"));
  assert.ok(letters(end) <= 50);
  // A quote the line does not say: its start is kept.
  const lost = trimQuote(said, "없는 말", 50);
  assert.ok(lost.startsWith("그러니까") && lost.endsWith("…"));
  assert.ok(said.includes(inner(lost)));
  // Letters beyond the basic plane count once and are never split.
  const wide = `${"가".repeat(30)}😀${"나".repeat(30)}`;
  const cut = trimQuote(wide, "😀", 21);
  assert.ok(
    letters(cut) <= 21 && cut.includes("😀") && wide.includes(inner(cut)),
  );
}

// trimParagraph: whole sentences when one ends in the second half, then "…".
{
  const text =
    "벽지 입고가 금요일로 밀려 도배가 이틀 늦어진다. 정다은 대리가 업체에 다시 확인한다. " +
    "새봄빌라는 예산보다 400만 원 높아 두 가지 안을 만들기로 했다.";
  assert.equal(trimParagraph(text, 200), text);
  const cut = trimParagraph(text, 60);
  assert.ok(letters(cut) <= 60, cut);
  assert.ok(cut.endsWith("다. …"), cut);
  assert.ok(text.startsWith(cut.slice(0, -2)));
  // No sentence end to cut at: on a word, with "…".
  const long = "가나다 ".repeat(40).trim();
  const word = trimParagraph(long, 30);
  assert.ok(letters(word) <= 30 && word.endsWith("…"), word);
  // Line breaks run together.
  assert.equal(trimParagraph("첫 줄\n\n둘째 줄", 50), "첫 줄 둘째 줄");
}

// A made-up meeting: tasks and decisions cite lines; chatter cites nothing.
const line = (
  start: number,
  speaker: number,
  text: string,
  extra: Partial<Segment> = {},
): Segment => ({
  start_ms: start,
  end_ms: start + 4000,
  speaker,
  text,
  ...extra,
});
const segments: Segment[] = [
  line(0, 1, "네 시작하겠습니다."),
  line(5000, 2, "도배가 이틀 밀릴 것 같습니다. 벽지가 금요일로 미뤄졌습니다."),
  line(
    10000,
    3,
    "벽지 업체에는 제가 오늘 오후에 다시 전화해서 확인하겠습니다.",
  ),
  line(15000, 1, "네."),
  line(20000, 1, "그럼 다음 주 화요일 오후 3시로 확정하겠습니다."),
  // The user fixed a misheard word.
  line(25000, 4, "간접동은 20미터 남았고 몰딩은 거의 없습니다.", {
    fixes: [{ at: 0, from: "간접동", to: "간접등" }],
  }),
  line(30000, 2, "견적서 두 가지 안은 제가 목요일까지 만들겠습니다.", {
    edited: "견적서 두 가지 안은 제가 목요일까지 만들어서 공유하겠습니다.",
  }),
];
const meeting = (overrides: Partial<Meeting> = {}): Meeting => ({
  id: "m",
  title: "주간 회의",
  started_at_ms: Date.UTC(2026, 10, 20, 5),
  duration_ms: 40_000,
  origin: "recorded",
  audio_file: "a.wav",
  status: "done",
  transcript: {
    language: "ko",
    model: "x",
    segments,
    speakers: [
      { id: 1, name: "최도윤" },
      { id: 2, name: "오세훈" },
      { id: 3, name: "화자 3" },
      { id: 4, name: "윤지호" },
    ],
  },
  minutes: [
    {
      template_id: "meeting",
      template_name: "회의",
      title: "주간 회의",
      summary: "",
      story: [
        {
          title: "자재",
          text: "간접등과 몰딩이 모자란다.",
          sources: [{ ms: 25200, quote: "간접등은 20미터" }],
        },
      ],
      sections: [
        {
          key: "decisions",
          title: "결정한 것",
          kind: "items",
          entries: [
            {
              text: "고객 미팅은 화요일 오후 3시",
              owner: "",
              due: "",
              reasons: [],
              sources: [{ ms: 20100, quote: "화요일 오후 3시로" }],
            },
          ],
        },
        {
          key: "actions",
          title: "할 일",
          kind: "actions",
          entries: [
            {
              text: "견적서 두 가지 안 공유",
              owner: "오세훈",
              due: "목요일",
              reasons: [],
              sources: [{ ms: 30500, quote: "목요일까지 만들어서" }],
            },
            // Its moment is off by a few seconds; the quote finds the line.
            {
              text: "벽지 업체에 전화",
              owner: "화자 3",
              due: "오늘",
              reasons: ["weak_support"],
              sources: [{ ms: 14000, quote: "다시 전화해서" }],
            },
            // A one-word line is not quoted alone.
            {
              text: "회의 시작",
              owner: "",
              due: "",
              reasons: [],
              sources: [{ ms: 15200, quote: "네." }],
            },
            {
              text: "자료 준비",
              owner: "윤지호",
              due: "",
              reasons: [],
              sources: [],
            },
          ],
        },
      ],
      verified: 3,
      to_check: 1,
      dropped: 0,
      written_by: "x",
    },
  ],
  ...overrides,
});

// lineAt: the moment and the quote together; the quote alone when the
// moment is a little off.
assert.equal(
  lineAt(segments, { ms: 10200, quote: "다시 전화해서" })?.start_ms,
  10000,
);
assert.equal(
  lineAt(segments, { ms: 14000, quote: "다시 전화해서" })?.start_ms,
  10000,
);
assert.equal(lineAt(segments, { ms: 20500, quote: "" })?.start_ms, 20000);
assert.equal(lineAt(segments, { ms: 900_000, quote: "없는 말" }), null);

// lineText: the user's fixes are the line as read.
assert.equal(
  lineText(segments[5]),
  "간접등은 20미터 남았고 몰딩은 거의 없습니다.",
);
assert.equal(
  lineText(segments[6]),
  "견적서 두 가지 안은 제가 목요일까지 만들어서 공유하겠습니다.",
);

// keyLines: tasks first, then decisions and the story; in time order; the
// one-word line passed over; speakers by their names.
{
  const lines = keyLines(meeting(), words);
  assert.deepEqual(
    lines.map((l) => l.ms),
    [10000, 20000, 25000, 30000],
  );
  assert.deepEqual(
    lines.map((l) => l.why),
    ["task", "decision", "story", "task"],
  );
  assert.equal(lines[0].speaker, "말한 사람 3");
  assert.equal(lines[3].speaker, "오세훈");
  assert.equal(
    lines[3].text,
    "견적서 두 가지 안은 제가 목요일까지 만들어서 공유하겠습니다.",
  );
  // Every line is a line of the transcript as read, unchanged.
  const said = segments.map(lineText);
  for (const l of lines) assert.ok(said.includes(l.text), l.text);
}

// keyLines: never more than the cap, and the tasks' lines win the room.
{
  const many: Segment[] = Array.from({ length: 40 }, (_, i) =>
    line(
      i * 5000,
      1 + (i % 2),
      `${i}번째로 길게 말한 문장입니다 확인 부탁드립니다`,
    ),
  );
  const base = meeting();
  const cite = (i: number) => ({ ms: i * 5000 + 100, quote: `${i}번째로` });
  const m = meeting({
    transcript: { ...base.transcript!, segments: many },
    minutes: [
      {
        ...base.minutes![0],
        story: Array.from({ length: 10 }, (_, i) => ({
          title: `${i}`,
          text: "이야기",
          sources: [cite(i)],
        })),
        sections: [
          {
            key: "actions",
            title: "할 일",
            kind: "actions",
            entries: Array.from({ length: 10 }, (_, i) => ({
              text: `일 ${i}`,
              owner: "",
              due: "",
              reasons: [],
              sources: [cite(30 + i)],
            })),
          },
        ],
      },
    ],
  });
  const lines = keyLines(m, words);
  assert.equal(lines.length, KEY_LINES_MAX);
  assert.equal(lines.filter((l) => l.why === "task").length, 10);
  assert.deepEqual(
    lines.map((l) => l.ms),
    [...lines.map((l) => l.ms)].sort((a, b) => a - b),
  );
}

// keyLines: twenty tasks do not crowd out the decisions; they take turns.
{
  const many: Segment[] = Array.from({ length: 40 }, (_, i) =>
    line(i * 5000, 1, `${i}번째로 길게 말한 문장입니다 확인 부탁드립니다`),
  );
  const base = meeting();
  const cite = (i: number) => ({ ms: i * 5000 + 100, quote: `${i}번째로` });
  const entries = (from: number, n: number) =>
    Array.from({ length: n }, (_, i) => ({
      text: `${from + i}`,
      owner: "",
      due: "",
      reasons: [],
      sources: [cite(from + i)],
    }));
  const m = meeting({
    transcript: { ...base.transcript!, segments: many },
    minutes: [
      {
        ...base.minutes![0],
        story: [],
        sections: [
          {
            key: "actions",
            title: "할 일",
            kind: "actions",
            entries: entries(0, 20),
          },
          {
            key: "decisions",
            title: "결정한 것",
            kind: "items",
            entries: entries(30, 4),
          },
        ],
      },
    ],
  });
  const lines = keyLines(m, words);
  assert.equal(lines.length, KEY_LINES_MAX);
  assert.equal(lines.filter((l) => l.why === "decision").length, 4);
  assert.equal(lines.filter((l) => l.why === "task").length, KEY_LINES_MAX - 4);
}

// keyLines: a very long speaker's name is cut.
{
  const base = meeting();
  const long = meeting({
    transcript: {
      ...base.transcript!,
      speakers: base.transcript!.speakers.map((s) => ({
        ...s,
        name: "아주아주긴이름을가진말한사람입니다정말로깁니다",
      })),
    },
  });
  for (const l of keyLines(long, words)) {
    assert.ok(
      letters(l.speaker) <= SPEAKER_MAX && l.speaker.endsWith("…"),
      l.speaker,
    );
  }
}

// reportOf: the header, the tasks with their marks, and the caps.
{
  const report = reportOf(
    meeting({ place: "3층 회의실", people: ["최도윤", "오세훈"] }),
    words,
  );
  assert.equal(report.title, "주간 회의");
  assert.equal(report.place, "3층 회의실");
  assert.deepEqual(report.people, ["최도윤", "오세훈"]);
  const tasks = report.tasks!.groups.flatMap((g) => g.tasks);
  assert.equal(tasks.length, 4);
  assert.deepEqual(
    tasks.map((t) => t.flagged),
    [false, true, false, true],
  );
  assert.equal(tasks[0].who, "오세훈");
  assert.equal(tasks[0].due, "목요일");
  assert.equal(report.story!.parts[0].title, "자재");
  // No names given: the speakers who spoke.
  assert.deepEqual(reportOf(meeting(), words).people, [
    "최도윤",
    "오세훈",
    "말한 사람 3",
    "윤지호",
  ]);
}
{
  const base = meeting();
  const long = "아주 긴 할 일 설명입니다 ".repeat(20);
  const report = reportOf(
    meeting({
      minutes: [
        {
          ...base.minutes![0],
          story: Array.from({ length: 12 }, (_, i) => ({
            title: `부분 ${i}`,
            text: "이야기가 길게 이어집니다. ".repeat(40),
            sources: [],
          })),
          sections: [
            {
              key: "actions",
              title: "할 일",
              kind: "actions",
              entries: Array.from({ length: 30 }, () => ({
                text: long,
                owner: "",
                due: "",
                reasons: [],
                sources: [],
              })),
            },
          ],
        },
      ],
    }),
    words,
  );
  const tasks = report.tasks!.groups.flatMap((g) => g.tasks);
  assert.equal(tasks.length, TASKS_MAX);
  assert.equal(report.tasks!.more, 30 - TASKS_MAX);
  assert.ok(
    tasks.every(
      (t) => letters(t.text) <= TASK_TEXT_MAX && t.text.endsWith("…"),
    ),
  );
  assert.equal(report.story!.parts.length, STORY_PARTS_MAX);
  assert.equal(report.story!.more, 12 - STORY_PARTS_MAX);
  assert.ok(
    report.story!.parts.every(
      (p) => letters(p.text) <= STORY_TEXT_MAX && p.text.endsWith("…"),
    ),
  );
}

// Empty parts are left out whole.
{
  const base = meeting();
  const report = reportOf(
    meeting({
      minutes: [{ ...base.minutes![0], story: [], summary: "", sections: [] }],
    }),
    words,
  );
  assert.equal(report.tasks, null);
  assert.equal(report.story, null);
  assert.deepEqual(report.lines, []);
  const none = reportOf(meeting({ minutes: [], transcript: null }), words);
  assert.equal(none.tasks, null);
  assert.equal(none.story, null);
  assert.deepEqual(none.lines, []);
}

// Renaming a speaker shows in the report.
{
  const base = meeting();
  const renamed = meeting({
    transcript: {
      ...base.transcript!,
      speakers: base.transcript!.speakers.map((s) =>
        s.id === 3 ? { ...s, name: "정다은" } : s,
      ),
    },
  });
  assert.equal(keyLines(renamed, words)[0].speaker, "정다은");
}

// 시안 결정 (#239): one row per area, with how it stands and its words; no
// part at all when nothing was compared.
{
  const base = meeting();
  assert.equal(reportOf(base, words).choices, null);
  const minutes = base.minutes![0];
  const withChoices = meeting({
    minutes: [
      {
        ...minutes,
        sections: [
          {
            key: "choices",
            title: "시안 결정",
            kind: "items",
            entries: [
              {
                text: "객실 — 정함: 3번",
                owner: "",
                due: "",
                reasons: [],
                sources: [{ ms: 20100, quote: "객실은 3번으로 할게요" }],
              },
              {
                text: "1층 로비 — 미정: 정하지 않음, 기운 쪽: A안",
                owner: "",
                due: "",
                reasons: ["not_settled"],
                sources: [{ ms: 30500, quote: "A안이 마음에 드는데" }],
              },
            ],
          },
          ...minutes.sections,
        ],
      },
    ],
  });
  const report = reportOf(withChoices, words);
  assert.deepEqual(report.choices, {
    rows: [
      {
        area: "객실",
        status: "정함: 3번",
        decided: true,
        quote: "객실은 3번으로 할게요",
        ms: 20100,
        flagged: false,
      },
      {
        area: "1층 로비",
        status: "미정: 정하지 않음, 기운 쪽: A안",
        decided: false,
        quote: "A안이 마음에 드는데",
        ms: 30500,
        flagged: true,
      },
    ],
    more: 0,
  });
  // Not counted among the decisions, open rows and all.
  assert.ok(
    keyLines(withChoices, words).every(
      (line) => line.why !== "decision" || line.ms !== 30500,
    ),
  );
}

console.log("report: ok");
