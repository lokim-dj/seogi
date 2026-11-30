// A one-page PDF holding one JPEG picture that fills the page: enough for
// printing the summary card on A4, with no PDF library in the app. The
// picture goes in as it is (DCTDecode), so nothing is drawn again.

import type { Ttf } from "./ttf";

/** A4 in PDF points (1/72 inch). */
export const A4_POINTS = { width: 595.28, height: 841.89 } as const;

/**
 * A PDF of one page `page` points large, filled by the JPEG `jpeg` that is
 * `width` × `height` pixels.
 */
export function jpegPdf(
  jpeg: Uint8Array,
  width: number,
  height: number,
  page: { width: number; height: number } = A4_POINTS,
): Uint8Array {
  const encoder = new TextEncoder();
  const parts: Uint8Array[] = [];
  const offsets: number[] = [];
  let length = 0;
  const put = (part: Uint8Array | string) => {
    const bytes = typeof part === "string" ? encoder.encode(part) : part;
    parts.push(bytes);
    length += bytes.length;
  };
  const object = (body: () => void) => {
    offsets.push(length);
    put(`${offsets.length} 0 obj\n`);
    body();
    put("\nendobj\n");
  };
  const w = page.width.toFixed(2);
  const h = page.height.toFixed(2);
  const draw = `q ${w} 0 0 ${h} 0 0 cm /Im0 Do Q`;

  // The header, with a comment of high bytes so tools take the file as binary.
  put("%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
  object(() => put("<< /Type /Catalog /Pages 2 0 R >>"));
  object(() => put("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"));
  object(() =>
    put(
      `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${w} ${h}] ` +
        "/Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>",
    ),
  );
  object(() => {
    put(
      `<< /Type /XObject /Subtype /Image /Width ${width} /Height ${height} ` +
        "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode " +
        `/Length ${jpeg.length} >>\nstream\n`,
    );
    put(jpeg);
    put("\nendstream");
  });
  object(() => put(`<< /Length ${draw.length} >>\nstream\n${draw}\nendstream`));

  const xref = length;
  put(`xref\n0 ${offsets.length + 1}\n0000000000 65535 f \n`);
  for (const offset of offsets) {
    put(`${String(offset).padStart(10, "0")} 00000 n \n`);
  }
  put(
    `trailer\n<< /Size ${offsets.length + 1} /Root 1 0 R >>\n` +
      `startxref\n${xref}\n%%EOF\n`,
  );

  const out = new Uint8Array(length);
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

// ---------------------------------------------------------------------------
// A PDF of many pages with text set in an embedded TrueType font, for the
// meeting report. Still no PDF library: the font goes in as a subset (only
// the glyphs the document uses, see ./ttf), named glyph by glyph (Identity-H)
// with a table back to the letters, so the text can be found and copied.

/** A colour as red, green and blue from 0 to 1. */
export type Rgb = readonly [number, number, number];

/** A font added to a document. */
export interface PdfFont {
  readonly key: string;
  readonly ttf: Ttf;
}

interface FontUse extends PdfFont {
  /** glyph → the letters it stands for. */
  used: Map<number, string>;
}

interface Picture {
  key: string;
  jpeg: Uint8Array;
  width: number;
  height: number;
}

const num = (value: number) => {
  const text = value.toFixed(2);
  return text.replace(/\.?0+$/, "") || "0";
};
const colour = (rgb: Rgb) => rgb.map(num).join(" ");

/** One page being drawn. Positions are in points from the top left. */
export class PdfPage {
  readonly ops: string[] = [];
  readonly fonts = new Set<FontUse>();
  readonly pictures = new Set<Picture>();
  constructor(
    private readonly doc: PdfDocument,
    readonly width: number,
    readonly height: number,
  ) {}

  /** `text` on one line, its baseline at `y`. */
  text(
    font: PdfFont,
    size: number,
    x: number,
    y: number,
    text: string,
    rgb: Rgb,
  ) {
    const use = this.doc.use(font);
    this.fonts.add(use);
    let hex = "";
    for (const letter of text) {
      const glyph = use.ttf.glyph(letter.codePointAt(0) ?? 0);
      if (!use.used.has(glyph)) use.used.set(glyph, letter);
      hex += glyph.toString(16).padStart(4, "0");
    }
    if (!hex) return;
    this.ops.push(
      `BT ${colour(rgb)} rg /${use.key} ${num(size)} Tf ` +
        `${num(x)} ${num(this.height - y)} Td <${hex}> Tj ET`,
    );
  }

  /** A straight line `thick` points wide. */
  line(
    x1: number,
    y1: number,
    x2: number,
    y2: number,
    thick: number,
    rgb: Rgb,
  ) {
    this.ops.push(
      `${colour(rgb)} RG ${num(thick)} w ${num(x1)} ${num(this.height - y1)} m ` +
        `${num(x2)} ${num(this.height - y2)} l S`,
    );
  }

  /** A JPEG `width` × `height` pixels drawn into the box at `x`, `y`. */
  jpeg(
    jpeg: Uint8Array,
    width: number,
    height: number,
    box: { x: number; y: number; width: number; height: number },
  ) {
    const picture = this.doc.picture(jpeg, width, height);
    this.pictures.add(picture);
    this.ops.push(
      `q ${num(box.width)} 0 0 ${num(box.height)} ${num(box.x)} ` +
        `${num(this.height - box.y - box.height)} cm /${picture.key} Do Q`,
    );
  }
}

/** Squeezes a stream (FlateDecode). */
async function deflate(bytes: Uint8Array): Promise<Uint8Array> {
  const stream = new Blob([bytes as BlobPart])
    .stream()
    .pipeThrough(new CompressionStream("deflate"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

/** A text string for the document's details, in UTF-16 as PDF wants. */
function textString(text: string): string {
  let hex = "FEFF";
  for (let at = 0; at < text.length; at++) {
    hex += text.charCodeAt(at).toString(16).padStart(4, "0");
  }
  return `<${hex}>`;
}

/** The table from glyphs back to letters, so text is found and copied. */
function toUnicode(used: Map<number, string>): string {
  const lines: string[] = [];
  const entries = [...used].filter(([glyph]) => glyph !== 0);
  for (let at = 0; at < entries.length; at += 100) {
    const chunk = entries.slice(at, at + 100);
    lines.push(`${chunk.length} beginbfchar`);
    for (const [glyph, letters] of chunk) {
      let hex = "";
      for (let index = 0; index < letters.length; index++) {
        hex += letters.charCodeAt(index).toString(16).padStart(4, "0");
      }
      lines.push(`<${glyph.toString(16).padStart(4, "0")}> <${hex}>`);
    }
    lines.push("endbfchar");
  }
  return [
    "/CIDInit /ProcSet findresource begin",
    "12 dict begin",
    "begincmap",
    "/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def",
    "/CMapName /Adobe-Identity-UCS def",
    "/CMapType 2 def",
    "1 begincodespacerange",
    "<0000> <FFFF>",
    "endcodespacerange",
    ...lines,
    "endcmap",
    "CMapName currentdict /CMap defineresource pop",
    "end",
    "end",
  ].join("\n");
}

/** A six-letter tag for a subset font's name, from what it holds. */
function subsetTag(glyphs: number[], seed: string): string {
  let hash = 2166136261;
  for (const value of [
    ...glyphs,
    ...Array.from(seed, (c) => c.charCodeAt(0)),
  ]) {
    hash = Math.imul(hash ^ value, 16777619) >>> 0;
  }
  let tag = "";
  for (let index = 0; index < 6; index++) {
    tag += String.fromCharCode(65 + (hash % 26));
    hash = Math.floor(hash / 26) + index * 7919;
  }
  return tag;
}

/** A document of pages, written out with `bytes()`. */
export class PdfDocument {
  private readonly pages: PdfPage[] = [];
  private readonly fontUses = new Map<string, FontUse>();
  private readonly pictureList: Picture[] = [];

  constructor(
    private readonly size: { width: number; height: number } = A4_POINTS,
    private readonly title = "",
  ) {}

  /** Adds a font to set text in. */
  font(ttf: Ttf): PdfFont {
    const key = `F${this.fontUses.size + 1}`;
    const use: FontUse = { key, ttf, used: new Map() };
    this.fontUses.set(key, use);
    return use;
  }

  /** @internal */
  use(font: PdfFont): FontUse {
    const use = this.fontUses.get(font.key);
    if (!use) throw new Error("a font of another document");
    return use;
  }

  /** @internal */
  picture(jpeg: Uint8Array, width: number, height: number): Picture {
    const found = this.pictureList.find((picture) => picture.jpeg === jpeg);
    if (found) return found;
    const picture = {
      key: `Im${this.pictureList.length + 1}`,
      jpeg,
      width,
      height,
    };
    this.pictureList.push(picture);
    return picture;
  }

  /** How wide `text` is set in `font` at `size` points. */
  width(font: PdfFont, size: number, text: string): number {
    const { ttf } = font;
    let units = 0;
    for (const letter of text) {
      units += ttf.advance(ttf.glyph(letter.codePointAt(0) ?? 0));
    }
    return (units * size) / ttf.unitsPerEm;
  }

  /** Whether the font has a glyph for every letter of `text`. */
  covers(font: PdfFont, text: string): boolean {
    for (const letter of text) {
      if (font.ttf.glyph(letter.codePointAt(0) ?? 0) === 0) return false;
    }
    return true;
  }

  /** Starts a new page at the end. */
  page(): PdfPage {
    const page = new PdfPage(this, this.size.width, this.size.height);
    this.pages.push(page);
    return page;
  }

  get pageCount(): number {
    return this.pages.length;
  }

  /** The finished file. */
  async bytes(): Promise<Uint8Array> {
    const encoder = new TextEncoder();
    // Object numbers, given before anything is written.
    let next = 3; // 1: catalog, 2: page tree
    const info = next++;
    const pageIds = this.pages.map(() => ({ page: next++, content: next++ }));
    const pictureIds = new Map(this.pictureList.map((p) => [p.key, next++]));
    const fontIds = new Map(
      [...this.fontUses.values()]
        .filter((use) => use.used.size > 0)
        .map((use) => [
          use.key,
          {
            type0: next++,
            cid: next++,
            descriptor: next++,
            file: next++,
            unicode: next++,
          },
        ]),
    );

    const bodies = new Map<number, (string | Uint8Array)[]>();
    const stream = async (dict: string, data: Uint8Array) => {
      const packed = await deflate(data);
      return [
        `<< ${dict} /Filter /FlateDecode /Length ${packed.length} >>\nstream\n`,
        packed,
        "\nendstream",
      ];
    };

    const w = num(this.size.width);
    const h = num(this.size.height);
    bodies.set(1, ["<< /Type /Catalog /Pages 2 0 R >>"]);
    bodies.set(2, [
      `<< /Type /Pages /Kids [${pageIds.map((ids) => `${ids.page} 0 R`).join(" ")}] ` +
        `/Count ${pageIds.length} >>`,
    ]);
    bodies.set(info, [
      `<< /Title ${textString(this.title)} /Producer ${textString("Seogi")} >>`,
    ]);

    for (const [index, page] of this.pages.entries()) {
      const ids = pageIds[index];
      const fonts = [...page.fonts]
        .filter((use) => fontIds.has(use.key))
        .map((use) => `/${use.key} ${fontIds.get(use.key)!.type0} 0 R`)
        .join(" ");
      const pictures = [...page.pictures]
        .map((picture) => `/${picture.key} ${pictureIds.get(picture.key)} 0 R`)
        .join(" ");
      bodies.set(ids.page, [
        `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${w} ${h}] ` +
          `/Resources << /Font << ${fonts} >> /XObject << ${pictures} >> >> ` +
          `/Contents ${ids.content} 0 R >>`,
      ]);
      bodies.set(
        ids.content,
        await stream("", encoder.encode(page.ops.join("\n"))),
      );
    }

    for (const picture of this.pictureList) {
      bodies.set(pictureIds.get(picture.key)!, [
        `<< /Type /XObject /Subtype /Image /Width ${picture.width} ` +
          `/Height ${picture.height} /ColorSpace /DeviceRGB /BitsPerComponent 8 ` +
          `/Filter /DCTDecode /Length ${picture.jpeg.length} >>\nstream\n`,
        picture.jpeg,
        "\nendstream",
      ]);
    }

    for (const use of this.fontUses.values()) {
      const ids = fontIds.get(use.key);
      if (!ids) continue;
      const { ttf } = use;
      const scale = 1000 / ttf.unitsPerEm;
      const glyphs = [...use.used.keys()].sort((a, b) => a - b);
      const name = `${subsetTag(glyphs, ttf.name)}+${ttf.name}`;
      const widths = glyphs
        .map((glyph) => `${glyph} [${Math.round(ttf.advance(glyph) * scale)}]`)
        .join(" ");
      bodies.set(ids.type0, [
        `<< /Type /Font /Subtype /Type0 /BaseFont /${name} /Encoding /Identity-H ` +
          `/DescendantFonts [${ids.cid} 0 R] /ToUnicode ${ids.unicode} 0 R >>`,
      ]);
      bodies.set(ids.cid, [
        `<< /Type /Font /Subtype /CIDFontType2 /BaseFont /${name} ` +
          "/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> " +
          `/FontDescriptor ${ids.descriptor} 0 R /CIDToGIDMap /Identity ` +
          `/DW ${Math.round(ttf.advance(0) * scale)} /W [${widths}] >>`,
      ]);
      bodies.set(ids.descriptor, [
        `<< /Type /FontDescriptor /FontName /${name} /Flags 4 ` +
          `/FontBBox [${ttf.bbox.map((v) => Math.round(v * scale)).join(" ")}] ` +
          `/ItalicAngle 0 /Ascent ${Math.round(ttf.ascent * scale)} ` +
          `/Descent ${Math.round(ttf.descent * scale)} ` +
          `/CapHeight ${Math.round(ttf.capHeight * scale)} /StemV 80 ` +
          `/FontFile2 ${ids.file} 0 R >>`,
      ]);
      const file = ttf.subset(glyphs);
      bodies.set(ids.file, await stream(`/Length1 ${file.length}`, file));
      bodies.set(
        ids.unicode,
        await stream("", encoder.encode(toUnicode(use.used))),
      );
    }

    // Written in number order, with the table of where each one starts.
    const parts: Uint8Array[] = [];
    let length = 0;
    const put = (part: string | Uint8Array) => {
      const bytes = typeof part === "string" ? encoder.encode(part) : part;
      parts.push(bytes);
      length += bytes.length;
    };
    put("%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    const count = next - 1;
    const offsets: number[] = [];
    for (let id = 1; id <= count; id++) {
      offsets.push(length);
      put(`${id} 0 obj\n`);
      for (const part of bodies.get(id) ?? ["null"]) put(part);
      put("\nendobj\n");
    }
    const xref = length;
    put(`xref\n0 ${count + 1}\n0000000000 65535 f \n`);
    for (const offset of offsets) {
      put(`${String(offset).padStart(10, "0")} 00000 n \n`);
    }
    put(
      `trailer\n<< /Size ${count + 1} /Root 1 0 R /Info ${info} 0 R >>\n` +
        `startxref\n${xref}\n%%EOF\n`,
    );
    const out = new Uint8Array(length);
    let at = 0;
    for (const part of parts) {
      out.set(part, at);
      at += part.length;
    }
    return out;
  }
}
