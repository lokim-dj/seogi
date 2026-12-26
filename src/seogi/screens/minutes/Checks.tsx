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
import {
  doubted,
  faintly,
  reasonsByWeight,
  sameLine,
  settled,
} from "../../lib/doubts";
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
  // The line being changed, as it was shown when that began: should it read
  // otherwise by the time the words are kept, the change is refused, not
  // misplaced. `moved` once that happened: its words now are shown too.
  const [editing, setEditing] = useState<{
    entry: Entry;
    moved: boolean;
  } | null>(null);
  // What is typed in the box, which outlives the box itself.
  const typed = useRef("");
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
  const open = editing ? sameLine(all, editing.entry) : undefined;

  if (all.length === 0 && answered.length === 0 && !editing) return null;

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

  /** Asks the backend, then reads the meeting again, refused or not: it may
   *  have been refused because the line changed meanwhile. */
  const act = async (work: Promise<Done>, at: number) => {
    const result = await work;
    setTrouble(
      result.status === "error" ? t("failed", { reason: result.error }) : "",
    );
    await onChanged();
    if (result.status === "ok") focusNear("ok", at);
  };
  const reopen = ({ section, index, entry }: Line) =>
    void act(
      commands.seogiReopenCheck(meeting.id, section.key, index, entry),
      0,
    );
  /** Keeps the words typed for a line; the error, or "". */
  const fix = async (
    { section, index }: Line,
    entry: Entry,
    words: string,
    at: number,
  ): Promise<string> => {
    const result = await commands.seogiSettleCheck(
      meeting.id,
      section.key,
      index,
      entry,
      words,
    );
    if (result.status === "ok") {
      setEditing(null);
      setTrouble("");
    } else {
      setEditing({ entry, moved: true });
    }
    await onChanged();
    if (result.status === "error") return result.error;
    focusNear("ok", at);
    return "";
  };

  return (
    <Fold
      id="check-fold"
      title={t("minutes.checkFold")}
      count={all.length || undefined}
      countRed
    >
      <div
        ref={box}
        onKeyDown={(event) => {
          // One press answers one line: held down, Enter would go on to
          // answer the next, which nobody has looked at.
          if (
            event.repeat &&
            (event.key === "Enter" || event.key === " ") &&
            event.target instanceof HTMLButtonElement
          )
            event.preventDefault();
        }}
      >
        <p className="mt-0 mb-2 text-[13.5px] t3">
          {all.length === 0
            ? t("minutes.checkNone")
            : hasAudio
              ? t("minutes.checkLead")
              : t("minutes.checkLeadText")}
        </p>
        {shown.map((line, at) => {
          const { key, section, index, entry } = line;
          const source = entry.sources[0];
          const item = { item: entry.text };
          const began = open === line ? editing : null;
          const facts = [section.title, entry.owner, entry.due].filter(Boolean);
          return (
            <div key={key} className="check">
              {began?.moved && entry.text !== began.entry.text ? (
                <span className="block text-[13px] rt">
                  {t("minutes.checkChanged")}
                </span>
              ) : null}
              {began && !began.moved ? null : (
                <span className="block">{entry.text}</span>
              )}
              {began ? (
                <TextEdit
                  initial={began.moved ? entry.text : began.entry.text}
                  typed={typed.current}
                  onType={(text) => {
                    typed.current = text;
                  }}
                  label={t("minutes.checkFixOf", item)}
                  multiline
                  needsWords
                  onCancel={() => {
                    setEditing(null);
                    focusNear("fix", at);
                  }}
                  onKeep={(words) =>
                    // Once refused, the line is shown as it reads now, so
                    // the words are for that.
                    fix(line, began.moved ? entry : began.entry, words, at)
                  }
                />
              ) : null}
              <div className="check-foot">
                <span className="check-why">
                  {reasonsByWeight(entry).map((reason) => (
                    <span key={reason} className="block rt">
                      {t(`minutes.reason.${reason}`, {
                        defaultValue: t("minutes.reason.weak_support"),
                      })}
                    </span>
                  ))}
                  <span className="block t3">{facts.join(" · ")}</span>
                </span>
                <span className="check-keys">
                  {began ? null : (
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
                              entry,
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
                          typed.current = entry.text;
                          setEditing({ entry, moved: false });
                          // A faint one stays here while it is changed.
                          if (faintly(entry)) setShowPast(true);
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
        {editing && !open && typed.current !== editing.entry.text ? (
          // Its line is not here any more: the words typed are not lost.
          <div role="alert" className="check">
            <span className="block text-[13px] rt">
              {t("minutes.checkGone")}
            </span>
            <span className="block mt-1">{typed.current}</span>
            <div className="check-foot">
              <span className="check-keys">
                <button
                  type="button"
                  className="lnk"
                  onClick={() =>
                    void navigator.clipboard.writeText(typed.current)
                  }
                >
                  {t("minutes.checkCopy")}
                </button>
                <button
                  type="button"
                  className="lnk"
                  onClick={() => setEditing(null)}
                >
                  {t("minutes.checkClose")}
                </button>
              </span>
            </div>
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
