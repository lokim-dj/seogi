// The home: one quiet column. The record key and the next event on one
// line, the meetings below it by day. Finding, bringing in files and the
// settings wait behind three named icons at the top right. Pressing a
// meeting opens its minutes; its menu is under the right mouse button and
// the ··· that shows at the end of its line under the pointer.

import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { getVersion } from "@tauri-apps/api/app";
import { open } from "@tauri-apps/plugin-dialog";
import { platform } from "@tauri-apps/plugin-os";
import {
  commands,
  type Found,
  type MeetingSummary,
  type Upcoming,
} from "@/bindings";
import { useLength, useNow } from "../components/common";
import { Marked } from "../components/Found";
import { Mark } from "../components/Mark";
import { around, has } from "../lib/found";
import {
  CloseIcon,
  ImportIcon,
  MoreIcon,
  SearchIcon,
  SlidersIcon,
} from "../components/icons";
import UpdateNotice from "../components/UpdateNotice";
import MissingNotice from "../components/MissingNotice";
import PermissionNotice from "../components/PermissionNotice";
import { ConfirmDelete, busy } from "../components/DeleteMeeting";
import { TitleField } from "../components/RenameMeeting";
import { NS } from "../i18n";
import { clock, daysAgo, fullDay, hm, keysLabel, longDay } from "../lib/format";
import { arrange, goingNow, nextAfter } from "../lib/upcoming";
import { minutesStopped } from "../lib/waiting";
import { troubleOf } from "../lib/trouble";
import { MICROPHONE_DENIED, useSeogi } from "../store";

const RECORDING_KINDS = [
  "m4a",
  "mp3",
  "wav",
  "aac",
  "3gp",
  "3ga",
  "amr",
  "ogg",
  "opus",
  "flac",
  "wma",
  "mp4",
  "mov",
  "webm",
  "caf",
  "aiff",
];

/** What the picker offers: recordings, and transcripts another app wrote
 *  (#216). A folder dropped in is looked through for recordings only. */
const IMPORT_KINDS = [...RECORDING_KINDS, "txt"];

type Filter = "all" | "consult" | "vendor" | "meeting";
const FILTERS: Filter[] = ["all", "consult", "vendor", "meeting"];

/** Asks the home to open finding (편집 › 찾기 in the menu bar). */
export const FIND_EVENT = "seogi-find";

export default function Home() {
  const { t } = useTranslation(NS);
  const go = useSeogi((s) => s.go);
  const importPaths = useSeogi((s) => s.importPaths);
  const finding = useSeogi((s) => s.finding.open);
  const setFinding = useSeogi((s) => s.setFinding);
  const [note, setNote] = useState("");
  // Something that did not work is shown so that it cannot be missed.
  const [bad, setBad] = useState(false);
  const mac = platform() === "macos";

  const warn = (text: string) => {
    setBad(true);
    setNote(text);
  };

  // ⌘K or ⌘F (Ctrl+K, Ctrl+F) finds, as in most apps; so does 편집 › 찾기.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const key = event.key.toLowerCase();
      if ((event.metaKey || event.ctrlKey) && (key === "k" || key === "f")) {
        event.preventDefault();
        setFinding({ open: true });
      }
      if (event.key === "Escape") setFinding({ open: false });
    };
    const onFind = () => setFinding({ open: true });
    window.addEventListener("keydown", onKey);
    window.addEventListener(FIND_EVENT, onFind);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener(FIND_EVENT, onFind);
    };
  }, []);

  // What bringing in did, by the picker or dropped on the window (App.tsx),
  // told here once; a tally from before the home opened is not news.
  const lastImport = useSeogi((s) => s.lastImport);
  const opened = useRef(Date.now());
  useEffect(() => {
    if (!lastImport || lastImport.at < opened.current) return;
    const { tally } = lastImport;
    const parts: string[] = [];
    if (tally.added > 0 || tally.duplicates > 0) {
      parts.push(
        tally.duplicates > 0
          ? t("home.importedSome", { n: tally.added, dup: tally.duplicates })
          : t("home.imported", { n: tally.added }),
      );
    }
    for (const { path, reason } of tally.failed) {
      const name = path.split(/[\\/]/).pop() ?? path;
      // A file the backend could say why about (text it cannot read, no
      // words) gets that sentence; anything else the plain one.
      const { code } = troubleOf(reason);
      parts.push(
        code
          ? t("home.importFailedWhy", { name, why: t(`refused.${code}`) })
          : t("home.importFailed", { name }),
      );
    }
    setBad(tally.failed.length > 0);
    setNote(parts.join(" "));
  }, [lastImport, t]);

  const bringIn = async (paths: string[]) => {
    await importPaths(paths);
  };

  const pickFiles = async () => {
    const picked = await open({
      multiple: true,
      filters: [{ name: t("home.importKinds"), extensions: IMPORT_KINDS }],
    });
    if (picked) await bringIn(Array.isArray(picked) ? picked : [picked]);
  };

  return (
    <div className="min-h-full pb-16">
      {/* No name here: the window's own title bar already says 서기, and it
          is what a screen reader announces. The tools keep the right end. */}
      <header className="a-bar justify-end">
        <span className="tools">
          <button
            type="button"
            className="ib"
            aria-pressed={finding}
            aria-label={t("band.find")}
            onClick={() => setFinding({ open: !finding })}
          >
            <SearchIcon />
            <span>{t("band.find")}</span>
            <span className="t3">
              {keysLabel("cmdorctrl+k", mac, {
                left: t("keySides.left"),
                right: t("keySides.right"),
              })}
            </span>
          </button>
          <button
            type="button"
            className="ib"
            aria-label={t("band.importFiles")}
            title={t("band.importFiles")}
            onClick={() => void pickFiles()}
          >
            <ImportIcon />
            <span>{t("band.importShort")}</span>
          </button>
          <button
            type="button"
            className="ib"
            onClick={() => go({ name: "settings" })}
          >
            <SlidersIcon />
            <span>{t("band.settings")}</span>
          </button>
        </span>
      </header>

      <main className="a-col">
        <RecordLine onNote={warn} />
        <UpdateNotice />
        <PermissionNotice />
        <MissingNotice />
        {note ? (
          <p
            role={bad ? "alert" : "status"}
            className={`m-0 mb-2 px-3 text-[13.5px] ${bad ? "rt" : "t2"}`}
          >
            {note}
          </p>
        ) : null}
        <MeetingList
          finding={finding}
          onCloseFind={() => setFinding({ open: false })}
        />
      </main>
      <Version />
    </div>
  );
}

/** Which version this is, small in the corner, so that nobody has to ask
 *  whether the newest one is in place. Nothing when it cannot be read. */
function Version() {
  const { t } = useTranslation(NS);
  const [version, setVersion] = useState("");
  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);
  if (!version) return null;
  return <p className="a-version">{t("home.version", { version })}</p>;
}

/** How many days after today `ms` is, on this computer's calendar; 0 for
 *  today. */
function later(ms: number, now: number): number {
  const day = (time: number) => {
    const d = new Date(time);
    return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  };
  return Math.round((day(ms) - day(now)) / 86_400_000);
}

/** The record key, and the next event beside it. While an event is going
 *  on, the key names it and records into it, and only the next event is
 *  beside it. */
function RecordLine({ onNote }: { onNote: (note: string) => void }) {
  const { t, i18n } = useTranslation(NS);
  const now = useNow(30000);
  const config = useSeogi((s) => s.config);
  const today = useSeogi((s) => s.today);
  const startRecording = useSeogi((s) => s.startRecording);
  const refreshToday = useSeogi((s) => s.refreshToday);
  const refreshSetup = useSeogi((s) => s.refreshSetup);
  const go = useSeogi((s) => s.go);
  const recording = useSeogi((s) => s.recording);
  const mac = platform() === "macos";
  const [menu, setMenu] = useState<{
    upcoming: Upcoming;
    x: number;
    y: number;
  } | null>(null);

  useEffect(() => {
    const timer = window.setInterval(() => void refreshToday(), 60000);
    return () => window.clearInterval(timer);
  }, [refreshToday]);

  const record = async (upcoming?: Upcoming) => {
    const error = await startRecording(upcoming?.event);
    if (error === MICROPHONE_DENIED) onNote(t("recording.micDenied"));
    else if (error) onNote(t("failed", { reason: error }));
  };

  const hasCalendar =
    (config?.calendar_urls.length ?? 0) > 0 ||
    (config?.mac_calendars.length ?? 0) > 0;
  const shown = arrange(today, now, recording !== null);
  // The home is not shown while recording; the key would not be pressed.
  const going = recording === null ? goingNow(today, now) : null;
  const next = going ? nextAfter(today, now) : shown.main;
  const rest = going ? [] : shown.rest;
  const hidden = going ? 0 : shown.hidden;
  const goingLabel = going
    ? t("band.eventRecordLabel", { title: going.event.title })
    : undefined;
  // "지금 하는 중", "17분 뒤", "2시간 5분 뒤".
  const when = (start: number) => {
    const minutes = Math.round((start - now) / 60000);
    return minutes <= 0
      ? t("band.going")
      : minutes < 60
        ? t("home.inMinutes", { n: minutes })
        : minutes % 60 === 0
          ? t("home.inHours", { h: minutes / 60 })
          : t("home.inHoursMinutes", {
              h: Math.floor(minutes / 60),
              m: minutes % 60,
            });
  };

  // The right mouse button on an event offers to turn it off; the next one
  // then takes its place.
  const menuFor = (upcoming: Upcoming) => (event: React.MouseEvent) => {
    event.preventDefault();
    setMenu({ upcoming, x: event.clientX, y: event.clientY });
  };
  const mute = async (upcoming: Upcoming) => {
    setMenu(null);
    const result = await commands.seogiMuteEvent(upcoming.event.uid, true);
    if (result.status === "error")
      onNote(t("failed", { reason: result.error }));
    // The settings list what is turned off.
    await Promise.all([refreshToday(), refreshSetup()]);
  };

  return (
    <div className="a-rec">
      <button
        type="button"
        className="rec flex-none"
        style={{ width: 46, height: 46 }}
        aria-label={goingLabel ?? t("band.record")}
        onClick={() => void record(going ?? undefined)}
      >
        <Mark size={40} tight color="currentColor" />
      </button>
      <button
        type="button"
        className="lbl p-0 border-0 bg-transparent"
        title={goingLabel}
        onClick={() => void record(going ?? undefined)}
        onContextMenu={going ? menuFor(going) : undefined}
      >
        {going ? (
          <>
            <b>{t("home.recordGoing")}</b>
            <span>{t("home.goingNow", { title: going.event.title })}</span>
          </>
        ) : (
          <>
            <b>{t("band.record")}</b>
            <span className="keys">
              {config
                ? t("home.shortcutAnywhere", {
                    keys: keysLabel(config.record_shortcut, mac, {
                      left: t("keySides.left"),
                      right: t("keySides.right"),
                    }),
                  })
                : null}
            </span>
          </>
        )}
      </button>
      {next && later(next.event.start_ms, now) ? (
        // Not today: what is next, to know; it is recorded when it comes.
        <span className="a-next">
          <Mutable onMute={() => void mute(next)}>
            <span className="grid" onContextMenu={menuFor(next)}>
              <span className="t3">
                {later(next.event.start_ms, now) === 1
                  ? t("home.tomorrow")
                  : longDay(next.event.start_ms, i18n.language)}
              </span>
              <span>{`${hm(next.event.start_ms)} ${next.event.title}`}</span>
            </span>
          </Mutable>
        </span>
      ) : next ? (
        <span className="a-next">
          <Mutable onMute={() => void mute(next)}>
            <button
              type="button"
              className="grid text-right p-0 border-0 bg-transparent"
              title={t("home.recordEvent")}
              onClick={() => void record(next)}
              onContextMenu={menuFor(next)}
            >
              <span className="t3">{when(next.event.start_ms)}</span>
              <span>{`${hm(next.event.start_ms)} ${next.event.title}`}</span>
            </button>
          </Mutable>
          {rest.length > 0 ? (
            // The rest of today, small, one line each.
            <span className="grid mt-1.5 text-[12px] t3 leading-[1.6]">
              {rest.map((upcoming) => (
                <Mutable
                  key={`${upcoming.event.uid}-${upcoming.event.start_ms}`}
                  onMute={() => void mute(upcoming)}
                >
                  <button
                    type="button"
                    className="block max-w-[340px] truncate p-0 border-0 bg-transparent text-right t3"
                    title={t("home.recordEvent")}
                    onClick={() => void record(upcoming)}
                    onContextMenu={menuFor(upcoming)}
                  >
                    {`${hm(upcoming.event.start_ms)} · ${upcoming.event.title} · ${when(upcoming.event.start_ms)}`}
                  </button>
                </Mutable>
              ))}
              {hidden > 0 ? (
                <span>{t("home.moreEvents", { n: hidden })}</span>
              ) : null}
            </span>
          ) : null}
        </span>
      ) : going ? null : (
        <span className="a-next">
          <span className="t3">
            {hasCalendar ? t("band.noEvents") : t("band.noCalendar")}
          </span>
          {hasCalendar ? null : (
            <button
              type="button"
              className="lnk justify-self-end"
              onClick={() => go({ name: "settings", part: "keep" })}
            >
              {t("band.connectCalendar")}
            </button>
          )}
        </span>
      )}
      {menu ? (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          label={menu.upcoming.event.title}
          onClose={() => setMenu(null)}
        >
          <button
            type="button"
            role="menuitem"
            className={MENU_ITEM}
            onClick={() => void mute(menu.upcoming)}
          >
            {t("banner.mute")}
          </button>
        </ContextMenu>
      ) : null}
    </div>
  );
}

function MeetingList({
  finding,
  onCloseFind,
}: {
  finding: boolean;
  onCloseFind: () => void;
}) {
  const { t, i18n } = useTranslation(NS);
  const now = useNow(60000);
  const meetings = useSeogi((s) => s.meetings);
  const selected = useSeogi((s) => s.selected);
  const openMeeting = useSeogi((s) => s.open);
  const [filter, setFilter] = useState<Filter>("all");
  const query = useSeogi((s) => s.finding.query);
  const found = useSeogi((s) => s.finding.found);
  const setFinding = useSeogi((s) => s.setFinding);
  const field = useRef<HTMLInputElement | null>(null);
  const [menu, setMenu] = useState<{
    meeting: MeetingSummary;
    x: number;
    y: number;
  } | null>(null);
  const [deleting, setDeleting] = useState<MeetingSummary | null>(null);
  // The meeting whose title is a box to rename it (#238).
  const [renaming, setRenaming] = useState<string | null>(null);

  useEffect(() => {
    if (finding) field.current?.focus();
    else setFilter("all");
  }, [finding]);

  // Titles and summaries are looked through here; transcripts by the
  // backend, a moment after the typing stops.
  useEffect(() => {
    const words = query.trim();
    if (!finding || words === "") {
      setFinding({ found: null });
      return;
    }
    // An answer that comes after the words changed is for old words.
    let current = true;
    const timer = window.setTimeout(() => {
      void commands.seogiSearch(words).then((result) => {
        if (current && result.status === "ok") {
          setFinding({
            found: {
              words,
              hits: Object.fromEntries(result.data.map((hit) => [hit.id, hit])),
            },
          });
        }
      });
    }, 250);
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [finding, query, setFinding]);

  const shown = useMemo(() => {
    const words = query.trim();
    return meetings.filter((meeting) => {
      if (filter !== "all" && meeting.template_id !== filter) return false;
      if (!finding || words === "") return true;
      return (
        has(meeting.title, words) ||
        has(meeting.summary, words) ||
        found?.hits[meeting.id] !== undefined
      );
    });
  }, [meetings, filter, finding, query, found]);

  const days = useMemo(() => {
    const groups: { key: string; at: number; rows: MeetingSummary[] }[] = [];
    for (const meeting of shown) {
      const key = new Date(meeting.started_at_ms).toDateString();
      const last = groups[groups.length - 1];
      if (last && last.key === key) last.rows.push(meeting);
      else groups.push({ key, at: meeting.started_at_ms, rows: [meeting] });
    }
    return groups;
  }, [shown]);

  const dayHeading = (at: number) => {
    const ago = daysAgo(at, now);
    if (ago === 0) return t("today");
    if (ago === 1) return t("yesterday");
    return new Date(at).getFullYear() === new Date(now).getFullYear()
      ? longDay(at, i18n.language)
      : fullDay(at, i18n.language);
  };

  // While finding, ↓ goes from the box into what was found and on down, and
  // ↑ back up to the box. Not held back while a Korean syllable is still
  // being put together: the last one always is, and moving on keeps it.
  const box = useRef<HTMLElement | null>(null);
  const onArrow = (event: React.KeyboardEvent) => {
    const way = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!finding || !way || !box.current) return;
    const stops = [
      field.current,
      ...box.current.querySelectorAll<HTMLElement>(
        "button.a-row, button.a-hit",
      ),
    ];
    const at = stops.findIndex((stop) => stop === document.activeElement);
    const next = at < 0 ? null : stops[at + way];
    if (!next) return;
    event.preventDefault();
    next.focus();
  };

  return (
    <section ref={box} aria-label={t("home.box")} onKeyDown={onArrow}>
      {finding ? (
        <div className="px-3 pb-2">
          <div className="flex items-center gap-2">
            <SearchIcon className="w-4 h-4 t3 flex-none" />
            <input
              ref={field}
              type="search"
              value={query}
              onChange={(event) => setFinding({ query: event.target.value })}
              placeholder={t("band.findPlaceholder")}
              aria-label={t("band.find")}
              className="ul flex-1"
            />
            <button
              type="button"
              className="ib"
              aria-label={t("band.findClose")}
              onClick={onCloseFind}
            >
              <CloseIcon />
            </button>
          </div>
          <div className="seg mt-2.5" role="group" aria-label={t("home.box")}>
            {FILTERS.map((name) => (
              <button
                key={name}
                type="button"
                aria-pressed={filter === name}
                onClick={() => setFilter(name)}
              >
                {t(`home.${name}`)}
              </button>
            ))}
          </div>
        </div>
      ) : null}

      {meetings.length === 0 ? (
        <div className="px-3 py-6">
          <p className="m-0 text-[15px] font-normal">{t("home.empty")}</p>
          <p className="mt-1.5 mb-0 max-w-[52ch] t3">{t("home.emptyHow")}</p>
        </div>
      ) : days.length === 0 ? (
        <p className="px-3 py-6 m-0 t3">{t("home.nothingFound")}</p>
      ) : (
        days.map((day) => (
          <div key={day.key}>
            <h2 className="a-grp m-0">{dayHeading(day.at)}</h2>
            {day.rows.map((meeting) => {
              const words = finding ? query.trim() : "";
              const hit = words ? found?.hits[meeting.id] : undefined;
              // The meeting's line goes to the first line the words are in;
              // only the title, or not yet asked, to the top.
              const first =
                hit?.places.find((place) => place.kind !== "title") ??
                hit?.places[0] ??
                null;
              return (
                <div key={meeting.id}>
                  <Row
                    meeting={meeting}
                    on={meeting.id === selected}
                    menuOpen={menu?.meeting.id === meeting.id}
                    renaming={renaming === meeting.id}
                    onRenamed={() => setRenaming(null)}
                    onOpen={() =>
                      openMeeting(
                        meeting.id,
                        words
                          ? { words: found?.words ?? words, place: first }
                          : undefined,
                      )
                    }
                    onMenu={(x, y) => setMenu({ meeting, x, y })}
                  />
                  {hit && found ? (
                    <Hits
                      hit={hit}
                      words={found.words}
                      onOpen={(place) =>
                        openMeeting(meeting.id, { words: found.words, place })
                      }
                    />
                  ) : null}
                </div>
              );
            })}
          </div>
        ))
      )}
      {menu ? (
        <RowMenu
          x={menu.x}
          y={menu.y}
          meeting={menu.meeting}
          onClose={() => setMenu(null)}
          onOpen={() => {
            openMeeting(menu.meeting.id);
            setMenu(null);
          }}
          onRename={() => {
            setRenaming(menu.meeting.id);
            setMenu(null);
          }}
          onDelete={() => {
            setDeleting(menu.meeting);
            setMenu(null);
          }}
        />
      ) : null}
      {deleting ? (
        <ConfirmDelete meeting={deleting} onClose={() => setDeleting(null)} />
      ) : null}
    </section>
  );
}

const MENU_WIDTH = 220;
const MENU_ITEM =
  "w-full flex items-center justify-between gap-4 h-8 px-3 border-0 rounded-[6px] bg-transparent text-left text-[13.5px] hover:bg-s2";

/** An event's line with a small × that shows on hover and turns it off,
 *  as the right mouse button's menu does. It is pressed beside its line and
 *  as high as it, never over that line or the next. */
function Mutable({
  onMute,
  children,
}: {
  onMute: () => void;
  children: React.ReactNode;
}) {
  const { t } = useTranslation(NS);
  return (
    <span className="group relative justify-self-end max-w-full">
      {children}
      <button
        type="button"
        className="absolute inset-y-0 right-full grid place-items-center w-7 p-0 pl-1 border-0 bg-transparent t3 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
        aria-label={t("banner.mute")}
        title={t("banner.mute")}
        onClick={onMute}
      >
        <CloseIcon className="w-3 h-3" />
      </button>
    </span>
  );
}

/** A small menu at the pointer, closed by Escape or a click elsewhere. Its
 *  first item takes the keyboard, so a menu opened from the keyboard can be
 *  used from it; closing gives the keyboard back. */
function ContextMenu({
  x,
  y,
  label,
  onClose,
  children,
}: {
  x: number;
  y: number;
  label: string;
  onClose: () => void;
  children: React.ReactNode;
}) {
  const box = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    const away = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", away);
    return () => window.removeEventListener("keydown", away);
  }, [onClose]);
  useEffect(() => {
    const before =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    box.current
      ?.querySelector<HTMLElement>('[role="menuitem"]')
      ?.focus({ preventScroll: true });
    return () => {
      // Only when nothing else (a question that opened) took it since.
      if (document.activeElement === document.body) before?.focus();
    };
  }, []);
  return (
    <div
      className="fixed inset-0 z-20"
      onClick={onClose}
      onContextMenu={(event) => {
        event.preventDefault();
        onClose();
      }}
    >
      <div
        ref={box}
        role="menu"
        aria-label={label}
        className="fixed w-[220px] p-1.5 rounded-[10px] bg-s1 shadow-[0_8px_24px_var(--sh)]"
        style={{
          left: Math.max(8, Math.min(x, window.innerWidth - MENU_WIDTH - 10)),
          top: Math.min(y, window.innerHeight - 100),
        }}
        onClick={(event) => event.stopPropagation()}
      >
        {children}
      </div>
    </div>
  );
}

/** The menu a meeting's line opens with the right mouse button. With
 *  Google connected it can also take the meeting out of Drive (its Drive
 *  folder goes to Drive's trash; the meeting here stays), or put it back. */
function RowMenu({
  x,
  y,
  meeting,
  onClose,
  onOpen,
  onRename,
  onDelete,
}: {
  x: number;
  y: number;
  meeting: MeetingSummary;
  onClose: () => void;
  onOpen: () => void;
  onRename: () => void;
  onDelete: () => void;
}) {
  const { t } = useTranslation(NS);
  // Whether the meeting is out of Drive; null while not connected (or not
  // read yet).
  const [excluded, setExcluded] = useState<boolean | null>(null);
  useEffect(() => {
    let live = true;
    void Promise.all([
      commands.seogiPhoneStatus(),
      commands.seogiDriveStatus(),
    ]).then(([phone, drive]) => {
      if (live)
        setExcluded(
          phone.connected ? drive.excluded.includes(meeting.id) : null,
        );
    });
    return () => {
      live = false;
    };
  }, [meeting.id]);
  const toggleDrive = async () => {
    if (excluded === null) return;
    await commands.seogiDriveExclude(meeting.id, !excluded);
    onClose();
  };
  return (
    <ContextMenu
      x={x}
      y={y}
      label={meeting.title || t("untitled")}
      onClose={onClose}
    >
      <button
        type="button"
        role="menuitem"
        className={MENU_ITEM}
        onClick={onOpen}
      >
        {t("trash.open")}
      </button>
      {/* One being recorded is named on the recording screen. */}
      {meeting.status !== "recording" ? (
        <button
          type="button"
          role="menuitem"
          className={MENU_ITEM}
          onClick={onRename}
        >
          {t("rename.menu")}
        </button>
      ) : null}
      {excluded !== null ? (
        <button
          type="button"
          role="menuitem"
          className={MENU_ITEM}
          onClick={() => void toggleDrive()}
        >
          {excluded ? t("drive.include") : t("drive.exclude")}
        </button>
      ) : null}
      <button
        type="button"
        role="menuitem"
        className={MENU_ITEM}
        onClick={onDelete}
      >
        <span>{t("trash.menu")}</span>
        {busy(meeting) ? (
          <span className="text-[12px] t3">{t("trash.busyShort")}</span>
        ) : null}
      </button>
    </ContextMenu>
  );
}

/** Up to three lines of a found meeting with the words in them, each one a
 *  way into the minutes at that line; how many more there are. */
function Hits({
  hit,
  words,
  onOpen,
}: {
  hit: Found;
  words: string;
  onOpen: (place: Found["places"][number]) => void;
}) {
  const { t } = useTranslation(NS);
  const lines = hit.places.filter((place) => place.kind !== "title");
  if (lines.length === 0) return null;
  const shown = lines.slice(0, 3);
  const titled = hit.places.some((place) => place.kind === "title") ? 1 : 0;
  const more = hit.total - titled - shown.length;
  return (
    <div className="a-hits">
      {shown.map((place) => (
        <button
          key={`${place.kind}-${place.section}-${place.index}`}
          type="button"
          className="a-hit"
          onClick={() => onOpen(place)}
        >
          <span className="at">
            {place.kind === "transcript" && place.ms !== null
              ? clock(place.ms)
              : place.kind === "people"
                ? t("people.label")
                : t("home.foundInMinutes")}
          </span>
          <span className="tx">
            <Marked
              text={around(place.text, words)}
              words={words}
              className="hl-soft"
            />
          </span>
        </button>
      ))}
      {more > 0 ? (
        <span className="more">{t("home.foundMore", { n: more })}</span>
      ) : null}
    </div>
  );
}

/** A meeting's line. Its menu opens with the right mouse button, or with
 *  the ··· at the end of the line, which shows only while the pointer or
 *  the keyboard is on the line. */
function Row({
  meeting,
  on,
  menuOpen,
  renaming,
  onRenamed,
  onOpen,
  onMenu,
}: {
  meeting: MeetingSummary;
  on: boolean;
  menuOpen: boolean;
  /** The title is a box to rename the meeting (#238). */
  renaming: boolean;
  onRenamed: () => void;
  onOpen: () => void;
  onMenu: (x: number, y: number) => void;
}) {
  const { t } = useTranslation(NS);
  const length = useLength();
  const from =
    meeting.origin === "watched"
      ? t("home.fromInbox")
      : meeting.origin === "phone"
        ? t("home.fromPhone")
        : meeting.origin === "imported"
          ? t("home.fromFile")
          : "";
  const sub = [meeting.duration_ms > 0 ? length(meeting.duration_ms) : "", from]
    .filter(Boolean)
    .join(", ");
  const title = meeting.title || t("untitled");
  if (renaming) {
    // Not a key while it holds the box: a key cannot hold one.
    return (
      <div className="a-line">
        <div className="a-row on">
          <span className="tm">{hm(meeting.started_at_ms)}</span>
          <span className="ti">
            <TitleField
              id={meeting.id}
              initial={meeting.title}
              className="text-[15px]"
              onDone={onRenamed}
            />
            {sub ? <span>{sub}</span> : null}
          </span>
          <Status meeting={meeting} />
        </div>
      </div>
    );
  }
  return (
    <div className="a-line">
      <button
        type="button"
        className={`a-row ${on ? "on" : ""}`}
        aria-current={on ? "true" : undefined}
        onClick={onOpen}
        onContextMenu={(event) => {
          event.preventDefault();
          onMenu(event.clientX, event.clientY);
        }}
      >
        <span className="tm">{hm(meeting.started_at_ms)}</span>
        <span className="ti">
          <b>{title}</b>
          {sub ? <span>{sub}</span> : null}
        </span>
        <Status meeting={meeting} />
      </button>
      <button
        type="button"
        className="ib a-more"
        aria-label={t("home.rowMenuLabel", { title })}
        title={t("home.rowMenu")}
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        onClick={(event) => {
          // Under the key, its right edge on the key's.
          const at = event.currentTarget.getBoundingClientRect();
          onMenu(at.right - MENU_WIDTH, at.bottom + 4);
        }}
      >
        <MoreIcon />
      </button>
    </div>
  );
}

function Status({ meeting }: { meeting: MeetingSummary }) {
  const { t } = useTranslation(NS);
  switch (meeting.status) {
    case "done":
      if (meeting.error === "no_speech") {
        return <span className="st t3">{t("home.noSpeech")}</span>;
      }
      return (
        <span className={`st ${meeting.actions === 0 ? "t3" : ""}`}>
          {meeting.actions === 0
            ? t("home.noTasksShort")
            : t("home.tasks", { n: meeting.actions })}
          {meeting.to_check > 0 ? (
            <em>{t("home.checkShort", { n: meeting.to_check })}</em>
          ) : null}
        </span>
      );
    case "working": {
      const stage = t(`home.stage.${meeting.stage}`, {
        defaultValue: t("home.stage.writing_minutes"),
      });
      return (
        <span className="st grid justify-items-end">
          {meeting.stage === "transcribing"
            ? t("home.stagePercent", { stage, percent: meeting.percent })
            : (meeting.steps ?? 0) > 0
              ? t("home.stageSteps", {
                  stage,
                  step: meeting.step ?? 0,
                  steps: meeting.steps,
                })
              : stage}
          <span className="pbar">
            <i
              style={{
                width: `${Math.max(0, Math.min(100, meeting.percent))}%`,
              }}
            />
          </span>
        </span>
      );
    }
    case "queued":
      return (
        <span className="st t3">
          {meeting.error === "speech_model_missing"
            ? t("home.waitingModel")
            : t("home.queued")}
        </span>
      );
    case "transcribed":
      // Stopped trying: in red, as needing a look, not as waiting (#140).
      if (minutesStopped(meeting)) {
        return <span className="st rt">{t("home.minutesStopped")}</span>;
      }
      return <span className="st t3">{t("home.transcribed")}</span>;
    case "recording":
      return (
        <span className="st rt inline-flex items-center gap-2 justify-end">
          <Mark state="rec" size={12} tight />
          {t("home.recording")}
        </span>
      );
    default:
      return <span className="st rt">{t("home.failedShort")}</span>;
  }
}
