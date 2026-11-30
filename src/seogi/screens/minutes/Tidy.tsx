// Tidying speakers split far beyond the people there (#224): one thin line
// when there are too many, and one place to put each with the person it
// most likely is, then back again if it was wrong.

import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Meeting, type Naming } from "@/bindings";
import { TimeKey, useSpeakerName } from "../../components/common";
import { Mark } from "../../components/Mark";
import { unique } from "../../components/People";
import { NS } from "../../i18n";
import { keptNaming, sameNaming } from "../../lib/naming";
import { type Player } from "../../lib/player";
import {
  lineCounts,
  mainSpeakers,
  suggestJoins,
  tidyOffer,
} from "../../lib/tidy";
import { useSeogi } from "../../store";
import { tonesOf } from "./Speakers";

/** What is picked for each speaker: a main one's new name ("" keeps it);
 *  for the rest, the main speaker it joins ("" keeps it). */
type Picks = Record<number, string>;

/**
 * "말한 사람이 N명이에요 · M명으로 정리하기" above the minutes when the
 * speakers are clearly more than the people there; pressed, a row per
 * speaker with its lines, one line of it to hear and who it is, the
 * suggestions already picked. Applied in one step, with an undo.
 */
export function TidySpeakers({
  meeting,
  player,
}: {
  meeting: Meeting;
  player: Player;
}) {
  const { t } = useTranslation(NS);
  const speakerName = useSpeakerName();
  const refreshDetail = useSeogi((s) => s.refreshDetail);
  const transcript = meeting.transcript;
  const people = unique(meeting.people ?? []);
  const order = useMemo(
    // Lines of a speaker that is listed (a line with none is left out).
    () =>
      (transcript?.segments ?? [])
        .map((line) => line.speaker)
        .filter((id) => transcript?.speakers.some((s) => s.id === id)),
    [transcript],
  );
  const [picks, setPicks] = useState<Picks | null>(null);
  const [working, setWorking] = useState(false);
  const [trouble, setTrouble] = useState("");
  const [undo, setUndo] = useState<{
    kept: Naming;
    now: Naming;
    said: string;
  } | null>(null);
  const [said, setSaid] = useState("");
  const naming = useMemo(
    () => (transcript ? keptNaming(transcript, meeting.minutes ?? []) : null),
    [transcript, meeting.minutes],
  );
  if (!transcript) return null;
  const canUndo = Boolean(undo && naming && sameNaming(undo.now, naming));
  const offer = tidyOffer(order, people.length);
  const main = mainSpeakers(order, people.length);
  const counts = lineCounts(order);
  const nameOf = (id: number) =>
    transcript.speakers.find((s) => s.id === id)?.name ?? `화자 ${id}`;
  // A main speaker as it will be called: the name picked for it, or its own.
  const shownAs = (id: number) => picks?.[id] || speakerName(nameOf(id));

  const begin = () => {
    const suggested = suggestJoins(order, main);
    const start: Picks = {};
    for (const id of counts.keys()) {
      const to = suggested.get(id);
      start[id] = main.includes(id) || to == null ? "" : String(to);
    }
    setPicks(start);
    setUndo(null);
    setSaid("");
    setTrouble("");
  };

  const apply = async () => {
    if (!picks) return;
    const names = main
      .filter((id) => picks[id] && picks[id] !== nameOf(id))
      .map((id) => ({ id, name: picks[id] }));
    const joins = [...counts.keys()]
      .filter((id) => !main.includes(id) && picks[id])
      .map((id) => ({ speaker: id, into: Number(picks[id]) }));
    if (names.length === 0 && joins.length === 0) {
      setPicks(null);
      return;
    }
    const kept = keptNaming(transcript, meeting.minutes ?? []);
    setWorking(true);
    setTrouble("");
    const result = await commands.seogiTidySpeakers(meeting.id, names, joins);
    if (result.status === "error") {
      setWorking(false);
      setTrouble(t("failed", { reason: result.error }));
      return;
    }
    await refreshDetail();
    setWorking(false);
    setPicks(null);
    const fresh = useSeogi.getState().detail;
    const now =
      fresh?.id === meeting.id && fresh.transcript
        ? keptNaming(fresh.transcript, fresh.minutes ?? [])
        : null;
    const text = t("tidy.done", { n: counts.size - joins.length });
    setUndo(now ? { kept, now, said: text } : null);
    if (!now) setSaid(text);
  };

  const putBack = async () => {
    if (!undo || !canUndo) return;
    setWorking(true);
    const result = await commands.seogiRestoreNaming(
      meeting.id,
      undo.kept,
      undo.now,
    );
    setWorking(false);
    if (result.status === "error") {
      setSaid(t("failed", { reason: result.error }));
      return;
    }
    setUndo(null);
    setSaid(t("names.undone"));
    await refreshDetail();
  };

  const undoLine =
    (undo && canUndo) || said ? (
      <div
        className="flex flex-wrap items-center gap-x-3 mt-3 text-[13.5px]"
        aria-live="polite"
      >
        {undo && canUndo ? (
          <>
            <span className="t2">{undo.said}</span>
            <button
              type="button"
              className="lnk"
              disabled={working}
              onClick={() => void putBack()}
            >
              {t("names.undo")}
            </button>
          </>
        ) : null}
        {said ? (
          <span role="status" className="t2">
            {said}
          </span>
        ) : null}
      </div>
    ) : null;

  if (!picks) {
    if (!offer) return undoLine;
    return (
      <>
        {undoLine}
        <div className="flex flex-wrap items-center gap-x-3 mt-3 py-2 px-3 rounded-[9px] bg-s1 text-[13.5px]">
          <span>{t("tidy.offer", { n: offer.speakers })}</span>
          <button type="button" className="lnk" onClick={begin}>
            {t("tidy.start", { to: offer.to })}
          </button>
        </div>
      </>
    );
  }

  const tones = tonesOf(transcript);
  // Main speakers first, then the rest; most lines first.
  const rows = [...counts.keys()].sort(
    (a, b) =>
      Number(main.includes(b)) - Number(main.includes(a)) ||
      (counts.get(b) ?? 0) - (counts.get(a) ?? 0) ||
      a - b,
  );
  // One line of each to hear: the longest, in the user's words where they
  // fixed it.
  const sample = (id: number) => {
    let best: { start_ms: number; end_ms: number; text: string } | null = null;
    for (const line of transcript.segments) {
      if (line.speaker !== id) continue;
      const text = (line.edited ?? line.text).trim();
      if (text && (!best || text.length > best.text.length)) {
        best = { start_ms: line.start_ms, end_ms: line.end_ms, text };
      }
    }
    return best;
  };
  const joined = rows.filter((id) => !main.includes(id) && picks[id]).length;
  const pick = (id: number, value: string) =>
    setPicks((now) => (now ? { ...now, [id]: value } : now));

  return (
    <section
      aria-label={t("tidy.title")}
      className="mt-3 p-4 rounded-[10px] bg-s1 text-[14px]"
    >
      <div className="flex flex-wrap items-baseline gap-x-2.5 mb-0.5">
        <b className="text-[15px]">{t("tidy.title")}</b>
        <span className="text-[13px] t3 tab">
          {t("tidy.summary", { from: counts.size, to: counts.size - joined })}
        </span>
      </div>
      <div className="text-[13px] t3">
        {t("tidy.lead", { to: main.length })}
      </div>
      <ol className="m-0 mt-2.5 p-0 list-none border-t border-line">
        {rows.map((id) => {
          const isMain = main.includes(id);
          const line = sample(id);
          const name = speakerName(nameOf(id));
          // Names another speaker has or is given here: naming with one
          // would make the two one, so they are not offered.
          const taken = [
            ...transcript.speakers
              .filter((other) => other.id !== id)
              .map((other) => other.name),
            ...main
              .filter((other) => other !== id)
              .map((other) => picks[other]),
          ];
          return (
            <li
              key={id}
              className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 py-2 border-b border-line"
            >
              <div className="min-w-0">
                <div className="flex flex-wrap items-baseline gap-x-2">
                  <span className="inline-flex items-center gap-1 font-semibold">
                    <span
                      className="inline-flex"
                      style={{ color: `var(--sp${tones.get(id) ?? 1})` }}
                    >
                      <Mark
                        size={10}
                        tight
                        color="currentColor"
                        className="block"
                      />
                    </span>
                    {name}
                  </span>
                  <span className="text-[12.5px] t3 tab">
                    {t("tidy.lines", { n: counts.get(id) ?? 0 })}
                  </span>
                  {isMain ? (
                    <span className="text-[12.5px] t3">{t("tidy.main")}</span>
                  ) : null}
                </div>
                {line ? (
                  <div className="flex items-baseline gap-2 mt-0.5 text-[13px]">
                    <TimeKey
                      ms={line.start_ms}
                      onListen={() =>
                        player.seek(
                          line.start_ms,
                          line.end_ms - line.start_ms + 500,
                        )
                      }
                      className="!text-[12px]"
                    />
                    <span className="t2 font-normal truncate">{`「${line.text}」`}</span>
                  </div>
                ) : null}
              </div>
              {isMain ? (
                people.length > 0 ? (
                  <select
                    className="sel !bg-s2"
                    aria-label={t("tidy.who", { name })}
                    disabled={working}
                    value={picks[id] ?? ""}
                    onChange={(event) => pick(id, event.target.value)}
                  >
                    <option value="">{t("tidy.keep")}</option>
                    {people
                      .filter(
                        (person) =>
                          person !== nameOf(id) && !taken.includes(person),
                      )
                      .map((person) => (
                        <option key={person} value={person}>
                          {person}
                        </option>
                      ))}
                  </select>
                ) : (
                  <span className="text-[13px] t3">{t("tidy.keep")}</span>
                )
              ) : (
                <select
                  className="sel !bg-s2"
                  aria-label={t("tidy.who", { name })}
                  disabled={working}
                  value={picks[id] ?? ""}
                  onChange={(event) => pick(id, event.target.value)}
                >
                  <option value="">{t("tidy.keep")}</option>
                  {main.map((to) => (
                    <option key={to} value={String(to)}>
                      {shownAs(to)}
                    </option>
                  ))}
                </select>
              )}
            </li>
          );
        })}
      </ol>
      <div className="flex flex-wrap items-center gap-x-3.5 gap-y-2 mt-3">
        <button
          type="button"
          className="btn solid !h-[28px]"
          disabled={working}
          onClick={() => void apply()}
        >
          {t("tidy.apply")}
        </button>
        <button
          type="button"
          className="lnk"
          disabled={working}
          onClick={() => setPicks(null)}
        >
          {t("tidy.cancel")}
        </button>
      </div>
      <div className="mt-2 text-[12.5px] t3">{t("tidy.hint")}</div>
      {trouble ? (
        <p role="alert" className="m-0 mt-1.5 text-[13px] rt">
          {trouble}
        </p>
      ) : null}
    </section>
  );
}
