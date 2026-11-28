// Makes the macOS installer window's background (src-tauri/dmg/background.tiff)
// from its source, src-tauri/dmg/background.svg:
//
//   bun run make:dmg-background [svg] [tiff] [--png out-prefix]
//
// The SVG is drawn in Chromium with the bundled Pretendard (node_modules),
// once at 1x and once at 2x, and the two pictures go into one TIFF: 72 dpi
// for the 1x one, 144 dpi for the 2x one. This is the layout `tiffutil
// -cathidpicheck` writes, and how Finder takes a background that stays sharp
// on a Retina screen; the window shows it at the 1x size in points.
// --png also writes <prefix>.png and <prefix>@2x.png, to look at.
// CHROMIUM_PATH points at a Chromium when Playwright's own is not installed.

import { readFileSync, writeFileSync } from "node:fs";
import { deflateSync } from "node:zlib";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "@playwright/test";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const pngAt = args.indexOf("--png");
const pngPrefix = pngAt >= 0 ? args.splice(pngAt, 2)[1] : null;
const svgPath = resolve(args[0] ?? join(root, "src-tauri/dmg/background.svg"));
const tiffPath = resolve(
  args[1] ?? join(root, "src-tauri/dmg/background.tiff"),
);

const svg = readFileSync(svgPath, "utf8");
const size = /<svg[^>]*\swidth="(\d+)"[^>]*\sheight="(\d+)"/.exec(svg);
if (!size) throw new Error(`${svgPath}: the <svg> needs a width and height`);
const [width, height] = [Number(size[1]), Number(size[2])];

const fonts = join(root, "node_modules/pretendard/dist/public/static");
const face = (weight, file) =>
  `@font-face{font-family:Pretendard;font-weight:${weight};` +
  `src:url("${pathToFileURL(join(fonts, file))}")}`;
const html =
  `<!doctype html><meta charset="utf-8"><style>` +
  face(400, "Pretendard-Regular.otf") +
  face(500, "Pretendard-Medium.otf") +
  face(600, "Pretendard-SemiBold.otf") +
  face(700, "Pretendard-Bold.otf") +
  `html,body{margin:0;background:#000}svg{display:block}</style>` +
  svg.replace(/<!--[\s\S]*?-->/g, "");

/** Draws the SVG at `scale` and returns its pixels as RGB rows. */
async function draw(browser, scale) {
  const page = await browser.newPage({
    viewport: { width, height },
    deviceScaleFactor: scale,
  });
  await page.goto(pathToFileURL(join(root, "index.html")).href);
  await page.setContent(html);
  await page.evaluate(async () => {
    await document.fonts.ready;
    for (const w of ["400", "500"])
      await document.fonts.load(`${w} 12px Pretendard`);
  });
  const loaded = await page.evaluate(() =>
    ["400", "500"].every((w) =>
      [...document.fonts].some((f) => f.weight === w && f.status === "loaded"),
    ),
  );
  if (!loaded) throw new Error("Pretendard did not load (bun install?)");
  const png = await page.screenshot({ clip: { x: 0, y: 0, width, height } });
  const rgba = await page.evaluate(async (data) => {
    const img = new Image();
    img.src = `data:image/png;base64,${data}`;
    await img.decode();
    const canvas = document.createElement("canvas");
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(img, 0, 0);
    const px = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
    let s = "";
    for (let i = 0; i < px.length; i += 0x8000) {
      s += String.fromCharCode(...px.subarray(i, i + 0x8000));
    }
    return btoa(s);
  }, png.toString("base64"));
  await page.close();
  const w = width * scale;
  const h = height * scale;
  const src = Buffer.from(rgba, "base64");
  const rgb = Buffer.alloc(w * h * 3);
  for (let i = 0, j = 0; i < src.length; i += 4, j += 3) {
    rgb[j] = src[i];
    rgb[j + 1] = src[i + 1];
    rgb[j + 2] = src[i + 2];
  }
  return { w, h, rgb, png };
}

/**
 * One TIFF with several pictures, each an RGB strip compressed with
 * deflate after the horizontal predictor (both read by macOS's ImageIO).
 */
function tiff(images) {
  const SHORT = 3;
  const LONG = 4;
  const RATIONAL = 5;
  const parts = [Buffer.from("II*\0\0\0\0\0", "binary")];
  let offset = 8;
  const push = (buf) => {
    const at = offset;
    parts.push(buf);
    offset += buf.length;
    if (offset % 2) {
      parts.push(Buffer.alloc(1));
      offset += 1;
    }
    return at;
  };
  const ifdOffsets = [];
  for (const { w, h, rgb, dpi } of images) {
    const rows = Buffer.from(rgb);
    for (let y = 0; y < h; y++) {
      const row = y * w * 3;
      for (let x = w - 1; x > 0; x--) {
        for (let c = 0; c < 3; c++) {
          const i = row + x * 3 + c;
          rows[i] = (rows[i] - rows[i - 3]) & 0xff;
        }
      }
    }
    const strip = deflateSync(rows, { level: 9 });
    const stripAt = push(strip);
    const bits = Buffer.alloc(6);
    [8, 8, 8].forEach((v, i) => bits.writeUInt16LE(v, i * 2));
    const bitsAt = push(bits);
    const res = Buffer.alloc(8);
    res.writeUInt32LE(dpi, 0);
    res.writeUInt32LE(1, 4);
    const resAt = push(res);
    const tags = [
      [256, LONG, 1, w],
      [257, LONG, 1, h],
      [258, SHORT, 3, bitsAt],
      [259, SHORT, 1, 8],
      [262, SHORT, 1, 2],
      [273, LONG, 1, stripAt],
      [277, SHORT, 1, 3],
      [278, LONG, 1, h],
      [279, LONG, 1, strip.length],
      [282, RATIONAL, 1, resAt],
      [283, RATIONAL, 1, resAt],
      [284, SHORT, 1, 1],
      [296, SHORT, 1, 2],
      [317, SHORT, 1, 2],
    ];
    const ifd = Buffer.alloc(2 + tags.length * 12 + 4);
    ifd.writeUInt16LE(tags.length, 0);
    tags.forEach(([tag, type, count, value], i) => {
      const at = 2 + i * 12;
      ifd.writeUInt16LE(tag, at);
      ifd.writeUInt16LE(type, at + 2);
      ifd.writeUInt32LE(count, at + 4);
      if (type === SHORT && count === 1) ifd.writeUInt16LE(value, at + 8);
      else ifd.writeUInt32LE(value, at + 8);
    });
    ifdOffsets.push([push(ifd), ifd.length]);
  }
  const out = Buffer.concat(parts);
  out.writeUInt32LE(ifdOffsets[0][0], 4);
  for (let i = 0; i + 1 < ifdOffsets.length; i++) {
    const [at, len] = ifdOffsets[i];
    out.writeUInt32LE(ifdOffsets[i + 1][0], at + len - 4);
  }
  return out;
}

const browser = await chromium.launch(
  process.env.CHROMIUM_PATH
    ? { executablePath: process.env.CHROMIUM_PATH }
    : {},
);
try {
  const one = await draw(browser, 1);
  const two = await draw(browser, 2);
  writeFileSync(
    tiffPath,
    tiff([
      { ...one, dpi: 72 },
      { ...two, dpi: 144 },
    ]),
  );
  if (pngPrefix) {
    writeFileSync(`${pngPrefix}.png`, one.png);
    writeFileSync(`${pngPrefix}@2x.png`, two.png);
  }
  console.log(`${tiffPath}: ${one.w}x${one.h} and ${two.w}x${two.h}`);
} finally {
  await browser.close();
}
