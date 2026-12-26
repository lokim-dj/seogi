// "확인 필요": the lines the checks doubt, each to be heard for five seconds
// and answered: right as it stands, or right in the user's words. Answered,
// it leaves the list and every count; the line stays where it was.

import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type Entry,
  type Meeting,
  type MinutesSection,
} from "@/bindings";
import { TimeKey, useHasAudio } from "../../components/common";
import { TextEdit } from "../../components/Edit";
import { PlayGlyph } from "../../components/icons";
import { NS } from "../../i18n";
import { doubted, faintly, settled } from "../../lib/doubts";
import { clock } from "../../lib/format";
import { Fold } from "./Parts";

interface Line {
  key: string;
  section: MinutesSection;
  /** Its place in the section. */
  index: number;
  entry: Entry;
}

type Done = { status: "ok" } | { status: "error"; error: string };

export function Checks({
  meeting,
  onListen,
  onHear,
  onChanged,
}: {
  meeting: Meeting;
  onListen: (ms: number) => void;
  /** Plays the few seconds a line rests on. */
  onHear: (ms: number) => void;
  onChanged: () => Promise<void>;
}) {
  const { t } = useTranslation(NS);
  const hasAudio = useHasAudio();
  const box = useRef<HTMLDivElement>(null);
  // The line being changed, with its words when that began: should another
  // line come to its place meanwhile, the change is refused, not misplaced.
  const [editing, setEditing] = useState<{ key: string; shown: string } | null>(
    null,
  );
  const [showPast, setShowPast] = useState(false);
  const [showSettled, setShowSettled] = useState(false);
  const [trouble, setTrouble] = useState("");

  const lines: Line[] = (meeting.minutes?.[0]?.sections ?? []).flatMap(
    (section) =>
      section.entries.map((entry, index) => ({
        key: `${section.key}-${index}`,
        section,
        index,
        entry,
      })),
  );
  const all = lines.filter(({ entry }) => doubted(entry));
  const answered = lines.filter(({ entry }) => settled(entry));
  // The few put first; the doubts past them are faint where they stand, and
  // here when asked for or when the first are all answered.
  const first = all.filter(({ entry }) => !faintly(entry));
  const past = all.filter(({ entry }) => faintly(entry));
  const shown = showPast || first.length === 0 ? [...first, ...past] : first;

  if (all.length === 0 && answered.length === 0) return null;

  /** Puts the keyboard on the key called `name` nearest to place `at`, or on
   *  the fold's own line: the key it was on has just gone. */
  const focusNear = (name: string, at: number) =>
    requestAnimationFrame(() => {
      const keys = box.current?.querySelectorAll<HTMLElement>(
        `[data-check="${name}"]`,
      );
      const key = keys?.[Math.min(at, keys.length - 1)];
      (
        key ??
        box.current?.closest("details")?.querySelector<HTMLElement>("summary")
      )?.focus({ preventScroll: key === undefined });
    });

  /** Asks the backend, reads the meeting again; the error, or "". */
  const change = async (work: Promise<Done>, at: number): Promise<string> => {
    const result = await work;
    if (result.status === "error") return result.error;
    setEditing(null);
    setTrouble("");
    await onChanged();
    focusNear("ok", at);
    return "";
  };
  const act = async (work: Promise<Done>, at: number) => {
    const error = await change(work, at);
    if (!error) return;
    setTrouble(t("failed", { reason: error }));
    // Refused because it changed meanwhile: show what is there now.
    await onChanged();
  };
  const reopen = ({ section, index, entry }: Line) =>
    void act(
      commands.seogiReopenCheck(meeting.id, section.key, index, entry.text),
      0,
    );

  return (
    <Fold
      id="check-fold"
      title={t("minutes.checkFold")}
      count={all.length || undefined}
      countRed
    >
      <div ref={box}>
        <p className="mt-0 mb-2 text-[13.5px] t3">
          {all.length === 0
            ? t("minutes.checkNone")
            : hasAudio
              ? t("minutes.checkLead")
              : t("minutes.checkLeadText")}
        </p>
        {shown.map(({ key, section, index, entry }, at) => {
          const source = entry.sources[0];
          const item = { item: entry.text };
          return (
            <div key={key} className="check">
              {editing?.key === key ? (
                <TextEdit
                  initial={editing.shown}
                  label={t("minutes.checkFixOf", item)}
                  multiline
                  needsWords
                  onCancel={() => {
                    setEditing(null);
                    focusNear("fix", at);
                  }}
                  onKeep={(words) =>
                    change(
                      commands.seogiSettleCheck(
                        meeting.id,
                        section.key,
                        index,
                        editing.shown,
                        words,
                      ),
                      at,
                    )
                  }
                />
              ) : (
                <span className="block">{entry.text}</span>
              )}
              <div className="check-foot">
                <span className="text-[13px] rt">
                  {t(`minutes.reason.${entry.reasons[0]}`, {
                    defaultValue: t("minutes.reason.weak_support"),
                  })}
                  <span className="t3">{` · ${section.title}`}</span>
                </span>
                <span className="check-keys">
                  {editing?.key === key ? null : (
                    <>
                      <button
                        type="button"
                        className="lnk"
                        data-check="ok"
                        aria-label={t("minutes.checkOkOf", item)}
                        onClick={() =>
                          void act(
                            commands.seogiSettleCheck(
                              meeting.id,
                              section.key,
                              index,
                              entry.text,
                              null,
                            ),
                            at,
                          )
                        }
                      >
                        {t("minutes.checkOk")}
                      </button>
                      <button
                        type="button"
                        className="lnk"
                        data-check="fix"
                        aria-label={t("minutes.checkFixOf", item)}
                        onClick={() => {
                          setEditing({ key, shown: entry.text });
                          setTrouble("");
                        }}
                      >
                        {t("edit.fix")}
                      </button>
                    </>
                  )}
                  {source && !hasAudio ? (
                    // No recording (#216): the time it rests on, to read.
                    <TimeKey ms={source.ms} onListen={onListen} />
                  ) : source ? (
                    <button
                      type="button"
                      className="chip"
                      aria-label={t("minutes.checkListenOf", {
                        ...item,
                        time: clock(source.ms),
                      })}
                      onClick={() => onHear(source.ms)}
                    >
                      <PlayGlyph />
                      {t("minutes.listen5")}
                    </button>
                  ) : null}
                </span>
              </div>
            </div>
          );
        })}
        {shown.length < all.length ? (
          <p className="mt-2 mb-0 text-[13.5px] t3">
            {t("minutes.checkPast", { n: past.length })}{" "}
            <button
              type="button"
              className="lnk"
              onClick={() => {
                setShowPast(true);
                focusNear("ok", first.length);
              }}
            >
              {t("minutes.checkPastShow")}
            </button>
          </p>
        ) : null}
        {answered.length > 0 ? (
          <div className="mt-2">
            <button
              type="button"
              className="quiet"
              aria-expanded={answered.length > 1 ? showSettled : undefined}
              onClick={() => {
                // One comes straight back; with more, pick which.
                if (answered.length === 1) reopen(answered[0]);
                else setShowSettled(!showSettled);
              }}
            >
              {t("minutes.checkSettled", { n: answered.length })}
              {" · "}
              <span className="underline underline-offset-[3px] decoration-[var(--t3)]">
                {t("minutes.checkUndo")}
              </span>
            </button>
            {showSettled && answered.length > 1
              ? answered.map((line) => (
                  <div key={line.key} className="task-gone !pl-0">
                    <span className="t3">{line.entry.text}</span>
                    <button
                      type="button"
                      className="lnk shrink-0"
                      aria-label={t("minutes.checkUndoOf", {
                        item: line.entry.text,
                      })}
                      onClick={() => reopen(line)}
                    >
                      {t("minutes.checkUndo")}
                    </button>
                  </div>
                ))
              : null}
          </div>
        ) : null}
        {trouble ? (
          <p role="alert" className="mt-2 mb-0 text-[13px] rt">
            {trouble}
          </p>
        ) : null}
      </div>
    </Fold>
  );
}
