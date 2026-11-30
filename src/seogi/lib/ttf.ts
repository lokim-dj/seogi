// A TrueType font read just far enough to set text in a PDF: which glyph a
// letter is, how wide it is, and a copy of the font that keeps only the
// glyphs a document uses (the others are left empty), so the report carries
// its type without carrying the whole font. Glyph numbers stay as they are,
// so the PDF can name glyphs by their number (Identity).

/** The parts of a TrueType font a PDF needs. */
export interface Ttf {
  /** Font units per em (2048 for Pretendard). */
  unitsPerEm: number;
  ascent: number;
  descent: number;
  capHeight: number;
  /** [xMin, yMin, xMax, yMax] in font units. */
  bbox: [number, number, number, number];
  /** The PostScript name, letters only. */
  name: string;
  /** The glyph for a code point; 0 (the missing glyph) when there is none. */
  glyph(codePoint: number): number;
  /** How far a glyph moves the pen, in font units. */
  advance(glyph: number): number;
  /** The font with only `glyphs` (and the parts they are made of) kept. */
  subset(glyphs: Iterable<number>): Uint8Array;
}

type Tables = Map<string, { offset: number; length: number }>;

function tablesOf(view: DataView): Tables {
  const tables: Tables = new Map();
  const count = view.getUint16(4);
  for (let index = 0; index < count; index++) {
    const at = 12 + index * 16;
    const tag = String.fromCharCode(
      view.getUint8(at),
      view.getUint8(at + 1),
      view.getUint8(at + 2),
      view.getUint8(at + 3),
    );
    tables.set(tag, {
      offset: view.getUint32(at + 8),
      length: view.getUint32(at + 12),
    });
  }
  return tables;
}

/** The code point → glyph table, from the best Unicode subtable there is. */
function cmapOf(view: DataView, start: number): (codePoint: number) => number {
  const count = view.getUint16(start + 2);
  let format4 = -1;
  let format12 = -1;
  for (let index = 0; index < count; index++) {
    const at = start + 4 + index * 8;
    const platform = view.getUint16(at);
    const encoding = view.getUint16(at + 2);
    const offset = start + view.getUint32(at + 4);
    const format = view.getUint16(offset);
    const unicode = platform === 0 || (platform === 3 && encoding !== 0);
    if (!unicode) continue;
    if (format === 12) format12 = offset;
    if (format === 4 && format4 < 0) format4 = offset;
  }
  const map = new Map<number, number>();
  if (format12 >= 0) {
    const groups = view.getUint32(format12 + 12);
    for (let index = 0; index < groups; index++) {
      const at = format12 + 16 + index * 12;
      const first = view.getUint32(at);
      const last = view.getUint32(at + 4);
      const glyph = view.getUint32(at + 8);
      for (let code = first; code <= last; code++) {
        map.set(code, glyph + code - first);
      }
    }
  } else if (format4 >= 0) {
    const segments = view.getUint16(format4 + 6) / 2;
    const ends = format4 + 14;
    const starts = ends + segments * 2 + 2;
    const deltas = starts + segments * 2;
    const ranges = deltas + segments * 2;
    for (let index = 0; index < segments; index++) {
      const end = view.getUint16(ends + index * 2);
      const first = view.getUint16(starts + index * 2);
      const delta = view.getInt16(deltas + index * 2);
      const rangeAt = ranges + index * 2;
      const range = view.getUint16(rangeAt);
      for (let code = first; code <= end && code !== 0xffff; code++) {
        let glyph: number;
        if (range === 0) {
          glyph = (code + delta) & 0xffff;
        } else {
          const at = rangeAt + range + (code - first) * 2;
          glyph = view.getUint16(at);
          if (glyph !== 0) glyph = (glyph + delta) & 0xffff;
        }
        if (glyph !== 0) map.set(code, glyph);
      }
    }
  }
  return (codePoint) => map.get(codePoint) ?? 0;
}

// Flags of a part of a composite glyph.
const ARG_WORDS = 0x0001;
const HAS_SCALE = 0x0008;
const MORE = 0x0020;
const X_AND_Y_SCALE = 0x0040;
const TWO_BY_TWO = 0x0080;

/** The glyphs a composite glyph is drawn from. */
function partsOf(glyf: Uint8Array): number[] {
  const view = new DataView(glyf.buffer, glyf.byteOffset, glyf.byteLength);
  if (glyf.length < 10 || view.getInt16(0) >= 0) return [];
  const parts: number[] = [];
  let at = 10;
  for (;;) {
    const flags = view.getUint16(at);
    parts.push(view.getUint16(at + 2));
    at += 4 + (flags & ARG_WORDS ? 4 : 2);
    if (flags & HAS_SCALE) at += 2;
    else if (flags & X_AND_Y_SCALE) at += 4;
    else if (flags & TWO_BY_TWO) at += 8;
    if (!(flags & MORE) || at + 4 > glyf.length) return parts;
  }
}

function checksum(bytes: Uint8Array): number {
  const padded = new Uint8Array((bytes.length + 3) & ~3);
  padded.set(bytes);
  const view = new DataView(padded.buffer);
  let sum = 0;
  for (let at = 0; at < padded.length; at += 4) {
    sum = (sum + view.getUint32(at)) >>> 0;
  }
  return sum;
}

/** A TrueType font file with `tables`, in tag order. */
function fontFile(tables: [string, Uint8Array][]): Uint8Array {
  tables.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  const count = tables.length;
  let power = 1;
  while (power * 2 <= count) power *= 2;
  const headerLength = 12 + count * 16;
  let length = headerLength;
  for (const [, bytes] of tables) length += (bytes.length + 3) & ~3;
  const out = new Uint8Array(length);
  const view = new DataView(out.buffer);
  view.setUint32(0, 0x00010000);
  view.setUint16(4, count);
  view.setUint16(6, power * 16);
  view.setUint16(8, Math.log2(power));
  view.setUint16(10, count * 16 - power * 16);
  let offset = headerLength;
  tables.forEach(([tag, bytes], index) => {
    const at = 12 + index * 16;
    for (let letter = 0; letter < 4; letter++) {
      view.setUint8(at + letter, tag.charCodeAt(letter));
    }
    view.setUint32(at + 4, checksum(bytes));
    view.setUint32(at + 8, offset);
    view.setUint32(at + 12, bytes.length);
    out.set(bytes, offset);
    offset += (bytes.length + 3) & ~3;
  });
  return out;
}

/** Reads a TrueType font (`glyf` outlines, as Pretendard's .ttf files). */
export function readTtf(bytes: Uint8Array): Ttf {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tables = tablesOf(view);
  const table = (tag: string) => {
    const found = tables.get(tag);
    if (!found) throw new Error(`font without ${tag}`);
    return found;
  };
  const slice = (tag: string) => {
    const { offset, length } = table(tag);
    return bytes.slice(offset, offset + length);
  };

  const head = table("head").offset;
  const unitsPerEm = view.getUint16(head + 18);
  const bbox: [number, number, number, number] = [
    view.getInt16(head + 36),
    view.getInt16(head + 38),
    view.getInt16(head + 40),
    view.getInt16(head + 42),
  ];
  const longLoca = view.getInt16(head + 50) === 1;
  const hhea = table("hhea").offset;
  const ascent = view.getInt16(hhea + 4);
  const descent = view.getInt16(hhea + 6);
  const metrics = view.getUint16(hhea + 34);
  const glyphCount = view.getUint16(table("maxp").offset + 4);
  const os2 = tables.get("OS/2");
  const capHeight =
    os2 && os2.length >= 90 && view.getUint16(os2.offset) >= 2
      ? view.getInt16(os2.offset + 88)
      : Math.round(ascent * 0.7);
  const hmtx = table("hmtx").offset;
  const loca = table("loca").offset;
  const glyfAt = table("glyf").offset;
  // A subset has no cmap: the PDF names its glyphs by number.
  const cmap = tables.get("cmap");
  const glyph = cmap ? cmapOf(view, cmap.offset) : () => 0;

  const locaAt = (index: number) =>
    longLoca
      ? view.getUint32(loca + index * 4)
      : view.getUint16(loca + index * 2) * 2;
  const outline = (index: number) =>
    bytes.subarray(glyfAt + locaAt(index), glyfAt + locaAt(index + 1));

  return {
    unitsPerEm,
    ascent,
    descent,
    capHeight,
    bbox,
    name: postScriptName(view, tables.get("name")),
    glyph,
    advance(index) {
      const at = hmtx + Math.min(index, metrics - 1) * 4;
      return view.getUint16(at);
    },
    subset(glyphs) {
      // Every glyph asked for, the missing glyph, and the parts of each.
      const kept = new Set<number>([0]);
      const queue = [...glyphs];
      while (queue.length > 0) {
        const index = queue.pop()!;
        if (index < 0 || index >= glyphCount || kept.has(index)) continue;
        kept.add(index);
        queue.push(...partsOf(outline(index)));
      }
      let length = 0;
      for (const index of kept) length += (outline(index).length + 3) & ~3;
      const glyf = new Uint8Array(length);
      const newLoca = new Uint8Array((glyphCount + 1) * 4);
      const locaView = new DataView(newLoca.buffer);
      let at = 0;
      for (let index = 0; index < glyphCount; index++) {
        locaView.setUint32(index * 4, at);
        if (!kept.has(index)) continue;
        const piece = outline(index);
        glyf.set(piece, at);
        at += (piece.length + 3) & ~3;
      }
      locaView.setUint32(glyphCount * 4, at);

      const newHead = slice("head");
      const headView = new DataView(newHead.buffer);
      headView.setUint32(8, 0); // checkSumAdjustment: not needed in a PDF
      headView.setInt16(50, 1); // long offsets in loca

      // A post table that names no glyphs (format 3).
      const post = new Uint8Array(32);
      const postView = new DataView(post.buffer);
      postView.setUint32(0, 0x00030000);

      const parts: [string, Uint8Array][] = [
        ["head", newHead],
        ["hhea", slice("hhea")],
        ["maxp", slice("maxp")],
        ["hmtx", slice("hmtx")],
        ["loca", newLoca],
        ["glyf", glyf],
        ["post", post],
      ];
      for (const tag of ["OS/2", "cvt ", "fpgm", "prep"]) {
        if (tables.has(tag)) parts.push([tag, slice(tag)]);
      }
      return fontFile(parts);
    },
  };
}

/** The font's PostScript name (name ID 6), kept to letters a PDF name may
 *  carry. */
function postScriptName(
  view: DataView,
  name: { offset: number; length: number } | undefined,
): string {
  const fallback = "Font";
  if (!name) return fallback;
  const count = view.getUint16(name.offset + 2);
  const strings = name.offset + view.getUint16(name.offset + 4);
  for (let index = 0; index < count; index++) {
    const at = name.offset + 6 + index * 12;
    if (view.getUint16(at + 6) !== 6) continue;
    const platform = view.getUint16(at);
    const length = view.getUint16(at + 8);
    const offset = strings + view.getUint16(at + 10);
    let text = "";
    if (platform === 3 || platform === 0) {
      for (let char = 0; char < length; char += 2) {
        text += String.fromCharCode(view.getUint16(offset + char));
      }
    } else {
      for (let char = 0; char < length; char++) {
        text += String.fromCharCode(view.getUint8(offset + char));
      }
    }
    const clean = text.replace(/[^A-Za-z0-9-]/g, "");
    if (clean) return clean;
  }
  return fallback;
}
