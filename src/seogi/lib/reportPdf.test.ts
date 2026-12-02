// bun src/seogi/lib/reportPdf.test.ts   (REPORT_OUT=dir also writes the PDFs)
//
// The report is really made from a made-up meeting (eval/synthetic): a
// PDF whose cross-reference points at every object, with page 1 the
// summary picture, the type embedded as a subset that a reader can map
// back to letters, every page numbered, and a two-hour meeting kept to four
// pages.

import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";
import { syntheticMeeting } from "../../../eval/synthetic/meeting";
import ko from "../i18n/ko";
import { clock, hm } from "./format";
import { reportOf, type ReportWords } from "./report";
import { reportLabels, reportPdf, type Cover } from "./reportPdf";
import { readTtf } from "./ttf";

const FONTS = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../../node_modules/pretendard/dist/public/static/alternative",
);
const font = (weight: string) =>
  readTtf(
    new Uint8Array(readFileSync(join(FONTS, `Pretendard-${weight}.ttf`))),
  );
const fonts = { medium: font("Medium"), bold: font("Bold") };

// The font: Korean, Latin and the marks the report uses all have glyphs.
for (const letter of "회의 보고서 ABC 123 「」…·–") {
  assert.notEqual(fonts.medium.glyph(letter.codePointAt(0)!), 0, letter);
}
// A subset keeps the glyphs asked for and is far smaller than the font.
{
  const glyphs = Array.from("가나다", (c) =>
    fonts.medium.glyph(c.codePointAt(0)!),
  );
  const subset = fonts.medium.subset(glyphs);
  const again = readTtf(subset);
  assert.equal(again.unitsPerEm, fonts.medium.unitsPerEm);
  assert.ok(subset.length < 400_000, `${subset.length} bytes`);
  for (const glyph of glyphs)
    assert.equal(again.advance(glyph), fonts.medium.advance(glyph));
}

const words: ReportWords = {
  untitled: ko.untitled,
  customer: (name) => ko.card.customer.replace("{{name}}", name),
  speaker: (name) => name,
};
const table = ko.report as Record<string, string>;
const labels = reportLabels(
  (key, values = {}) =>
    table[key].replace(/\{\{(\w+)\}\}/g, (_, name: string) =>
      String(values[name]),
    ),
  (ms) => new Date(ms).toISOString().slice(0, 10),
  (start, length) => `${hm(start)} – ${hm(start + length)} (${clock(length)})`,
);
// An 8 × 11 picture standing in for the summary card.
const cover: Cover = {
  jpeg: Uint8Array.from(
    atob(
      "/9j/4AAQSkZJRgABAQAAAQABAAD/4gHYSUNDX1BST0ZJTEUAAQEAAAHIAAAAAAQwAABtbnRyUkdCIFhZWiAH4AABAAEAAAAAAABhY3NwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQAA9tYAAQAAAADTLQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAlkZXNjAAAA8AAAACRyWFlaAAABFAAAABRnWFlaAAABKAAAABRiWFlaAAABPAAAABR3dHB0AAABUAAAABRyVFJDAAABZAAAAChnVFJDAAABZAAAAChiVFJDAAABZAAAAChjcHJ0AAABjAAAADxtbHVjAAAAAAAAAAEAAAAMZW5VUwAAAAgAAAAcAHMAUgBHAEJYWVogAAAAAAAAb6IAADj1AAADkFhZWiAAAAAAAABimQAAt4UAABjaWFlaIAAAAAAAACSgAAAPhAAAts9YWVogAAAAAAAA9tYAAQAAAADTLXBhcmEAAAAAAAQAAAACZmYAAPKnAAANWQAAE9AAAApbAAAAAAAAAABtbHVjAAAAAAAAAAEAAAAMZW5VUwAAACAAAAAcAEcAbwBvAGcAbABlACAASQBuAGMALgAgADIAMAAxADb/2wBDAAYEBQYFBAYGBQYHBwYIChAKCgkJChQODwwQFxQYGBcUFhYaHSUfGhsjHBYWICwgIyYnKSopGR8tMC0oMCUoKSj/2wBDAQcHBwoIChMKChMoGhYaKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCj/wAARCAALAAgDASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAj/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFQEBAQAAAAAAAAAAAAAAAAAAAQL/xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oADAMBAAIRAxEAPwCnAEF//9k=",
    ),
    (c) => c.charCodeAt(0),
  ),
  width: 8,
  height: 11,
};

const latin1 = (bytes: Uint8Array) => new TextDecoder("latin1").decode(bytes);

/** The objects of a PDF by number, checked against its cross-reference. */
function objects(pdf: Uint8Array): Map<number, string> {
  const text = latin1(pdf);
  assert.ok(text.startsWith("%PDF-1.4"));
  assert.ok(text.trimEnd().endsWith("%%EOF"));
  const xref = Number(/startxref\n(\d+)/.exec(text)![1]);
  assert.equal(text.slice(xref, xref + 4), "xref");
  const offsets = [...text.slice(xref).matchAll(/(\d{10}) 00000 n/g)].map((m) =>
    Number(m[1]),
  );
  const out = new Map<number, string>();
  offsets.forEach((offset, index) => {
    const head = `${index + 1} 0 obj`;
    assert.equal(text.slice(offset, offset + head.length), head);
    out.set(index + 1, text.slice(offset, text.indexOf("\nendobj", offset)));
  });
  return out;
}

/** The decompressed data of a stream object. */
function streamOf(pdf: Uint8Array, object: string): string {
  const text = latin1(pdf);
  const at = text.indexOf(object) + object.indexOf("stream\n") + 7;
  const length = Number(
    /\/Length (\d+)/.exec(object.slice(object.indexOf("/Filter")))![1],
  );
  return latin1(inflateSync(pdf.subarray(at, at + length)));
}

async function check(name: string, repeat: number, maxPages: number) {
  const meeting = syntheticMeeting(name, repeat);
  const report = reportOf(meeting, words);
  const { bytes, pages } = await reportPdf(report, fonts, labels, cover);
  if (process.env.REPORT_OUT) {
    mkdirSync(process.env.REPORT_OUT, { recursive: true });
    writeFileSync(join(process.env.REPORT_OUT, `${name}-${repeat}.pdf`), bytes);
  }
  const all = objects(bytes);
  const pageObjects = [...all.values()].filter((o) =>
    o.includes("/Type /Page "),
  );
  assert.equal(pageObjects.length, pages);
  assert.ok(
    pages >= 2 && pages <= maxPages,
    `${name}×${repeat}: ${pages} pages`,
  );
  // Page 1 holds the picture; the font is embedded, as a subset, with its
  // way back to letters.
  assert.match(pageObjects[0], /\/XObject << \/Im1 /);
  assert.ok([...all.values()].some((o) => o.includes("/FontFile2")));
  assert.ok(
    [...all.values()].some((o) =>
      /\/BaseFont \/[A-Z]{6}\+Pretendard-Medium/.test(o),
    ),
  );
  const unicode = [...all.values()].find(
    (o) =>
      o.includes("/FlateDecode") && streamOf(bytes, o).includes("beginbfchar"),
  );
  assert.ok(unicode, "no ToUnicode map");
  const map = streamOf(bytes, unicode);
  const hex = (text: string) =>
    Array.from(text, (c) => c.charCodeAt(0).toString(16).padStart(4, "0")).join(
      "",
    );
  for (const letter of "할일주요대사")
    assert.ok(map.includes(`<${hex(letter)}>`), letter);
  // Every page carries its number.
  const contents = pageObjects.map(
    (o) => all.get(Number(/\/Contents (\d+) 0 R/.exec(o)![1]))!,
  );
  const glyphsOf = (text: string) =>
    Array.from(text, (c) =>
      fonts.medium.glyph(c.codePointAt(0)!).toString(16).padStart(4, "0"),
    ).join("");
  contents.forEach((content, index) => {
    assert.ok(
      streamOf(bytes, content).includes(
        `<${glyphsOf(`${index + 1} / ${pages}`)}>`,
      ),
      `page ${index + 1}`,
    );
  });
  // Small enough to send: the font is a subset.
  assert.ok(bytes.length < 600_000, `${bytes.length} bytes`);
  return { pages, report, bytes: bytes.length };
}

{
  const short = await check("internal_4spk", 1, 3);
  assert.ok(
    short.report.tasks && short.report.story && short.report.lines.length > 0,
  );
  // Two hours of the same meeting: the caps keep it to four pages.
  const long = await check("internal_4spk", 36, 4);
  assert.ok(
    long.report.durationMs > 2 * 60 * 60 * 1000 - 10 * 60 * 1000,
    `${long.report.durationMs}`,
  );
  assert.ok(long.report.tasks!.more > 0);
  await check("consult_3spk", 1, 3);
  // 시안 결정 (#239) has its part when options were compared.
  {
    const report = {
      ...short.report,
      choices: {
        rows: [
          {
            area: "객실",
            status: "정함: 3번",
            decided: true,
            quote: "객실은 3번으로 할게요",
            ms: 6000,
            flagged: false,
          },
          {
            area: "1층 로비",
            status: "미정: 실장님이 예산을 보고 조합해 고르기로 함",
            decided: false,
            quote: "로비는 제가 예산 보고 다음 주까지 정리해 드릴게요",
            ms: 21000,
            flagged: true,
          },
        ],
        more: 0,
      },
    };
    const { bytes } = await reportPdf(report, fonts, labels, cover);
    if (process.env.REPORT_OUT)
      writeFileSync(join(process.env.REPORT_OUT, "choices.pdf"), bytes);
    const all = objects(bytes);
    // Both weights' maps back to letters: the heading is set in bold.
    const map = [...all.values()]
      .filter(
        (o) =>
          o.includes("/FlateDecode") &&
          streamOf(bytes, o).includes("beginbfchar"),
      )
      .map((o) => streamOf(bytes, o))
      .join("");
    for (const letter of "시안결정객실로비")
      assert.ok(
        map.includes(`<${letter.charCodeAt(0).toString(16).padStart(4, "0")}>`),
        letter,
      );
  }
  console.log(
    `reportPdf: ok (${short.pages} and ${long.pages} pages, ${long.bytes} bytes)`,
  );
}
