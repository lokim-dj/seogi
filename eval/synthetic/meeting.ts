// A made-up meeting for tests, from a practice script in ./scripts and its
// expected minutes in ./minutes: the script's lines become the transcript
// (timed by their length), the expected tasks and decisions become the
// minutes, each citing the line it rests on. Every name in it is the
// scripts' own invented one.
//
// `repeat` plays the script over and over, to stand for a long meeting
// (internal_4spk read 36 times is about two hours).

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type {
  Entry,
  Meeting,
  MinutesSection,
  Segment,
  StoryPart,
} from "@/bindings";

const HERE = dirname(fileURLToPath(import.meta.url));

interface Line {
  role: string;
  text: string;
}

function scriptOf(name: string): { title: string; lines: Line[] } {
  const text = readFileSync(join(HERE, "scripts", `${name}.txt`), "utf8");
  const title = /^# title:\s*(.+)$/m.exec(text)?.[1].trim() ?? name;
  const lines = text
    .split("\n")
    .filter((line) => line.trim() && !line.startsWith("#"))
    .map((line) => {
      const at = line.indexOf(":");
      return {
        role: line.slice(0, at).trim(),
        text: line.slice(at + 1).trim(),
      };
    });
  return { title, lines };
}

function expectedOf(name: string) {
  const text = readFileSync(join(HERE, "minutes", `${name}.txt`), "utf8");
  const field = (key: string) =>
    [...text.matchAll(new RegExp(`^# ${key}:\\s*(.+)$`, "gm"))].map((m) =>
      m[1].trim(),
    );
  return {
    people: (field("people")[0] ?? "").split(",").map((name) => name.trim()),
    tasks: field("task").map((line) => {
      const [what, owner] = line.split("|").map((part) => part.trim());
      return { what, owner };
    }),
    decisions: field("expect")
      .filter((line) => line.startsWith("decisions"))
      .map((line) => line.split("|").slice(1).join("|").trim()),
  };
}

/** Pairs of letters, for finding the line a task was said in. */
const pairs = (text: string) => {
  const bare = text.replace(/\s/g, "");
  const out = new Set<string>();
  for (let at = 0; at + 1 < bare.length; at++) out.add(bare.slice(at, at + 2));
  return out;
};
const overlap = (a: string, b: string) => {
  const mine = pairs(a);
  let n = 0;
  for (const pair of pairs(b)) if (mine.has(pair)) n++;
  return n;
};

/** The meeting made from practice script `name`. */
export function syntheticMeeting(name: string, repeat = 1): Meeting {
  const script = scriptOf(name);
  const expected = expectedOf(name);
  const roles = [...new Set(script.lines.map((line) => line.role))];
  // "최도윤 팀장" for the role "팀장", as the expected minutes name them.
  const named = (role: string) =>
    expected.people.find((person) => person.endsWith(role)) ?? role;

  const segments: Segment[] = [];
  let ms = 4_000;
  for (let round = 0; round < repeat; round++) {
    for (const line of script.lines) {
      const length = Array.from(line.text).length * 190 + 700;
      segments.push({
        start_ms: ms,
        end_ms: ms + length,
        speaker: roles.indexOf(line.role) + 1,
        text: line.text,
      });
      ms += length + 500;
    }
  }
  const quoteOf = (line: Segment) =>
    Array.from(line.text).slice(0, 24).join("");
  const source = (line: Segment) => ({
    ms: line.start_ms + 200,
    quote: quoteOf(line),
  });
  const entry = (
    text: string,
    owner: string,
    line: Segment | undefined,
  ): Entry => ({
    text,
    owner,
    due: "",
    sources: line ? [source(line)] : [],
    reasons: [],
  });

  const tasks: Entry[] = [];
  const decisions: Entry[] = [];
  for (let round = 0; round < repeat; round++) {
    const lines = segments.slice(
      round * script.lines.length,
      (round + 1) * script.lines.length,
    );
    for (const task of expected.tasks) {
      const said = lines.reduce((best, line) =>
        overlap(line.text, task.what) > overlap(best.text, task.what)
          ? line
          : best,
      );
      tasks.push(entry(task.what, task.owner, said));
    }
    for (const pattern of expected.decisions) {
      const said = lines.find((line) => new RegExp(pattern).test(line.text));
      if (said) decisions.push(entry(said.text, "", said));
    }
  }
  // The story: the script in three parts (ten for a long meeting), told in
  // the scripts' own words.
  const count = repeat > 1 ? 10 : 3;
  const size = Math.ceil(segments.length / count);
  const story: StoryPart[] = Array.from({ length: count }, (_, part) => {
    const lines = segments.slice(part * size, (part + 1) * size);
    return {
      title: `${script.title} ${part + 1}부`,
      text: lines
        .slice(0, 8)
        .map((line) => line.text)
        .join(" "),
      sources: lines.slice(0, 1).map(source),
    };
  });

  const sections: MinutesSection[] = [
    { key: "actions", title: "할 일", kind: "actions", entries: tasks },
    { key: "decisions", title: "결정한 것", kind: "items", entries: decisions },
  ];
  const started = Date.UTC(2026, 10, 20, 5, 0);
  const meeting: Meeting = {
    id: `synthetic-${name}`,
    title: script.title,
    started_at_ms: started,
    duration_ms: ms,
    origin: "recorded",
    audio_file: "녹음.wav",
    status: "done",
    place: "3층 회의실",
    people: expected.people,
    transcript: {
      language: "ko",
      model: "synthetic",
      segments,
      speakers: roles.map((role, index) => ({
        id: index + 1,
        name: named(role),
      })),
    },
    minutes: [
      {
        template_id: "meeting",
        template_name: "회의",
        title: script.title,
        summary: story.map((part) => part.text).join(" "),
        story,
        sections,
        verified: tasks.length + decisions.length,
        to_check: 0,
        dropped: 0,
        written_by: "synthetic",
      },
    ],
  };
  return meeting;
}
