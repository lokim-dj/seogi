// The minutes laid out in one column: tasks, the story, then "자세히".

import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Meeting } from "@/bindings";
import { TimeKey, useHasAudio, useLength } from "../../components/common";
import DocumentWords from "../../components/DocumentWords";
import { Marked } from "../../components/Found";
import Feedback from "../../components/Feedback";
import { PageIcon, PencilIcon, PlayGlyph } from "../../components/icons";
import { useReport } from "../../components/Report";
import { TitleField } from "../../components/RenameMeeting";
import MeetingContext from "../../components/MeetingContext";
import { PeopleLine } from "../../components/People";
import { useConfirmRedo } from "../../components/Edit";
import { NS } from "../../i18n";
import { clock, fullDay, hm, hms, isoDay, shortModel } from "../../lib/format";
import { fromText } from "../../lib/sound";
import { type Player } from "../../lib/player";
import { doubtCount, doubted } from "../../lib/doubts";
import { mayTranscribeAgain } from "../../lib/missing";
import { titleNeeded } from "../../lib/tasks";
import { minutesStopped, troubleWord } from "../../lib/waiting";
import {
  againNote,
  type AgainNote,
  noMinutesWord,
  whatAgain,
  rewriteState,
  draftState,
  readSpan,
  partsToSay,
} from "../../lib/again";
import { lateMinutes, startsMidTalk } from "../../lib/opening";
import { OtherEdits } from "../../components/OtherEdits";
import { useSeogi, type Jump } from "../../store";
import { Ask, RuledList } from "./Details";
import {
  Fold,
  headLine,
  peopleOf,
  spotOf,
  useGapText,
  useGoToSpot,
} from "./Parts";
import { NameSpeakers, SpeakersMissed, TalkShare, useTalk } from "./Speakers";
import { TidySpeakers } from "./Tidy";
import { NoTasksAdd, TaskGroup } from "./Tasks";
import { Transcript } from "./Transcript";

export function Sheet({
  meeting,
  folder,
  player,
  jump,
  onCard,
}: {
  meeting: Meeting;
  folder: string;
  player: Player;
  jump: Jump | null;
  /** Opens the one-page summary; its key sits right after the title, so
   *  it is found where the meeting is named rather than in a corner. */
  onCard?: () => void;
}) {
  const { t, i18n } = useTranslation(NS);
  const gapText = useGapText();
  // A stand-in transcribed this meeting, and the model it stood in for
  // is here now: offer to transcribe it again with that one.
  const config = useSeogi((s) => s.config);
  const readiness = useSeogi((s) => s.readiness);
  const wanted = meeting.stats?.stood_in_for ?? "";
  const redoWith =
    wanted &&
    meeting.status !== "working" &&
    meeting.status !== "queued" &&
    readiness &&
    mayTranscribeAgain(meeting, config, readiness) &&
    readiness.speech_models.some(
      (option) => option.id === wanted && option.downloaded,
    )
      ? wanted
      : null;
  // The speech model, and the one it stood in for when that was not here.
  const speechBy = (meeting: Meeting) =>
    meeting.transcript
      ? shortModel(meeting.transcript.model) +
        (meeting.stats?.stood_in_for
          ? t("minutes.stoodIn", {
              wanted: shortModel(meeting.stats.stood_in_for),
            })
          : "")
      : "";
  const length = useLength();
  const refreshDetail = useSeogi((s) => s.refreshDetail);
  const redoSpeech = useConfirmRedo(meeting);
  // What pressing a key under "no minutes" did, shown only while the meeting
  // is still in the state it describes.
  const [renaming, setRenaming] = useState(false);
  const [again, setAgain] = useState<AgainNote>({
    id: "",
    note: "",
    queuedAt: 0,
    failed: false,
  });
  const shownAgainNote = againNote(again, meeting);
  const sheet = useRef<HTMLElement | null>(null);
  const talk = useTalk(meeting);
  useGoToSpot(sheet, jump);
  const spot = spotOf(jump, meeting);
  const words = jump?.words ?? "";
  const foundEntry = (section: string) =>
    spot?.at === "entry" && spot.section === section ? spot.index : null;
  const minutes = meeting.minutes?.[0];
  const working = meeting.status === "working";
  const hasAudio = useHasAudio();
  const listen = (ms: number) => player.seek(ms - 500);
  const hear = (ms: number) => player.seek(ms - 1000, 6000);

  const sections = minutes?.sections ?? [];
  const actionSections = sections.filter((s) => s.kind === "actions");
  const taskCount = actionSections.reduce((n, s) => n + s.entries.length, 0);
  const others = [
    ...sections.filter((s) => s.kind !== "actions" && s.key !== "open"),
    ...sections.filter((s) => s.key === "open"),
  ];
  const story = minutes?.story ?? [];
  // The few put first; the doubts past them stay faint where they stand,
  // marked, and are only counted here.
  const checks = sections.flatMap((section) =>
    section.entries
      .filter((entry) => doubted(entry) && !entry.faint)
      .map((entry, index) => ({
        section,
        entry,
        key: `${section.key}-${index}`,
      })),
  );
  // Every doubt, faint or not: the same number as the home's, the
  // banner's and the tray's.
  const allChecks = doubtCount(sections);
  const pastChecks = allChecks - checks.length;

  // What needs a look sits folded under 자세히; a red line by 할 일 says
  // so at the top and opens it, so it is not found only by scrolling down.
  const goCheck = () => {
    const fold = document.getElementById("check-fold");
    if (!(fold instanceof HTMLDetailsElement)) return;
    fold.open = true;
    const still = window.matchMedia("(prefers-reduced-motion: reduce)");
    fold.scrollIntoView({
      block: "start",
      behavior: still.matches ? "auto" : "smooth",
    });
    // The keyboard goes there too, so the next Tab is in the list.
    fold.querySelector("summary")?.focus({ preventScroll: true });
  };
  const checkLink =
    allChecks > 0 ? (
      <button type="button" className="lnk ml-auto rt" onClick={goCheck}>
        {t("minutes.toCheck", { n: allChecks })}
      </button>
    ) : null;

  const start = meeting.started_at_ms;
  const end = start + meeting.duration_ms;
  const report = useReport(meeting);
  const late = lateMinutes(meeting);
  // Only for a consultation: colleagues and memos often start straight in.
  const midTalk =
    (!!meeting.customer?.trim() || meeting.template_id === "consult") &&
    startsMidTalk(meeting.transcript?.segments ?? []);
  const setDone = async (section: string, index: number, done: boolean) => {
    await commands.seogiSetActionDone(meeting.id, section, index, done);
    await refreshDetail();
  };

  return (
    <article ref={sheet}>
      <div className="mb-1 text-[13px] t3">{t("minutes.thisIsMinutes")}</div>
      <div className="a-headline">
        {renaming ? (
          <h1 className="a-h1 flex-1 min-w-0">
            <TitleField
              id={meeting.id}
              initial={meeting.title}
              onDone={() => setRenaming(false)}
            />
          </h1>
        ) : (
          <h1
            className="a-h1"
            data-found={spot?.at === "title" ? "" : undefined}
          >
            {/* Pressed, the title becomes a box to rename the meeting (#238). */}
            <button
              type="button"
              className="a-h1-key"
              title={t("rename.hint")}
              aria-label={`${meeting.title || t("untitled")}, ${t("rename.hint")}`}
              onClick={() => setRenaming(true)}
            >
              {spot?.at === "title" ? (
                <Marked text={meeting.title} words={words} />
              ) : (
                meeting.title || t("untitled")
              )}
              <PencilIcon className="a-h1-pen" />
            </button>
          </h1>
        )}
        {onCard ? (
          <span className="flex shrink-0 gap-1">
            <button
              type="button"
              className="ib"
              data-card-open=""
              onClick={onCard}
            >
              <PageIcon />
              {t("card.open")}
            </button>
            {report.key}
          </span>
        ) : null}
      </div>
      {onCard ? report.status : null}
      {report.maker}
      <div className="a-meta">
        <span>{`${fullDay(start, i18n.language)} ${hm(start)}`}</span>
        {meeting.duration_ms > 0 ? (
          <span>{length(meeting.duration_ms)}</span>
        ) : null}
      </div>
      {meeting.customer || meeting.place ? (
        <div className="mt-1 text-[13.5px] t2">{headLine(meeting, t)}</div>
      ) : null}
      {late > 0 || midTalk ? (
        <p className="mt-1.5 mb-0 text-[13px] t3">
          {late > 0
            ? t("minutes.startedLate", { n: late })
            : t("minutes.startedMidTalk")}
        </p>
      ) : null}
      <div data-found={spot?.at === "people" ? "" : undefined}>
        <PeopleLine
          meeting={meeting}
          onChanged={refreshDetail}
          className="mt-2"
          mark={spot?.at === "people" ? words : ""}
        />
      </div>
      <SpeakersMissed
        key={meeting.id}
        meeting={meeting}
        ask={redoSpeech.ask}
        onChanged={refreshDetail}
      />
      <TalkShare meeting={meeting} talk={talk} />
      <TidySpeakers meeting={meeting} player={player} />
      <NameSpeakers meeting={meeting} player={player} talk={talk} />

      {!minutes ? (
        <NoMinutes
          meeting={meeting}
          onAgain={(fromSpeech) =>
            redoSpeech.ask(fromSpeech ? "speech" : "minutes", () => {
              const queuedAt = meeting.queued_at_ms ?? 0;
              void (
                fromSpeech
                  ? commands.seogiRetranscribe(meeting.id)
                  : commands.seogiRetry(meeting.id, true)
              ).then((result) => {
                const failed = result.status === "error";
                setAgain({
                  id: meeting.id,
                  note: failed
                    ? t("failed", { reason: result.error })
                    : t("context.queued"),
                  queuedAt,
                  failed,
                });
                return refreshDetail();
              });
            })
          }
          note={shownAgainNote}
        />
      ) : (
        <>
          <RewriteLine meeting={meeting} onChanged={refreshDetail} />
          <DraftLine meeting={meeting} onChanged={refreshDetail} />
          <PartsLine meeting={meeting} />
          <OtherEdits meeting={meeting} onChanged={refreshDetail} />
          {taskCount > 0 ||
          actionSections.some((s) => (s.removed ?? []).length > 0) ? (
            <section className="a-sec" aria-labelledby="tasks-h">
              <h2 id="tasks-h">
                {t("minutes.tasks")}
                <span className="t3">{taskCount}</span>
                {checkLink}
              </h2>
              {actionSections.map((section) => (
                <TaskGroup
                  key={section.key}
                  section={section}
                  showTitle={titleNeeded(section, actionSections.length)}
                  people={peopleOf(meeting)}
                  found={foundEntry(section.key)}
                  words={words}
                  onListen={listen}
                  onDone={(index, done) =>
                    void setDone(section.key, index, done)
                  }
                  meetingId={meeting.id}
                  onChanged={refreshDetail}
                />
              ))}
            </section>
          ) : (
            <section className="a-sec" aria-labelledby="tasks-h">
              <h2 id="tasks-h">
                {t("minutes.tasks")}
                {checkLink}
              </h2>
              <p className="m-0 t2">{t("minutes.noTasksPlain")}</p>
              <NoTasksAdd
                meetingId={meeting.id}
                section={actionSections[0]?.key ?? ""}
                onChanged={refreshDetail}
              />
            </section>
          )}

          {story.length > 0 || minutes.summary ? (
            <section className="a-sec" aria-labelledby="story-h">
              <h2
                id="story-h"
                data-found={
                  spot?.at === "story" && spot.index < 0 ? "" : undefined
                }
              >
                {t("minutes.story")}
              </h2>
              {story.length > 0 ? (
                story.map((part, index) => {
                  const here = spot?.at === "story" && spot.index === index;
                  return (
                    <div
                      key={`${part.title}-${index}`}
                      className="mb-4"
                      data-found={here ? "" : undefined}
                    >
                      {part.title ? (
                        <h3 className="m-0 mb-0.5 text-[13.5px] font-normal t3">
                          {here ? (
                            <Marked text={part.title} words={words} />
                          ) : (
                            part.title
                          )}
                        </h3>
                      ) : null}
                      <p className="story">
                        {here ? (
                          <Marked text={part.text} words={words} />
                        ) : (
                          part.text
                        )}
                      </p>
                      {part.sources.length > 0 ? (
                        <div className="flex flex-wrap gap-1 mt-1.5">
                          {part.sources.map((source) => (
                            <TimeKey
                              key={source.ms}
                              ms={source.ms}
                              onListen={listen}
                            />
                          ))}
                        </div>
                      ) : null}
                    </div>
                  );
                })
              ) : (
                <p
                  className="story"
                  data-found={spot?.at === "summary" ? "" : undefined}
                >
                  {spot?.at === "summary" ? (
                    <Marked text={minutes.summary} words={words} />
                  ) : (
                    minutes.summary
                  )}
                </p>
              )}
            </section>
          ) : (
            <p className="a-sec mb-0 t3">{t("minutes.nothingToTell")}</p>
          )}
        </>
      )}

      <section className="a-sec" aria-labelledby="more-h">
        <h2 id="more-h">{t("minutes.more")}</h2>
        {minutes?.not_rechecked ? (
          <p className="mt-0 mb-2 text-[13.5px] t3">
            {t("minutes.notRechecked")}
          </p>
        ) : null}
        {allChecks > 0 ? (
          <Fold
            id="check-fold"
            title={t("minutes.checkFold")}
            count={allChecks}
            countRed
          >
            <p className="mt-0 mb-2 text-[13.5px] t3">
              {hasAudio ? t("minutes.checkLead") : t("minutes.checkLeadText")}
            </p>
            {checks.map(({ section, entry, key }) => (
              <div
                key={key}
                className="grid grid-cols-[minmax(0,1fr)_auto] gap-3 py-2 border-t border-line first:border-t-0"
              >
                <span>
                  <span className="block">{entry.text}</span>
                  <span className="block text-[13px] rt">
                    {t(`minutes.reason.${entry.reasons[0]}`, {
                      defaultValue: t("minutes.reason.weak_support"),
                    })}
                    <span className="t3">{` · ${section.title}`}</span>
                  </span>
                </span>
                {entry.sources[0] && !hasAudio ? (
                  // No recording (#216): the time it rests on, to read.
                  <TimeKey
                    ms={entry.sources[0].ms}
                    onListen={listen}
                    className="self-start"
                  />
                ) : entry.sources[0] ? (
                  <button
                    type="button"
                    className="chip self-start"
                    aria-label={t("minutes.listen5From", {
                      time: clock(entry.sources[0].ms),
                    })}
                    onClick={() => hear(entry.sources[0].ms)}
                  >
                    <PlayGlyph />
                    {t("minutes.listen5")}
                  </button>
                ) : null}
              </div>
            ))}
            {pastChecks > 0 ? (
              <p className="mt-2 mb-0 text-[13.5px] t3">
                {t("minutes.checkPast", { n: pastChecks })}
              </p>
            ) : null}
          </Fold>
        ) : null}
        {others.map((section) => (
          <Fold
            key={section.key}
            title={section.title}
            count={section.entries.length}
          >
            <RuledList
              entries={section.entries}
              found={foundEntry(section.key)}
              words={words}
              onListen={listen}
            />
          </Fold>
        ))}
        {minutes?.feedback ? (
          <Fold title={<b>{t("feedback.title")}</b>}>
            <Feedback meeting={meeting} onListen={listen} onHear={hear} />
          </Fold>
        ) : null}
        <Fold title={t("context.title")}>
          <MeetingContext
            meeting={meeting}
            working={working}
            onChanged={refreshDetail}
            documents={
              <DocumentWords meeting={meeting} onChanged={refreshDetail} />
            }
          />
        </Fold>
        {meeting.transcript ? (
          <Fold title={t("minutes.transcript")} id="transcript-fold">
            <p className="mt-0 mb-2 text-[13px] t3">{t("names.tapToRename")}</p>
            <Transcript
              meeting={meeting}
              player={player}
              found={spot?.at === "transcript" ? spot.ms : null}
              words={words}
            />
          </Fold>
        ) : null}
        {meeting.transcript ? (
          <Fold title={t("minutes.ask")}>
            <Ask id={meeting.id} onListen={listen} />
          </Fold>
        ) : null}
        <Fold title={t("minutes.keptShort")}>
          <p className="mt-0 mb-2 max-w-[66ch] text-[13.5px] t3">
            {t("minutes.keptLead")}
          </p>
          <dl className="m-0 grid grid-cols-[96px_minmax(0,1fr)] gap-x-3 gap-y-1.5 text-[13.5px]">
            <dt className="t3">{t("minutes.file")}</dt>
            <dd className="m-0 break-all">{meeting.audio_file}</dd>
            <dt className="t3">{t("minutes.sha")}</dt>
            <dd className="m-0 break-all tab">{meeting.sha256 || "–"}</dd>
            <dt className="t3">{t("minutes.recordedAt")}</dt>
            <dd className="m-0 tab">
              {t("minutes.recordedRange", {
                day: isoDay(start),
                from: hms(start),
                to: hms(end),
              })}
              {meeting.time_source === "recorder" ||
              meeting.time_source === "file_name" ||
              meeting.time_source === "file_metadata"
                ? null
                : t("minutes.estimated")}
            </dd>
            {meeting.capture_note ? (
              <>
                <dt className="t3">{t("minutes.note")}</dt>
                <dd className="m-0 rt">
                  {t(`minutes.captureNote.${meeting.capture_note}`, {
                    defaultValue: t("minutes.captureNote.file_incomplete"),
                  })}
                </dd>
              </>
            ) : null}
            {meeting.gaps && meeting.gaps.length > 0 ? (
              <>
                <dt className="t3">{t("minutes.gapsLabel")}</dt>
                <dd className="m-0">
                  {[...meeting.gaps]
                    .sort((a, b) => a.at_ms - b.at_ms)
                    .map((gap) => `${clock(gap.at_ms)} ${gapText(gap)}`)
                    .join(", ")}
                  <span className="t3"> {t("minutes.gapsLead")}</span>
                </dd>
              </>
            ) : null}
            <dt className="t3">{t("minutes.folder")}</dt>
            <dd className="m-0 break-all">
              {folder}{" "}
              <button
                type="button"
                className="lnk ml-1"
                onClick={() => void commands.seogiOpenFolder(meeting.id)}
              >
                {t("minutes.openFolder")}
              </button>
            </dd>
          </dl>
          <p className="mt-3 mb-0 text-[13px] leading-[1.6] t3">
            {minutes && fromText(meeting)
              ? t("minutes.writtenFromText", { summary: minutes.written_by })
              : minutes && meeting.transcript
                ? t("minutes.writtenBy", {
                    speech: speechBy(meeting),
                    summary: minutes.written_by,
                  })
                : meeting.stats?.stood_in_for
                  ? t("minutes.transcribedBy", { speech: speechBy(meeting) })
                  : null}
            {(meeting.total_ms ?? 0) > 0
              ? ` · ${t("minutes.took", { length: length(meeting.total_ms ?? 0) })}`
              : null}
            {(meeting.transcript?.corrections ?? []).length > 0
              ? ` · ${t("minutes.corrected")}: ${(
                  meeting.transcript?.corrections ?? []
                )
                  .map((c) => `${c.from} → ${c.to}`)
                  .join(", ")}`
              : null}
            {meeting.stats?.diarize_skipped
              ? ` · ${t(
                  // `DIARIZER_MISSING` in src-tauri/src/seogi/pipeline.rs
                  meeting.stats.diarize_skipped ===
                    "the speaker model is not installed"
                    ? "minutes.notSplitNoModel"
                    : "minutes.notSplit",
                )}`
              : null}
            {redoWith ? (
              <>
                {" "}
                <button
                  type="button"
                  className="lnk"
                  onClick={() =>
                    redoSpeech.ask("speech", () => {
                      void commands
                        .seogiRetranscribe(meeting.id)
                        .then(() => refreshDetail());
                    })
                  }
                >
                  {t("minutes.redoWith", { model: shortModel(redoWith) })}
                </button>
              </>
            ) : null}
          </p>
        </Fold>
      </section>
      {redoSpeech.dialog}
    </article>
  );
}

/** Where the minutes would be when there are none: why, and the way to try
 *  again right under it (issue #139). */
function NoMinutes({
  meeting,
  onAgain,
  note,
}: {
  meeting: Meeting;
  onAgain: (fromSpeech: boolean) => void;
  note: string;
}) {
  const { t } = useTranslation(NS);
  const offer = whatAgain(meeting);
  const said = t(`minutes.${noMinutesWord(meeting)}`);
  const seeTranscript = () => {
    const fold = document.getElementById("transcript-fold");
    if (!(fold instanceof HTMLDetailsElement)) return;
    fold.open = true;
    const still = window.matchMedia("(prefers-reduced-motion: reduce)");
    fold.scrollIntoView({
      block: "start",
      behavior: still.matches ? "auto" : "smooth",
    });
    fold.querySelector("summary")?.focus({ preventScroll: true });
  };
  return (
    <div className="mt-8">
      <p className="m-0 max-w-[60ch] text-[15px] leading-[1.7] t2">
        {said}{" "}
        {troubleWord(meeting)
          ? t(`trouble.${troubleWord(meeting)}`, { defaultValue: "" })
          : null}
        {minutesStopped(meeting) ? ` ${t("minutes.triedOften")}` : null}
      </p>
      {offer.speech || offer.minutes ? (
        <div className="flex flex-wrap items-center gap-2.5 mt-3">
          {offer.speech ? (
            <button
              type="button"
              className="key key-small"
              onClick={() => onAgain(true)}
            >
              {t("minutes.retranscribe")}
            </button>
          ) : null}
          {offer.minutes ? (
            <>
              <button
                type="button"
                className="key key-small"
                onClick={() => onAgain(false)}
              >
                {t("minutes.rewrite")}
              </button>
              <button type="button" className="lnk" onClick={seeTranscript}>
                {t("minutes.seeTranscript")}
              </button>
            </>
          ) : null}
        </div>
      ) : null}
      {note ? (
        <p role="status" className="mt-2 mb-0 text-[14px] text-dim">
          {note}
        </p>
      ) : null}
    </div>
  );
}

/** Says that the minutes shown are a draft, how far the meeting was read
 *  ("00:00~58:00 정리됨") and where the rest stands (#227): the step it is
 *  on while it moves, red with the key to try again once it was given up
 *  on. */
function DraftLine({
  meeting,
  onChanged,
}: {
  meeting: Meeting;
  onChanged: () => Promise<void>;
}) {
  const { t } = useTranslation(NS);
  const summary = useSeogi((s) => s.meetings.find((m) => m.id === meeting.id));
  const [note, setNote] = useState("");
  const state = draftState(meeting);
  if (!state) return null;
  const why = meeting.error
    ? t(`trouble.${meeting.error}`, { defaultValue: "" })
    : "";
  const failed = state === "failed";
  const span = readSpan(meeting.minutes?.[0]?.parts);
  const read = span
    ? t("minutes.readSpan", { from: clock(span.from), to: clock(span.to) })
    : "";
  const stage = summary?.stage ?? "";
  const steps = summary?.steps ?? 0;
  const where =
    state === "checking" && stage && steps > 0
      ? t("home.stageSteps", {
          stage: t(`home.stage.${stage}`, {
            defaultValue: t("home.stage.writing_minutes"),
          }),
          step: summary?.step ?? 0,
          steps,
        })
      : "";
  const again = async () => {
    const result = await commands.seogiRetry(meeting.id, true);
    setNote(
      result.status === "error" ? t("failed", { reason: result.error }) : "",
    );
    await onChanged();
  };
  return (
    <div className="mt-8" role="status">
      <p
        className={`m-0 max-w-[60ch] text-[14px] leading-[1.7] ${failed ? "rt" : "t2"}`}
      >
        {t(`minutes.draftState.${state}`, { why }).replace(/ {2,}/g, " ")}
        {read || where ? (
          <span className="t3">{` ${[read, where].filter(Boolean).join(" · ")}`}</span>
        ) : null}
      </p>
      {failed ? (
        <div className="flex flex-wrap items-center gap-2.5 mt-2.5">
          <button
            type="button"
            className="key key-small"
            onClick={() => void again()}
          >
            {t("minutes.rewrite")}
          </button>
          {note ? <span className="text-[13px] rt">{note}</span> : null}
        </div>
      ) : null}
    </div>
  );
}

/** The parts of the meeting the minutes could not read, in red: what was
 *  said there is not in them; and quietly, those read with as many items
 *  as a read may give, where a task may be missing (#227). */
function PartsLine({ meeting }: { meeting: Meeting }) {
  const { t } = useTranslation(NS);
  const minutes = meeting.minutes?.[0];
  if (!minutes || minutes.draft) return null;
  const { unread, full } = partsToSay(minutes.parts);
  if (unread.length === 0 && full.length === 0) return null;
  const say = (key: string, part: { from_ms: number; to_ms: number }) =>
    t(key, { from: clock(part.from_ms), to: clock(part.to_ms) });
  return (
    <div className="mt-8" role="status">
      {unread.map((part) => (
        <p
          key={`u${part.from_ms}`}
          className="m-0 max-w-[60ch] text-[14px] leading-[1.7] rt"
        >
          {say("minutes.partUnread", part)}
        </p>
      ))}
      {full.map((part) => (
        <p
          key={`f${part.from_ms}`}
          className="m-0 max-w-[60ch] text-[14px] leading-[1.7] t3"
        >
          {say("minutes.partFull", part)}
        </p>
      ))}
    </div>
  );
}

/** Where minutes asked to be written again stand, above the old ones that
 *  stay until the new ones are saved (#210). Red, with the key to try again,
 *  only once writing them was given up on. */
function RewriteLine({
  meeting,
  onChanged,
}: {
  meeting: Meeting;
  onChanged: () => Promise<void>;
}) {
  const { t } = useTranslation(NS);
  const [note, setNote] = useState("");
  // Changes made to the old minutes since the rewrite was asked for are
  // lost with them: said first, as every other way to rewrite does.
  const redo = useConfirmRedo(meeting);
  const state = rewriteState(meeting);
  if (!state) return null;
  const why = meeting.error
    ? t(`trouble.${meeting.error}`, { defaultValue: "" })
    : "";
  const failed = state === "failed";
  const again = async () => {
    const result = await commands.seogiRetry(meeting.id, true);
    setNote(
      result.status === "error" ? t("failed", { reason: result.error }) : "",
    );
    await onChanged();
  };
  return (
    <div className="mt-8" role="status">
      <p
        className={`m-0 max-w-[60ch] text-[14px] leading-[1.7] ${failed ? "rt" : "t2"}`}
      >
        {t(`minutes.rewriteState.${state}`, { why }).replace(/ {2,}/g, " ")}
      </p>
      {failed ? (
        <div className="flex flex-wrap items-center gap-2.5 mt-2.5">
          <button
            type="button"
            className="key key-small"
            onClick={() => redo.ask("minutes", () => void again())}
          >
            {t("minutes.rewrite")}
          </button>
          {note ? <span className="text-[13px] rt">{note}</span> : null}
        </div>
      ) : null}
      {redo.dialog}
    </div>
  );
}
