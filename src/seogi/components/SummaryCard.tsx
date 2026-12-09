// The summary ("한 장 요약"): the minutes as a picture to send in a chat
// (1080 wide, as long as it needs) or to print (A4, as many pages as it
// needs), drawn as the chosen design A "신문 1면" up top, then every matter
// of the meeting with what came of it (#260). Saved into the meeting's own
// folder without asking where; the original recording is never touched.

import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type CheckReason,
  type Meeting,
  type TalkStats,
} from "@/bindings";
import { NS } from "../i18n";
import {
  cardOf,
  type Card,
  type CardFormat,
  type CardItem,
  type CardLine,
  type ItemKind,
} from "../lib/card";
import { baseName, clock, hm } from "../lib/format";
import { A4_POINTS, PdfDocument } from "../lib/pdf";
import { useLength, useSpeakerName } from "./common";
import { Mark } from "./Mark";
import pretendardVariable from "pretendard/dist/web/variable/woff2/PretendardVariable.woff2?url";

export type CardTheme = "dark" | "light";

/** The width the card is drawn on; every size is in its units. */
export const UNITS = 540;
/** Height over width: of the A4 page, and the least of the phone picture
 *  (a short meeting's is still the 4:5 card). */
const RATIO: Record<CardFormat, number> = { kakao: 5 / 4, a4: 297 / 210 };
/** How much larger than the drawing the saved picture is: 1080 pixels wide
 *  for the phone picture, 200 dots an inch for the A4 page. */
const SCALE: Record<CardFormat, number> = { kakao: 2, a4: 1654 / UNITS };

/** "11월 20일 (금)", the day of the masthead. */
function dayOf(ms: number, lang: string): string {
  const d = new Date(ms);
  const day = new Intl.DateTimeFormat(lang, {
    month: "long",
    day: "numeric",
  }).format(d);
  const weekday = new Intl.DateTimeFormat(lang, { weekday: "short" }).format(d);
  return `${day} (${weekday})`;
}

function Time({ line }: { line: CardLine }) {
  if (line.ms === null) return <span />;
  return (
    <span className={`sc-k${line.doubted ? " sc-red" : ""}`}>
      {clock(line.ms)}
    </span>
  );
}

/** A number with what it counts, set in the line's ink; the rest quieter. */
const FIGURE =
  /\d[\d,]*(?:\.\d+)?\s*(?:억|천만|만\s*원|만원|만|천\s*원|천|원|mm|밀리|cm|센티|미터|m²|㎡|평|%|퍼센트|개월|주|일|시|분|월|년|연동|짝|개|장|cm)?/g;
function Figures({ text }: { text: string }) {
  const parts: React.ReactNode[] = [];
  let last = 0;
  for (const found of text.matchAll(FIGURE)) {
    const at = found.index ?? 0;
    if (at > last) parts.push(text.slice(last, at));
    parts.push(<b key={at}>{found[0]}</b>);
    last = at + found[0].length;
  }
  if (last < text.length) parts.push(text.slice(last));
  return <>{parts}</>;
}

/** The mark before a line, saying what it is without a word. */
function KindMark({ kind }: { kind: ItemKind }) {
  const line = {
    fill: "none",
    stroke: "currentColor",
    strokeWidth: 1.6,
    strokeLinecap: "round" as const,
    strokeLinejoin: "round" as const,
  };
  return (
    <svg viewBox="0 0 12 12" aria-hidden="true" className={`sc-mk sc-${kind}`}>
      {kind === "decided" ? (
        <path d="M2.2 6.4 4.8 9 9.8 3.2" {...line} />
      ) : kind === "open" ? (
        <circle cx="6" cy="6" r="3.6" {...line} strokeWidth={1.3} />
      ) : kind === "wish" ? (
        <path d="M8.5 2.8 5 6l3.5 3.2M5 6h-.5" {...line} strokeWidth={1.4} />
      ) : kind === "worry" ? (
        <path d="M6 2.6v4.2M6 9.2v.1" {...line} strokeWidth={1.6} />
      ) : (
        <path d="M3 6h6" {...line} strokeWidth={1.3} />
      )}
    </svg>
  );
}

/** Marks a block the A4 pages may break before, and gives it the room
 *  that moves it to the next page when it would run over this one's end. */
type Blocks = (key: string) => {
  "data-blk": string;
  style: React.CSSProperties | undefined;
};

function Items({
  items,
  at,
  blk,
}: {
  items: CardItem[];
  /** Where the lines are, to name each one's block. */
  at: string;
  blk: Blocks;
}) {
  const { t } = useTranslation(NS);
  return (
    <ul className="sc-items">
      {items.map((item, index) => (
        <li
          key={index}
          className={`sc-it sc-it-${item.kind}`}
          {...blk(`${at}-${index}`)}
        >
          <KindMark kind={item.kind} />
          <span className="sc-tx">
            {item.kind === "worry" ? "「" : null}
            <Figures text={item.text} />
            {item.kind === "worry" ? "」" : null}
            {item.flagged ? (
              <span className="sc-red sc-note"> {t("card.toCheck")}</span>
            ) : null}
          </span>
          <Time line={item} />
        </li>
      ))}
    </ul>
  );
}

function Lines({
  lines,
  at,
  blk,
}: {
  lines: CardLine[];
  at: string;
  blk: Blocks;
}) {
  const { t } = useTranslation(NS);
  return (
    <ol>
      {lines.map((line, index) => (
        <li key={index} {...blk(`${at}-${index}`)}>
          <span>
            <span className="sc-tx">
              <Figures text={line.text} />
            </span>
            {line.flagged ? (
              <span className="sc-who">
                <span className="sc-red">{t("card.toCheck")}</span>
                {line.note ? ` · ${line.note}` : ""}
              </span>
            ) : line.note ? (
              <span className="sc-who">{line.note}</span>
            ) : null}
          </span>
          <Time line={line} />
        </li>
      ))}
    </ol>
  );
}

/** As many dots as there are, filled or ringed: a count seen, not read. */
function Dots({ n, ring = false }: { n: number; ring?: boolean }) {
  const shown = Math.min(n, 24);
  return (
    <span className="sc-dots" aria-hidden="true">
      {Array.from({ length: shown }, (_, index) => (
        <i key={index} className={ring ? "sc-ring" : undefined} />
      ))}
      {n > shown ? <em>+{n - shown}</em> : null}
    </span>
  );
}

/** A speaker's mark in their tone. */
function Glyph({ tone }: { tone: number | null }) {
  if (tone === null) return null;
  return (
    <span style={{ color: `var(--sp${tone})` }}>
      <Mark tight color="currentColor" className="sc-gl" />{" "}
    </span>
  );
}

/** How the drawing is cut into A4 pages: the room put before a block so
 *  it starts the next page rather than run over this one's end, by the
 *  block's name, and how many pages there are; in the drawing's units. The
 *  phone picture is one long page: none. */
export interface CardLayout {
  gaps: Record<string, number>;
  pages: number;
}

/** A4's page in the drawing's units, and the margins kept at its top and
 *  bottom when a block moves to the next page. */
const PAGE = UNITS * RATIO.a4;
const PAGE_TOP = 28;
const PAGE_BOTTOM = 26;

/** Where the pages of the drawing `node` (at `width`) break: each block
 *  (a heading, a line) that would run over a page's end starts the next
 *  page instead. A heading marked to keep with the next block moves with
 *  it, so it never ends a page alone. */
function pagesOf(node: HTMLElement, width: number): CardLayout {
  const u = width / UNITS;
  const blocks = Array.from(node.querySelectorAll<HTMLElement>("[data-blk]"));
  const gaps: Record<string, number> = {};
  let shift = 0;
  blocks.forEach((block, index) => {
    const top = block.offsetTop / u + shift;
    // A heading keeps with what follows it: through every block marked to
    // keep, to the first one that is not.
    let last = index;
    while (
      blocks[last].dataset.keep !== undefined &&
      last + 1 < blocks.length
    ) {
      last += 1;
    }
    const tail = blocks[last];
    const bottom =
      (tail.offsetTop + tail.offsetHeight - block.offsetTop) / u + top;
    const height = bottom - top;
    const page = Math.floor(top / PAGE);
    const end = (page + 1) * PAGE - PAGE_BOTTOM;
    const fits = height <= PAGE - PAGE_TOP - PAGE_BOTTOM;
    const atTop = top <= page * PAGE + PAGE_TOP + 1;
    if (bottom > end && fits && !atTop) {
      const gap = (page + 1) * PAGE + PAGE_TOP - top;
      gaps[block.dataset.blk ?? ""] = gap;
      shift += gap;
    }
  });
  const pages = Math.max(1, Math.ceil((node.scrollHeight / u + shift) / PAGE));
  return { gaps, pages };
}

/** The card drawn from `card`, `width` pixels wide. */
function CardDrawing({
  card,
  format,
  theme,
  width,
  layout,
  cuts = false,
  drawing,
}: {
  card: Card;
  format: CardFormat;
  theme: CardTheme;
  width: number;
  layout: CardLayout | null;
  /** Shows where the A4 pages break (on the screen, not in the file). */
  cuts?: boolean;
  drawing?: React.Ref<HTMLElement>;
}) {
  const { t, i18n } = useTranslation(NS);
  const length = useLength();
  const u = width / UNITS;
  const paged = format === "a4" && layout !== null;
  const style = {
    width,
    "--u": `${u}px`,
    height: paged ? Math.round(layout.pages * PAGE * u) : undefined,
    minHeight: paged ? undefined : Math.round(width * RATIO.kakao),
  } as React.CSSProperties;
  const blk: Blocks = (key) => {
    const room = layout?.gaps[key] ?? 0;
    return {
      "data-blk": key,
      style: room > 0 ? { marginTop: `calc(var(--u) * ${room})` } : undefined,
    };
  };

  const meta = [
    `${dayOf(card.startedAtMs, i18n.language)} ${hm(card.startedAtMs)}`,
    card.durationMs > 0 ? length(card.durationMs) : "",
    card.kind ?? "",
  ].filter(Boolean);

  const { figures, flow, topics, rest, tasks, checks, share } = card;
  const tasksCount = figures.ours + figures.theirs;

  return (
    <article
      ref={drawing}
      className={`scard${theme === "light" ? " sc-light" : ""}`}
      style={style}
      data-card={format}
      data-pages={paged ? layout.pages : undefined}
    >
      {cuts && paged
        ? Array.from({ length: layout.pages - 1 }, (_, index) => (
            <i
              key={index}
              className="sc-cut"
              style={{ top: Math.round((index + 1) * PAGE * u) }}
            />
          ))
        : null}

      <header className="sc-mast" {...blk("mast")}>
        <div className="sc-meta">{meta.join(" · ")}</div>
        <div className="min-w-0">
          <div className="sc-head">{card.title}</div>
          {card.sub ? <div className="sc-sub">{card.sub}</div> : null}
          {card.people.length > 0 ? (
            <div className="sc-ppl">
              {card.people.map((person, index) => (
                <span key={index}>
                  <Glyph tone={person.tone} />
                  {person.name}
                </span>
              ))}
            </div>
          ) : null}
        </div>
        <div className={`sc-flag${card.checkCount === 0 ? " sc-none" : ""}`}>
          <b>{card.checkCount}</b>
          {t("card.toCheck")}
        </div>
      </header>

      {card.summary ? (
        <p className="sc-lead" {...blk("lead")}>
          {card.summary}
        </p>
      ) : null}

      <div className="sc-figs" {...blk("figs")}>
        {figures.lead ? (
          <div>
            <div className="sc-lab">
              {t("card.budget")}
              <Time line={figures.lead.line} />
            </div>
            <div className="sc-big">
              {figures.lead.value}
              <small>{figures.lead.unit}</small>
            </div>
          </div>
        ) : null}
        <div>
          <div className="sc-lab">{t("card.decided")}</div>
          <div className="sc-num">{figures.decided}</div>
          <Dots n={figures.decided} />
        </div>
        <div>
          <div className="sc-lab">{t("card.undecided")}</div>
          <div className="sc-num">{figures.open}</div>
          <Dots n={figures.open} ring />
        </div>
        <div>
          <div className="sc-lab">{t("card.tasks")}</div>
          <div className="sc-num">{tasksCount}</div>
          {tasksCount > 0 && figures.sided ? (
            <div className="sc-split">
              {t("card.tasksSplit", {
                ours: figures.ours,
                theirs: figures.theirs,
              })}
            </div>
          ) : null}
        </div>
      </div>

      {flow ? (
        <div className="sc-flow" {...blk("flow")}>
          <div className="sc-lab">
            {t("card.flow")}
            <em>{length(flow.totalMs)}</em>
          </div>
          <div className="sc-band" role="img" aria-label={t("card.flow")}>
            {flow.ticks.map((tick, index) => (
              <i
                key={`t${index}`}
                className={`sc-tick${tick.red ? " sc-red" : ""}`}
                style={{ left: `${(tick.ms / flow.totalMs) * 100}%` }}
              />
            ))}
            {flow.parts[0].startMs > 0 ? (
              <i
                className="sc-bar"
                style={{
                  left: 0,
                  width: `calc(${(flow.parts[0].startMs / flow.totalMs) * 100}% - var(--u) * 2)`,
                  background: "var(--s2)",
                }}
              />
            ) : null}
            {flow.parts.map((part, index) => {
              const left = (part.startMs / flow.totalMs) * 100;
              const span = ((part.endMs - part.startMs) / flow.totalMs) * 100;
              return (
                <Fragment key={`p${index}`}>
                  <i
                    className="sc-bar"
                    style={{
                      left: `${left}%`,
                      width: `calc(${span}% - var(--u) * 2)`,
                      background: index % 2 === 0 ? "var(--t2)" : "var(--t3)",
                    }}
                  />
                  <i
                    className="sc-part"
                    style={{ left: `${left}%`, width: `${span}%` }}
                  >
                    <b>{part.n}</b> {part.title}
                    <small>{clock(part.startMs)}</small>
                  </i>
                </Fragment>
              );
            })}
          </div>
        </div>
      ) : null}

      {topics.length > 0 ? (
        <div className="sc-legend" {...blk("legend")}>
          {(["decided", "fact", "wish", "worry", "open"] as const).map(
            (kind) => (
              <span key={kind}>
                <KindMark kind={kind} />
                {t(`card.kind.${kind}`)}
              </span>
            ),
          )}
        </div>
      ) : null}

      {topics.map((topic) => {
        const decided = topic.items.filter(
          (item) => item.kind === "decided" && !item.flagged,
        ).length;
        const open = topic.items.filter((item) => item.kind === "open").length;
        return (
          <section key={topic.n} className="sc-topic">
            <div className="sc-th" {...blk(`t${topic.n}`)} data-keep="">
              <span className="sc-n">{topic.n}</span>
              <span className="sc-tt">{topic.title}</span>
              <span className="sc-state">
                <Dots n={decided} />
                <Dots n={open} ring />
              </span>
              {topic.ms !== null ? (
                <span className="sc-k">{clock(topic.ms)}</span>
              ) : null}
            </div>
            {topic.text ? (
              <p className="sc-ans" {...blk(`t${topic.n}a`)} data-keep="">
                {topic.text}
              </p>
            ) : null}
            {topic.items.length > 0 ? (
              <Items items={topic.items} at={`t${topic.n}i`} blk={blk} />
            ) : null}
          </section>
        );
      })}

      {rest.length > 0 ? (
        <section className="sc-topic">
          <div className="sc-th" {...blk("rest")} data-keep="">
            <span className="sc-n" />
            <span className="sc-tt">{t("card.rest")}</span>
          </div>
          <Items items={rest} at="rest-i" blk={blk} />
        </section>
      ) : null}

      {tasks.length > 0 ? (
        // Side by side on the phone picture; one under the other on A4,
        // where a page may break between any two tasks.
        <div
          className={`sc-row${tasks.length === 2 && format === "kakao" ? " sc-two sc-even" : " sc-stack"}`}
        >
          {tasks.map((group, index) => (
            <div key={group.title}>
              <div className="sc-lab" {...blk(`k${index}`)} data-keep="">
                {group.title}
                <em>{group.lines.length}</em>
              </div>
              <Lines lines={group.lines} at={`k${index}i`} blk={blk} />
            </div>
          ))}
        </div>
      ) : null}

      {checks ? (
        <div className="sc-row">
          <div>
            <div className="sc-lab" {...blk("c")} data-keep="">
              <span className="sc-red">{t("card.toCheck")}</span>
              <em>{checks.lines.length}</em>
            </div>
            <div className="sc-chk">
              <Lines lines={checks.lines} at="ci" blk={blk} />
            </div>
          </div>
        </div>
      ) : null}

      {share.length > 0 ? (
        <div className="sc-row sc-last" {...blk("share")}>
          <div>
            <div className="sc-lab">{t("card.share")}</div>
            <div className="sc-share">
              {share.map((piece, index) => (
                <i
                  key={index}
                  style={{
                    flex: Math.max(1, piece.percent),
                    background: `var(--sp${piece.tone})`,
                  }}
                />
              ))}
            </div>
            <div className="sc-who4">
              {share.map((piece, index) => (
                <div key={index}>
                  <Glyph tone={piece.tone} />
                  <span>{piece.name}</span> {piece.percent}
                </div>
              ))}
            </div>
          </div>
        </div>
      ) : null}

      <footer className="sc-foot" {...blk("foot")}>
        <span>{t("card.foot")}</span>
        <span className="sc-brand">
          <Mark color="currentColor" />
          {t("brand")}
        </span>
      </footer>
    </article>
  );
}

/**
 * The summary of `meeting`, `width` pixels wide. On A4 it is first drawn
 * whole, then the blocks that would run over a page's end are moved to the
 * next page; `onLayout` hears the pages it settled on. With `layout` given,
 * it is drawn so (the preview copies the saved drawing's).
 */
export function SummaryCardView({
  meeting,
  talk,
  format,
  theme,
  width,
  layout: fixed,
  cuts = false,
  onLayout,
}: {
  meeting: Meeting;
  talk: TalkStats | null;
  format: CardFormat;
  theme: CardTheme;
  width: number;
  layout?: CardLayout | null;
  cuts?: boolean;
  onLayout?: (layout: CardLayout) => void;
}) {
  const words = useCardWords();
  const drawing = useRef<HTMLElement | null>(null);
  const [fontsReady, setFontsReady] = useState(
    () => document.fonts?.status === "loaded",
  );
  // The layout for these inputs; new inputs are measured again.
  const [measured, setMeasured] = useState<{
    meeting: Meeting;
    talk: TalkStats | null;
    format: CardFormat;
    fontsReady: boolean;
    layout: CardLayout;
  } | null>(null);
  const same =
    measured !== null &&
    measured.meeting === meeting &&
    measured.talk === talk &&
    measured.format === format &&
    measured.fontsReady === fontsReady;
  const layout = fixed !== undefined ? fixed : same ? measured.layout : null;

  useEffect(() => {
    let on = true;
    void document.fonts?.ready.then(() => on && setFontsReady(true));
    return () => {
      on = false;
    };
  }, []);

  useLayoutEffect(() => {
    if (fixed !== undefined) return;
    if (same) {
      onLayout?.(measured.layout);
      return;
    }
    const node = drawing.current;
    if (!node) return;
    const found =
      format === "a4" ? pagesOf(node, width) : { gaps: {}, pages: 0 };
    setMeasured({ meeting, talk, format, fontsReady, layout: found });
  });

  return (
    <CardDrawing
      card={cardOf(meeting, talk, words)}
      format={format}
      theme={theme}
      width={width}
      layout={layout}
      cuts={cuts}
      drawing={drawing}
    />
  );
}

/** The card's words, from the screens' texts. */
export function useCardWords() {
  const { t } = useTranslation(NS);
  const speakerName = useSpeakerName();
  return {
    untitled: t("untitled"),
    customer: (name: string) => t("card.customer", { name }),
    speaker: speakerName,
    reason: (reason: CheckReason) =>
      t(`minutes.reason.${reason}`, {
        defaultValue: t("minutes.reason.weak_support"),
      }),
  };
}

/** The bundled Pretendard for the picture, so the saved file is set in the
 *  same type as the screen (and only it: no other font is fetched). A
 *  picture cannot load files, so the font goes in as data, one variable file
 *  for every weight the card uses; read once. */
let fontCss: Promise<string> | null = null;
function fontsAsData(): Promise<string> {
  fontCss ??= fetch(new URL(pretendardVariable, document.baseURI))
    .then(async (response) => {
      if (!response.ok) throw new Error(`font ${response.status}`);
      const bytes = new Uint8Array(await response.arrayBuffer());
      return `@font-face{font-family:"Pretendard Variable";src:url(data:font/woff2;base64,${base64(bytes)}) format("woff2-variations");font-weight:45 920;font-style:normal;}`;
    })
    .catch((error: unknown) => {
      fontCss = null;
      throw error;
    });
  return fontCss;
}

/** The card drawn on a canvas at the saved size. */
async function draw(
  node: HTMLElement,
  format: CardFormat,
): Promise<HTMLCanvasElement> {
  await document.fonts.ready;
  const [{ domToCanvas }, cssText] = await Promise.all([
    import("modern-screenshot"),
    fontsAsData(),
  ]);
  return domToCanvas(node, { scale: SCALE[format], font: { cssText } });
}

/** One A4 page of the drawing `node`, drawn on its own, so a long summary
 *  is never one canvas taller than a web view allows (WebView2 stops at
 *  32,767 pixels): a copy of the drawing, lifted by the pages before it,
 *  in a frame one page tall beside it, for as long as the picture is
 *  taken. The drawing itself is not touched. */
async function drawPage(
  node: HTMLElement,
  index: number,
  height: number,
): Promise<HTMLCanvasElement> {
  const frame = document.createElement("div");
  frame.style.cssText = `width:${node.offsetWidth}px;height:${height}px;overflow:hidden;`;
  const copy = node.cloneNode(true) as HTMLElement;
  copy.style.marginTop = `${-index * height}px`;
  frame.appendChild(copy);
  node.parentNode?.appendChild(frame);
  try {
    return await draw(frame, "a4");
  } finally {
    frame.remove();
  }
}

function blobOf(
  canvas: HTMLCanvasElement,
  type: string,
  quality?: number,
): Promise<Blob> {
  return new Promise((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob ? resolve(blob) : reject(new Error("no picture"))),
      type,
      quality,
    ),
  );
}

export function base64(bytes: Uint8Array): string {
  let text = "";
  for (let at = 0; at < bytes.length; at += 0x8000) {
    text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  }
  return btoa(text);
}

/** The phone picture as PNG bytes. */
async function pngOf(node: HTMLElement): Promise<Uint8Array> {
  const canvas = await draw(node, "kakao");
  return new Uint8Array(
    await (await blobOf(canvas, "image/png")).arrayBuffer(),
  );
}

/** The A4 pages as JPEG pictures, each drawn on its own at the drawing's
 *  page breaks; `most` of them from the first (the meeting report takes
 *  page 1 only). */
export async function a4Pictures(
  node: HTMLElement,
  most = Infinity,
): Promise<{ jpeg: Uint8Array; width: number; height: number }[]> {
  const pages = Math.max(1, Number(node.dataset.pages ?? 1));
  const height = node.offsetHeight / pages;
  const out: { jpeg: Uint8Array; width: number; height: number }[] = [];
  for (let index = 0; index < Math.min(pages, most); index++) {
    const canvas = await drawPage(node, index, height);
    const jpeg = new Uint8Array(
      await (await blobOf(canvas, "image/jpeg", 0.92)).arrayBuffer(),
    );
    out.push({ jpeg, width: canvas.width, height: canvas.height });
  }
  return out;
}

/** The A4 pages as a PDF, one picture filling each page. */
async function pdfOf(node: HTMLElement): Promise<Uint8Array> {
  const doc = new PdfDocument(A4_POINTS);
  for (const picture of await a4Pictures(node)) {
    doc.page().jpeg(picture.jpeg, picture.width, picture.height, {
      x: 0,
      y: 0,
      width: A4_POINTS.width,
      height: A4_POINTS.height,
    });
  }
  return doc.bytes();
}

type Done =
  | { what: "saved"; kind: "png" | "pdf"; name: string }
  | { what: "copied" }
  | { what: "failed" };

/** The card shown over the minutes, with saving and copying. */
export function SummaryCardDialog({
  meeting,
  onClose,
}: {
  meeting: Meeting;
  onClose: () => void;
}) {
  const { t } = useTranslation(NS);
  const [talk, setTalk] = useState<TalkStats | null>(null);
  const [format, setFormat] = useState<CardFormat>("kakao");
  const [theme, setTheme] = useState<CardTheme>(() =>
    window.matchMedia?.("(prefers-color-scheme: light)").matches
      ? "light"
      : "dark",
  );
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<Done | null>(null);
  const kakaoNode = useRef<HTMLDivElement | null>(null);
  const a4Node = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!meeting.transcript) return;
    void commands.seogiTalk(meeting.id).then((result) => {
      if (result.status === "ok") setTalk(result.data);
    });
  }, [meeting.id, meeting.transcript]);

  useEffect(() => {
    const away = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", away);
    return () => window.removeEventListener("keydown", away);
  }, [onClose]);

  const [layouts, setLayouts] = useState<Record<CardFormat, CardLayout | null>>(
    { kakao: null, a4: null },
  );
  const layoutOf = (shape: CardFormat) => (layout: CardLayout) =>
    setLayouts((now) =>
      now[shape] === layout ? now : { ...now, [shape]: layout },
    );

  const run = async (work: () => Promise<Done>) => {
    setBusy(true);
    setDone(null);
    try {
      setDone(await work());
    } catch (error) {
      console.error("summary card:", error);
      setDone({ what: "failed" });
    } finally {
      setBusy(false);
    }
  };

  const save = (kind: "png" | "pdf") =>
    run(async () => {
      setFormat(kind === "png" ? "kakao" : "a4");
      const node = (kind === "png" ? kakaoNode : a4Node).current
        ?.firstElementChild;
      if (!(node instanceof HTMLElement)) throw new Error("no card");
      const bytes = kind === "png" ? await pngOf(node) : await pdfOf(node);
      const result = await commands.seogiSaveSummaryCard(
        meeting.id,
        kind,
        base64(bytes),
      );
      if (result.status === "error") throw new Error(result.error);
      return { what: "saved", kind, name: baseName(result.data) };
    });

  const copy = () =>
    run(async () => {
      const node = kakaoNode.current?.firstElementChild;
      if (!(node instanceof HTMLElement)) throw new Error("no card");
      const result = await commands.seogiCopyImage(base64(await pngOf(node)));
      if (result.status === "error") throw new Error(result.error);
      return { what: "copied" };
    });

  const previewWidth = format === "kakao" ? 400 : 360;
  const toggle = (on: boolean) => (on ? "true" : "false");

  return (
    <div
      className="fixed inset-0 z-30 grid place-items-center overflow-auto bg-[var(--sh)] px-4 py-6"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t("card.title")}
        className="w-fit max-w-full p-5 rounded-[12px] bg-s1 shadow-[0_12px_32px_var(--sh)]"
        onClick={(event) => event.stopPropagation()}
      >
        <div className="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-2 mb-3">
          <p className="m-0 text-[15.5px]">{t("card.title")}</p>
          <div className="flex flex-wrap gap-3 text-[13px]">
            <span className="seg" role="group" aria-label={t("card.shape")}>
              <button
                type="button"
                aria-pressed={toggle(format === "kakao")}
                onClick={() => setFormat("kakao")}
              >
                {t("card.kakao")}
              </button>
              <button
                type="button"
                aria-pressed={toggle(format === "a4")}
                onClick={() => setFormat("a4")}
              >
                {"A4"}
              </button>
            </span>
            <span className="seg" role="group" aria-label={t("card.paper")}>
              <button
                type="button"
                aria-pressed={toggle(theme === "dark")}
                onClick={() => setTheme("dark")}
              >
                {t("card.dark")}
              </button>
              <button
                type="button"
                aria-pressed={toggle(theme === "light")}
                onClick={() => setTheme("light")}
              >
                {t("card.light")}
              </button>
            </span>
          </div>
        </div>

        {/* As long as the meeting needs: read by scrolling. */}
        <div
          className="mx-auto max-w-full max-h-[min(64vh,620px)] overflow-y-auto overflow-x-hidden shadow-[0_0_0_1px_var(--line)]"
          style={{ width: previewWidth }}
        >
          {layouts[format] ? (
            <SummaryCardView
              meeting={meeting}
              talk={talk}
              format={format}
              theme={theme}
              width={previewWidth}
              layout={layouts[format]}
              cuts
            />
          ) : null}
        </div>

        <p className="mt-3 mb-0 max-w-[400px] text-[13px] t3">
          {t("card.lead")}
        </p>
        <p
          role="status"
          className={`mt-2 mb-0 min-h-[20px] text-[13.5px] ${done?.what === "failed" ? "rt" : "t2"}`}
        >
          {busy
            ? t("card.making")
            : done?.what === "saved"
              ? t("card.saved", { name: done.name })
              : done?.what === "copied"
                ? t("card.copied")
                : done?.what === "failed"
                  ? t("card.failed")
                  : ""}
          {done?.what === "saved" ? (
            <>
              {" "}
              <button
                type="button"
                className="lnk"
                onClick={() =>
                  void commands.seogiReveal(meeting.id, `card_${done.kind}`)
                }
              >
                {t("card.showInFolder")}
              </button>
            </>
          ) : null}
        </p>
        <div className="flex flex-wrap justify-end gap-2 mt-4">
          <button type="button" className="btn" onClick={onClose}>
            {t("card.close")}
          </button>
          <button
            type="button"
            className="btn"
            disabled={busy}
            onClick={() => void copy()}
          >
            {t("card.copy")}
          </button>
          {/* The picture is always 4:5 and the PDF always A4: the save
              that matches the chosen shape is the strong one. */}
          <button
            type="button"
            className={format === "a4" ? "btn solid" : "btn"}
            disabled={busy}
            onClick={() => void save("pdf")}
          >
            {t("card.savePdf")}
          </button>
          <button
            type="button"
            className={format === "kakao" ? "btn solid" : "btn"}
            autoFocus
            disabled={busy}
            onClick={() => void save("png")}
          >
            {t("card.savePng")}
          </button>
        </div>
      </div>

      {/* The cards at their drawing size, out of sight, for saving. */}
      <div
        aria-hidden="true"
        style={{
          position: "fixed",
          left: -10000,
          top: 0,
          pointerEvents: "none",
        }}
      >
        <div ref={kakaoNode}>
          <SummaryCardView
            meeting={meeting}
            talk={talk}
            format="kakao"
            theme={theme}
            width={UNITS}
            onLayout={layoutOf("kakao")}
          />
        </div>
        <div ref={a4Node}>
          <SummaryCardView
            meeting={meeting}
            talk={talk}
            format="a4"
            theme={theme}
            width={UNITS}
            onLayout={layoutOf("a4")}
          />
        </div>
      </div>
    </div>
  );
}
