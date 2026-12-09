// The meeting report ("회의 보고서"): one key on the minutes saves
// "<meeting name> 회의 보고서.pdf" in the meeting's folder (#241), replacing
// the one saved before.
// Page 1 is the first page of the summary on A4 in light paper, drawn as
// the summary draws it; the rest is set as text in the bundled Pretendard. Made
// from the meeting as it is now, with every edit and every speaker's name.

import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Meeting, type TalkStats } from "@/bindings";
import { NS } from "../i18n";
import { baseName, fullDay, hm } from "../lib/format";
import { reportOf } from "../lib/report";
import { reportLabels, reportPdf, type ReportFonts } from "../lib/reportPdf";
import { readTtf } from "../lib/ttf";
import { useLength } from "./common";
import { SaveIcon } from "./icons";
import {
  a4Pictures,
  base64,
  SummaryCardView,
  UNITS,
  useCardWords,
} from "./SummaryCard";
import mediumTtf from "pretendard/dist/public/static/alternative/Pretendard-Medium.ttf?url";
import boldTtf from "pretendard/dist/public/static/alternative/Pretendard-Bold.ttf?url";

/** The two weights of the bundled Pretendard, read once. */
let fonts: Promise<ReportFonts> | null = null;
function reportFonts(): Promise<ReportFonts> {
  const read = async (url: string) => {
    const response = await fetch(new URL(url, document.baseURI));
    if (!response.ok) throw new Error(`font ${response.status}`);
    return readTtf(new Uint8Array(await response.arrayBuffer()));
  };
  fonts ??= Promise.all([read(mediumTtf), read(boldTtf)])
    .then(([medium, bold]) => ({ medium, bold }))
    .catch((error: unknown) => {
      fonts = null;
      throw error;
    });
  return fonts;
}

type State = "idle" | "making" | "saved" | "failed";

/**
 * Makes the report while mounted: draws the A4 card out of sight, waits
 * for it to settle on how many lines fit, then builds and saves the PDF.
 */
function Maker({
  meeting,
  onDone,
}: {
  meeting: Meeting;
  /** The saved file's name, or null when it could not be made. */
  onDone: (saved: string | null) => void;
}) {
  const { t, i18n } = useTranslation(NS);
  const words = useCardWords();
  const length = useLength();
  const [talk, setTalk] = useState<TalkStats | null | undefined>(
    meeting.transcript ? undefined : null,
  );
  const [fitted, setFitted] = useState(false);
  const node = useRef<HTMLDivElement | null>(null);
  const started = useRef(false);

  useEffect(() => {
    if (!meeting.transcript) return;
    void commands
      .seogiTalk(meeting.id)
      .then((result) => setTalk(result.status === "ok" ? result.data : null))
      .catch(() => setTalk(null));
  }, [meeting.id, meeting.transcript]);

  useEffect(() => {
    if (!fitted || started.current) return;
    started.current = true;
    const make = async () => {
      const card = node.current?.firstElementChild;
      if (!(card instanceof HTMLElement)) throw new Error("no card");
      const [cover, loaded] = await Promise.all([
        a4Pictures(card, 1).then((pages) => pages[0]),
        reportFonts(),
      ]);
      const labels = reportLabels(
        (key, values) => t(`report.${key}`, values),
        (ms) => fullDay(ms, i18n.language),
        (start, duration) =>
          duration > 0
            ? `${hm(start)} – ${hm(start + duration)} (${length(duration)})`
            : hm(start),
      );
      const { bytes } = await reportPdf(
        reportOf(meeting, words),
        loaded,
        labels,
        cover,
      );
      const result = await commands.seogiSaveSummaryCard(
        meeting.id,
        "report",
        base64(bytes),
      );
      if (result.status === "error") throw new Error(result.error);
      return baseName(result.data);
    };
    make().then(
      (name) => onDone(name),
      (error: unknown) => {
        console.error("report:", error);
        onDone(null);
      },
    );
  });

  if (talk === undefined) return null;
  return (
    <div
      aria-hidden="true"
      style={{
        position: "fixed",
        left: -10000,
        top: 0,
        pointerEvents: "none",
      }}
    >
      <div ref={node}>
        <SummaryCardView
          meeting={meeting}
          talk={talk}
          format="a4"
          theme="light"
          width={UNITS}
          onLayout={() => setFitted(true)}
        />
      </div>
    </div>
  );
}

/**
 * The report's key for the minutes' head, and the line that says it was
 * saved (with the way to the folder) or could not be made.
 */
export function useReport(meeting: Meeting) {
  const { t } = useTranslation(NS);
  const [state, setState] = useState<State>("idle");
  const [name, setName] = useState("");
  const making = state === "making";

  // Another meeting: what was said about the last one goes, and a report
  // of it still being made does not speak for this one when it is done.
  const shown = useRef(meeting.id);
  useEffect(() => {
    shown.current = meeting.id;
    setState("idle");
  }, [meeting.id]);
  const forId = meeting.id;

  const key = (
    <button
      type="button"
      className="ib"
      data-report=""
      disabled={making}
      onClick={() => setState("making")}
    >
      <SaveIcon />
      {t("report.save")}
    </button>
  );

  const status =
    state === "idle" ? null : (
      <p
        role="status"
        className={`mt-1 mb-0 text-[13px] ${state === "failed" ? "rt" : "t2"}`}
      >
        {state === "making"
          ? t("report.making")
          : state === "saved"
            ? t("report.saved", { name })
            : t("report.failed")}
        {state === "saved" ? (
          <>
            {" "}
            <button
              type="button"
              className="lnk"
              onClick={() => void commands.seogiReveal(meeting.id, "report")}
            >
              {t("report.showInFolder")}
            </button>
          </>
        ) : null}
      </p>
    );

  const maker = making ? (
    <Maker
      meeting={meeting}
      onDone={(saved) => {
        if (shown.current !== forId) return;
        setName(saved ?? "");
        setState(saved === null ? "failed" : "saved");
      }}
    />
  ) : null;

  return { key, status, maker };
}
