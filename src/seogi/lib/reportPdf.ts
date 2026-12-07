// The meeting report set on A4 pages: page 1 is the one-page summary as the
// card draws it (the same picture 한 장 요약.pdf holds), then the tasks, the
// design choices (when options were compared), the story and the lines as
// said, set as text in Pretendard, which goes into
// the file (only the letters used), so it reads the same on any computer
// and its words can be found and copied. Every page has the meeting's
// header and its number.

import { clock } from "./format";
import {
  A4_POINTS,
  PdfDocument,
  type PdfFont,
  type PdfPage,
  type Rgb,
} from "./pdf";
import type { Report, ReportTask } from "./report";
import type { Ttf } from "./ttf";

/** The words the pages are set with, from the screens' texts. */
export interface ReportLabels {
  /** "회의 보고서", the document's title after the meeting's. */
  report: string;
  /** "2026년 11월 20일 (금)" and "14:00 – 15:58", from the report's times. */
  day: (ms: number) => string;
  time: (startMs: number, durationMs: number) => string;
  place: string;
  people: string;
  morePeople: (n: number) => string;
  tasks: string;
  task: string;
  who: string;
  due: string;
  at: string;
  toCheck: string;
  done: string;
  moreTasks: (n: number) => string;
  /** "시안 결정", and the rows left out for room. */
  choices: string;
  moreChoices: (n: number) => string;
  story: string;
  moreStory: (n: number) => string;
  lines: string;
  linesLead: string;
  foot: string;
  page: (page: number, pages: number) => string;
}

/** The picture of the one-page summary, a JPEG. */
export interface Cover {
  jpeg: Uint8Array;
  width: number;
  height: number;
}

/** The two weights the report is set in. */
export interface ReportFonts {
  medium: Ttf;
  bold: Ttf;
}

// The page, in points.
const PAGE = A4_POINTS;
const LEFT = 54;
const RIGHT = PAGE.width - 54;
const WIDTH = RIGHT - LEFT;
/** Where the text of a page may start and must end. */
const TOP = 88;
const BOTTOM = PAGE.height - 56;
/** The column for times on the left of the tasks, story and lines. */
const KEY = 46;

// Colours: ink on paper, greys for what is around it, red only for what
// needs a look (as the app's light paper).
const INK: Rgb = [0.13, 0.12, 0.11];
const SOFT: Rgb = [0.3, 0.29, 0.27];
const QUIET: Rgb = [0.45, 0.44, 0.42];
const RULE: Rgb = [0.8, 0.79, 0.77];
const RED: Rgb = [0.76, 0.18, 0.15];

interface Style {
  font: PdfFont;
  size: number;
  lead: number;
  rgb: Rgb;
}

/** Splits `text` into lines no wider than `width` (the first `first`),
 *  between words, and inside a word only when it is wider than a line. */
function wrap(
  doc: PdfDocument,
  style: Style,
  text: string,
  width: number,
  first = width,
): string[] {
  const out: string[] = [];
  let line = "";
  const room = () => (out.length === 0 ? first : width);
  const fits = (candidate: string) =>
    doc.width(style.font, style.size, candidate) <= room();
  for (const word of text.split(" ").filter(Boolean)) {
    const candidate = line ? `${line} ${word}` : word;
    if (fits(candidate)) {
      line = candidate;
      continue;
    }
    if (line) {
      out.push(line);
      line = "";
    }
    if (fits(word)) {
      line = word;
      continue;
    }
    // A word wider than the line: broken between letters.
    for (const letter of word) {
      if (line && !fits(line + letter)) {
        out.push(line);
        line = "";
      }
      line += letter;
    }
  }
  if (line || out.length === 0) out.push(line);
  return out;
}

/** `text` cut with "…" to fit `width` on one line. */
function fit(
  doc: PdfDocument,
  style: Style,
  text: string,
  width: number,
): string {
  if (doc.width(style.font, style.size, text) <= width) return text;
  const all = Array.from(text);
  while (
    all.length > 0 &&
    doc.width(style.font, style.size, `${all.join("")}…`) > width
  ) {
    all.pop();
  }
  return `${all.join("").trimEnd()}…`;
}

/** Builds the report's PDF. `cover` is the one-page summary for page 1;
 *  without it the report starts with the tasks. */
export async function reportPdf(
  report: Report,
  fonts: ReportFonts,
  labels: ReportLabels,
  cover: Cover | null,
): Promise<{ bytes: Uint8Array; pages: number }> {
  const doc = new PdfDocument(PAGE, `${report.title} · ${labels.report}`);
  const medium = doc.font(fonts.medium);
  const bold = doc.font(fonts.bold);
  const style = (
    font: PdfFont,
    size: number,
    rgb: Rgb,
    lead = size * 1.55,
  ): Style => ({
    font,
    size,
    lead,
    rgb,
  });
  const body = style(medium, 9.5, INK, 15);
  const small = style(medium, 8, QUIET, 12);
  const note = style(medium, 8.5, SOFT, 13);
  const heading = style(bold, 13, INK);
  const strong = style(bold, 10, INK, 15);

  const say = (
    page: PdfPage,
    s: Style,
    x: number,
    y: number,
    text: string,
    rgb = s.rgb,
  ) => page.text(s.font, s.size, x, y, text, rgb);
  const right = (
    page: PdfPage,
    s: Style,
    x: number,
    y: number,
    text: string,
    rgb = s.rgb,
  ) => say(page, s, x - doc.width(s.font, s.size, text), y, text, rgb);

  // The header every page carries: the title and when, then where and who.
  const headerLine = [
    report.customer,
    report.place ? `${labels.place} ${report.place}` : "",
    report.people.length > 0
      ? `${labels.people} ${report.people.join(", ")}${
          report.morePeople > 0
            ? ` ${labels.morePeople(report.morePeople)}`
            : ""
        }`
      : "",
  ]
    .filter(Boolean)
    .join("  ·  ");
  const when = `${labels.day(report.startedAtMs)}  ${labels.time(
    report.startedAtMs,
    report.durationMs,
  )}`;
  const header = (page: PdfPage) => {
    const titleStyle = style(bold, 11, INK);
    const whenWidth = doc.width(note.font, note.size, when);
    say(
      page,
      titleStyle,
      LEFT,
      44,
      fit(doc, titleStyle, report.title, WIDTH - whenWidth - 16),
    );
    right(page, note, RIGHT, 44, when);
    if (headerLine)
      say(page, small, LEFT, 59, fit(doc, small, headerLine, WIDTH));
    page.line(LEFT, 67, RIGHT, 67, 0.6, RULE);
  };

  const pages: PdfPage[] = [];
  const newPage = () => {
    const page = doc.page();
    header(page);
    pages.push(page);
    return page;
  };

  // Page 1: the one-page summary, as large as the page holds under the header.
  if (cover) {
    const page = newPage();
    const top = 80;
    const bottom = PAGE.height - 44;
    const scale = Math.min(WIDTH / cover.width, (bottom - top) / cover.height);
    const width = cover.width * scale;
    const height = cover.height * scale;
    const x = (PAGE.width - width) / 2;
    page.jpeg(cover.jpeg, cover.width, cover.height, {
      x,
      y: top,
      width,
      height,
    });
    page.line(x, top, x + width, top, 0.5, RULE);
    page.line(x + width, top, x + width, top + height, 0.5, RULE);
    page.line(x, top + height, x + width, top + height, 0.5, RULE);
    page.line(x, top, x, top + height, 0.5, RULE);
  }

  // The text pages, flowing from one part into the next.
  let page: PdfPage | null = null;
  let y = TOP;
  /** Room for `height` more points, on a new page when this one is full. */
  const room = (height: number) => {
    if (!page || y + height > BOTTOM) {
      page = newPage();
      y = TOP;
    }
    return page;
  };
  const part = (title: string, firstItem: number) => {
    const at = room(44 + firstItem);
    if (y > TOP) y += 14;
    say(at, heading, LEFT, y + 10, title);
    y += 26;
    return at;
  };

  if (report.tasks) {
    const taskWidth = WIDTH - KEY - 96 - 84 - 20;
    const whoX = LEFT + KEY + taskWidth + 10;
    const dueX = whoX + 96 + 10;
    const rowOf = (task: ReportTask) => {
      const text = wrap(doc, body, task.text, taskWidth);
      const who = task.who ? wrap(doc, note, task.who, 96) : [];
      const due = task.due ? wrap(doc, note, task.due, 84) : [];
      const marks = (task.flagged ? 1 : 0) + (task.done ? 1 : 0);
      const lines = Math.max(
        text.length,
        who.length,
        due.length,
        1 + marks * 0.85,
      );
      return { text, who, due, height: lines * body.lead + 10 };
    };
    const anyDue = report.tasks.groups.some((group) =>
      group.tasks.some((task) => task.due),
    );
    const firstRow = rowOf(report.tasks.groups[0].tasks[0]);
    part(labels.tasks, 22 + firstRow.height);
    const columns = (at: PdfPage) => {
      say(at, small, LEFT, y + 8, labels.at);
      say(at, small, LEFT + KEY, y + 8, labels.task);
      say(at, small, whoX, y + 8, labels.who);
      if (anyDue) say(at, small, dueX, y + 8, labels.due);
      y += 14;
      at.line(LEFT, y, RIGHT, y, 0.6, RULE);
    };
    columns(room(0));
    for (const group of report.tasks.groups) {
      if (group.title) {
        const at = room(24 + rowOf(group.tasks[0]).height);
        say(at, strong, LEFT, y + 18, group.title);
        y += 24;
        at.line(LEFT, y, RIGHT, y, 0.4, RULE);
      }
      for (const task of group.tasks) {
        const row = rowOf(task);
        const before = pages.length;
        const at = room(row.height);
        if (pages.length !== before) columns(at);
        const base = y + 5 + body.size;
        if (task.ms !== null) {
          say(
            at,
            small,
            LEFT,
            base,
            clock(task.ms),
            task.flagged ? RED : QUIET,
          );
        }
        let mark = base;
        if (task.flagged) {
          mark += body.lead * 0.85;
          say(at, style(medium, 7, RED), LEFT, mark, labels.toCheck);
        }
        if (task.done) {
          mark += body.lead * 0.85;
          say(at, style(medium, 7, QUIET), LEFT, mark, labels.done);
        }
        row.text.forEach((line, index) =>
          say(
            at,
            body,
            LEFT + KEY,
            base + index * body.lead,
            line,
            task.done ? QUIET : INK,
          ),
        );
        row.who.forEach((line, index) =>
          say(at, note, whoX, base + index * body.lead, line),
        );
        row.due.forEach((line, index) =>
          say(at, note, dueX, base + index * body.lead, line),
        );
        y += row.height;
        at.line(LEFT, y, RIGHT, y, 0.3, RULE);
      }
    }
    if (report.tasks.more > 0) {
      const at = room(20);
      say(at, small, LEFT + KEY, y + 14, labels.moreTasks(report.tasks.more));
      y += 20;
    }
  }

  // One row per area: the area, then how it stands and the words it rests
  // on, quoted as transcribed.
  if (report.choices) {
    const areaWidth = 110;
    const statusX = LEFT + KEY + areaWidth + 10;
    const statusWidth = RIGHT - statusX;
    const rows = report.choices.rows.map((row) => {
      const area = wrap(doc, strong, row.area, areaWidth);
      const status = wrap(doc, body, row.status, statusWidth);
      const quote = row.quote
        ? wrap(doc, note, `「${row.quote}」`, statusWidth)
        : [];
      const left = area.length * strong.lead;
      const right = status.length * body.lead + quote.length * note.lead;
      const marks = row.flagged ? body.lead * 0.85 : 0;
      return {
        row,
        area,
        status,
        quote,
        height: Math.max(left, right, body.lead + marks) + 10,
      };
    });
    part(labels.choices, rows[0].height);
    for (const one of rows) {
      const at = room(one.height);
      const base = y + 5 + body.size;
      if (one.row.ms !== null) {
        say(
          at,
          small,
          LEFT,
          base,
          clock(one.row.ms),
          one.row.flagged ? RED : QUIET,
        );
      }
      if (one.row.flagged) {
        say(
          at,
          style(medium, 7, RED),
          LEFT,
          base + body.lead * 0.85,
          labels.toCheck,
        );
      }
      one.area.forEach((line, index) =>
        say(at, strong, LEFT + KEY, base + index * strong.lead, line),
      );
      let line = base;
      for (const text of one.status) {
        say(at, body, statusX, line, text, one.row.decided ? INK : SOFT);
        line += body.lead;
      }
      for (const text of one.quote) {
        say(at, note, statusX, line, text, QUIET);
        line += note.lead;
      }
      y += one.height;
      at.line(LEFT, y, RIGHT, y, 0.3, RULE);
    }
    if (report.choices.more > 0) {
      const at = room(20);
      say(
        at,
        small,
        LEFT + KEY,
        y + 14,
        labels.moreChoices(report.choices.more),
      );
      y += 20;
    }
  }

  if (report.story) {
    const textWidth = WIDTH - KEY;
    const blocks = report.story.parts.map((one) => ({
      ...one,
      lines: wrap(doc, body, one.text, textWidth),
      titleLines: one.title ? wrap(doc, strong, one.title, textWidth) : [],
    }));
    const heightOf = (block: (typeof blocks)[number]) =>
      block.titleLines.length * strong.lead +
      block.lines.length * body.lead +
      12;
    part(labels.story, heightOf(blocks[0]));
    for (const block of blocks) {
      const at = room(heightOf(block));
      let line = y + body.size;
      if (block.ms !== null) say(at, small, LEFT, line, clock(block.ms));
      for (const title of block.titleLines) {
        say(at, strong, LEFT + KEY, line, title);
        line += strong.lead;
      }
      for (const text of block.lines) {
        say(at, body, LEFT + KEY, line, text);
        line += body.lead;
      }
      y += heightOf(block);
    }
    if (report.story.more > 0) {
      const at = room(18);
      say(at, small, LEFT + KEY, y + 8, labels.moreStory(report.story.more));
      y += 18;
    }
  }

  if (report.lines.length > 0) {
    const textWidth = WIDTH - KEY;
    const blocks = report.lines.map((line) => {
      // A long name is cut so the line as said keeps most of its room.
      const name = fit(
        doc,
        style(bold, 9, SOFT),
        line.speaker,
        textWidth * 0.4,
      );
      const speaker = `${name}  `;
      const speakerWidth = doc.width(strong.font, 9, speaker);
      const text = `「${line.text}」`;
      return {
        ...line,
        speaker,
        speakerWidth,
        lines: wrap(doc, body, text, textWidth, textWidth - speakerWidth),
      };
    });
    const heightOf = (block: (typeof blocks)[number]) =>
      block.lines.length * body.lead + 8;
    const first = part(labels.lines, 18 + heightOf(blocks[0]));
    say(first, small, LEFT, y + 2, labels.linesLead);
    y += 14;
    for (const block of blocks) {
      const at = room(heightOf(block));
      const base = y + body.size;
      say(at, small, LEFT, base, clock(block.ms));
      say(at, style(bold, 9, SOFT), LEFT + KEY, base, block.speaker);
      block.lines.forEach((line, index) =>
        say(
          at,
          body,
          LEFT + KEY + (index === 0 ? block.speakerWidth : 0),
          base + index * body.lead,
          line,
        ),
      );
      y += heightOf(block);
    }
  }

  // The foot of every page, now that the pages are counted.
  pages.forEach((at, index) => {
    const base = PAGE.height - 30;
    say(at, small, LEFT, base, labels.foot);
    right(at, small, RIGHT, base, labels.page(index + 1, pages.length));
  });

  return { bytes: await doc.bytes(), pages: pages.length };
}

/** The pages' words from the screens' texts: `say` looks up a key under
 *  `report.` (with `{{n}}` filled in); `day` and `time` write the times. */
export function reportLabels(
  say: (key: string, values?: Record<string, number>) => string,
  day: (ms: number) => string,
  time: (startMs: number, durationMs: number) => string,
): ReportLabels {
  return {
    report: say("title"),
    day,
    time,
    place: say("place"),
    people: say("people"),
    morePeople: (n) => say("morePeople", { n }),
    tasks: say("tasks"),
    task: say("task"),
    who: say("who"),
    due: say("due"),
    at: say("at"),
    toCheck: say("toCheck"),
    done: say("done"),
    moreTasks: (n) => say("moreTasks", { n }),
    choices: say("choices"),
    moreChoices: (n) => say("moreChoices", { n }),
    story: say("story"),
    moreStory: (n) => say("moreStory", { n }),
    lines: say("lines"),
    linesLead: say("linesLead"),
    foot: say("foot"),
    page: (page, pages) => say("page", { page, pages }),
  };
}
