// What the screens share: the meetings, the recording in progress, the
// settings, and which screen is showing. Everything comes from the backend
// through the seogi* commands and events; nothing is decided here.

import { create } from "zustand";
import { microphoneAllowed } from "./lib/microphone";
import { inOrder } from "./lib/inOrder";
import { oneAtATime } from "./lib/latest";
import {
  justDone,
  nothingWrites,
  SPEAKER_MODEL,
  type Missing,
} from "./lib/missing";
import { downloadAsked, downloadEnded, noSpace } from "./lib/speech";
import {
  commands,
  events,
  type Config,
  type Event as CalendarEvent,
  type Found,
  type FoundPlace,
  type Meeting,
  type MeetingSummary,
  type Readiness,
  type RecordingState,
  type Template,
  type Upcoming,
} from "@/bindings";

/** What `startRecording` returns when the system will not let the app use
 *  the microphone. */
export const MICROPHONE_DENIED = "microphone_denied";

export type View =
  | { name: "home" }
  | { name: "minutes"; id: string }
  | { name: "settings"; part?: SettingsPart };

/** The groups the settings are sorted into, in the order the side list
 *  shows them. A way into the settings may name one to open. */
export const SETTINGS_PARTS = [
  "summary",
  "recording",
  "dictation",
  "keep",
  "start",
] as const;
export type SettingsPart = (typeof SETTINGS_PARTS)[number];

/** Where a search sent the minutes: the line with the words, marked until
 *  the person presses somewhere else, goes back or opens another meeting.
 *  No place: the meeting as a whole, with the words marked in its title. */
export interface Jump {
  id: string;
  words: string;
  place: FoundPlace | null;
}

/** The meetings list's finding. Kept here, not on the home, so that going
 *  back from a found meeting shows the same words and lines to press the
 *  next one. */
export interface Finding {
  open: boolean;
  query: string;
  /** What the backend found, by meeting, for the words it was asked. */
  found: { words: string; hits: Record<string, Found> } | null;
}

export interface ImportTally {
  added: number;
  duplicates: number;
  /** Files not brought in: the path, and the backend's reason. */
  failed: { path: string; reason: string }[];
}

interface Seogi {
  loaded: boolean;
  config: Config | null;
  readiness: Readiness | null;
  /** When what is ready was last looked at. */
  readinessAt: number;
  templates: Template[];
  meetings: MeetingSummary[];
  /** The meeting chosen in the list, shown beside it. */
  selected: string | null;
  /** The chosen or opened meeting in full. */
  detail: Meeting | null;
  recording: RecordingState | null;
  today: Upcoming[];
  view: View;
  /** The settings group looked at last, shown again when the settings
   *  open without naming one. */
  settingsPart: SettingsPart;
  /** Where ⌘[ / Alt+← goes, the latest last; and where ⌘] goes back to. */
  backStack: View[];
  forwardStack: View[];
  /** Download progress of models, by model id, 0 to 100. */
  downloads: Record<string, number>;
  /** Whole minutes left of a model's download, once its speed is known. */
  downloadMinutesLeft: Record<string, number>;
  /** Models whose last download failed, until one is tried again. */
  downloadFailed: string[];
  /** Bytes the disk is short of for a model's download. */
  downloadShort: Record<string, number>;
  /** When each thing the home's line says is missing was put off; gone
   *  when the app is started again (lib/missing.ts says for how long). */
  noticePutOff: Partial<Record<Missing, number>>;
  /** The model whose download was started from the home's line, which then
   *  shows how far it is. */
  downloadHere: string | null;
  /** Documents dropped on an open meeting, for its words. */
  droppedDocuments: { id: string; paths: string[] } | null;
  /** What the last bringing in did, by the picker or dropped on the window,
   *  for the home to tell; `at` tells two alike apart. */
  lastImport: { tally: ImportTally; at: number } | null;
  /** The meeting just moved to the trash, which can be brought back. */
  trashed: { title: string; at: number } | null;
  jump: Jump | null;
  finding: Finding;

  init: () => Promise<void>;
  refreshMeetings: () => Promise<void>;
  refreshSetup: () => Promise<void>;
  /** Only what is ready, not the settings. Not cheap (lib/latest.ts): for
   *  when something changed, not for a timer. */
  refreshReadiness: () => Promise<void>;
  refreshToday: () => Promise<void>;
  refreshRecording: () => Promise<void>;
  refreshDetail: () => Promise<void>;
  select: (id: string | null) => void;
  /** Opens a meeting's minutes; from a search, at the line it found. */
  open: (id: string, found?: Omit<Jump, "id">) => void;
  /** Takes the search's highlighter off the minutes. */
  clearJump: () => void;
  /** Changes the finding; closing it forgets the words. */
  setFinding: (change: Partial<Finding>) => void;
  go: (view: View) => void;
  setSettingsPart: (part: SettingsPart) => void;
  goBack: () => void;
  goForward: () => void;
  /** Saves `config`, made from `base`, the copy the screen read: only the
   * settings that differ between the two are saved. */
  saveConfig: (base: Config, config: Config) => Promise<string | null>;
  startRecording: (event?: CalendarEvent) => Promise<string | null>;
  stopRecording: () => Promise<string | null>;
  importPaths: (paths: string[]) => Promise<ImportTally>;
  dropDocuments: (dropped: { id: string; paths: string[] } | null) => void;
  /** Downloads a speech model for meetings, once, if the disk has room; or
   *  the model that tells speakers apart (`SPEAKER_MODEL`). `here`: asked
   *  for from the home's line. */
  downloadModel: (model: string, here?: boolean) => Promise<void>;
  putOffNotice: (missing: Missing) => void;
}

let started = false;
const askToday = inOrder();

export const useSeogi = create<Seogi>((set, get) => ({
  loaded: false,
  config: null,
  readiness: null,
  readinessAt: 0,
  templates: [],
  meetings: [],
  selected: null,
  detail: null,
  recording: null,
  today: [],
  view: { name: "home" },
  settingsPart: "summary",
  backStack: [],
  forwardStack: [],
  droppedDocuments: null,
  lastImport: null,
  trashed: null,
  jump: null,
  finding: { open: false, query: "", found: null },
  downloads: {},
  downloadMinutesLeft: {},
  downloadFailed: [],
  downloadShort: {},
  noticePutOff: {},
  downloadHere: null,

  init: async () => {
    if (started) return;
    started = true;
    void events.meetingChanged.listen((event) => {
      void get().refreshMeetings();
      const { selected, view } = get();
      const shown = view.name === "minutes" ? view.id : selected;
      if (event.payload.id === shown) void get().refreshDetail();
    });
    void events.recordingChanged.listen(() => void get().refreshRecording());
    void events.meetingStarting.listen(() => void get().refreshToday());
    void events.openMeeting.listen((event) => get().open(event.payload.id));

    const [config, templates] = await Promise.all([
      commands.seogiConfig(),
      commands.seogiTemplates(),
    ]);
    set({ config, templates });
    await Promise.all([
      get().refreshMeetings(),
      get().refreshRecording(),
      get().refreshToday(),
    ]);
    const first = get().meetings[0];
    if (first) get().select(first.id);
    set({ loaded: true });
    void get().refreshSetup();
  },

  refreshMeetings: async () => {
    const now = await commands.seogiMeetings();
    const { meetings: before, readiness, refreshReadiness } = get();
    set({ meetings: now });
    // Said that nothing can write minutes, and here are some: a key topped
    // up, or a sign-in made elsewhere. Looked at now, or the home would say
    // so above them for as long as the window stays in front.
    if (readiness && nothingWrites(readiness) && justDone(before, now)) {
      void refreshReadiness();
    }
  },

  refreshSetup: async () => {
    // Put in place at once: held back until what is ready is read too, it
    // could undo a setting saved meanwhile.
    const config = async () => set({ config: await commands.seogiConfig() });
    await Promise.all([config(), get().refreshReadiness()]);
  },

  refreshReadiness: oneAtATime(async () => {
    set({ readinessAt: Date.now() });
    const readiness = await commands.seogiReadiness();
    if (readiness.status === "ok") set({ readiness: readiness.data });
  }),

  refreshToday: async () => {
    // An answer from before an event was muted must not bring it back.
    const isNewest = askToday();
    const result = await commands.seogiToday();
    if (result.status === "ok" && isNewest()) set({ today: result.data });
  },

  refreshRecording: async () => {
    const result = await commands.seogiRecording();
    if (result.status !== "ok") return;
    const before = get().recording;
    set({ recording: result.data });
    // A recording that has just ended is the meeting to look at.
    if (before && !result.data) {
      await get().refreshMeetings();
      get().select(before.id);
      set({ view: { name: "home" } });
    }
  },

  refreshDetail: async () => {
    const { selected, view } = get();
    const id = view.name === "minutes" ? view.id : selected;
    if (!id) {
      set({ detail: null });
      return;
    }
    const result = await commands.seogiMeeting(id);
    const still = get();
    const shown =
      still.view.name === "minutes" ? still.view.id : still.selected;
    if (shown === id) {
      set({ detail: result.status === "ok" ? result.data : null });
    }
  },

  select: (id) => {
    if (get().selected !== id) set({ selected: id, detail: null });
    void get().refreshDetail();
  },

  open: (id, found) => {
    if (get().detail?.id !== id) set({ detail: null });
    set({
      selected: id,
      jump: found ? { id, ...found } : null,
      ...moved(get(), { name: "minutes", id }),
    });
    void get().refreshDetail();
  },

  clearJump: () => {
    if (get().jump) set({ jump: null });
  },

  setFinding: (change) => {
    const next = { ...get().finding, ...change };
    set({
      finding: next.open ? next : { open: false, query: "", found: null },
    });
  },

  go: (view) => {
    set({ ...moved(get(), view), jump: null });
    arrived(view);
  },

  setSettingsPart: (part) => set({ settingsPart: part }),

  goBack: () => {
    const { backStack, forwardStack, view, meetings } = get();
    const step = stepped(backStack, forwardStack, view, meetings);
    if (!step) return;
    set({
      view: step.to,
      backStack: step.from,
      forwardStack: step.onto,
      jump: null,
    });
    arrived(step.to);
  },

  goForward: () => {
    const { backStack, forwardStack, view, meetings } = get();
    const step = stepped(forwardStack, backStack, view, meetings);
    if (!step) return;
    set({
      view: step.to,
      forwardStack: step.from,
      backStack: step.onto,
      jump: null,
    });
    arrived(step.to);
  },

  downloadModel: async (model, here = false) => {
    if (get().downloads[model] !== undefined) return;
    set((state) => ({
      ...downloadAsked(state, model),
      downloadHere: here
        ? model
        : state.downloadHere === model
          ? null
          : state.downloadHere,
    }));
    const speakers = model === SPEAKER_MODEL;
    const result = speakers
      ? await commands.seogiDownloadDiarizer()
      : await commands.seogiDownloadSpeechModel(model);
    if (result.status === "error") {
      set((state) => downloadEnded(state, model, true, noSpace(result.error)));
    }
    await get().refreshSetup();
    // This command answers when the download is over, and says nothing else
    // of one that was stopped.
    if (speakers && result.status === "ok") {
      set((state) => downloadEnded(state, model, false));
    }
  },

  putOffNotice: (missing) =>
    set((state) => ({
      noticePutOff: { ...state.noticePutOff, [missing]: Date.now() },
    })),

  saveConfig: async (base, config) => {
    // The copy the screen changed goes with it: only what differs is saved,
    // so a setting changed elsewhere meanwhile (an event muted in the
    // banner) is not undone by this copy. It is the screen's own copy, not
    // the store's now, which may have been read again while it waited.
    const result = await commands.seogiSetConfig(base, config);
    if (result.status === "error") return result.error;
    set({ config });
    void get().refreshSetup();
    void get().refreshToday();
    // Another folder has other meetings.
    if (config.library_dir !== base.library_dir) void get().refreshMeetings();
    return null;
  },

  startRecording: async (event) => {
    if (!(await microphoneAllowed())) return MICROPHONE_DENIED;
    const result = await commands.seogiStartRecording(
      null,
      event?.uid ?? null,
      event?.start_ms ?? null,
    );
    await get().refreshRecording();
    return result.status === "error" ? result.error : null;
  },

  stopRecording: async () => {
    const result = await commands.seogiStopRecording();
    await get().refreshRecording();
    return result.status === "error" ? result.error : null;
  },

  dropDocuments: (dropped) => set({ droppedDocuments: dropped }),

  importPaths: async (paths) => {
    const tally: ImportTally = { added: 0, duplicates: 0, failed: [] };
    if (paths.length === 0) return tally;
    const result = await commands.seogiImport(paths);
    if (result.status !== "ok") {
      tally.failed.push({ path: paths[0] ?? "", reason: result.error });
      set({ lastImport: { tally, at: Date.now() } });
      return tally;
    }
    for (const file of result.data) {
      if (file.error)
        tally.failed.push({ path: file.path, reason: file.error });
      else if (file.duplicate) tally.duplicates += 1;
      else tally.added += 1;
    }
    set({ lastImport: { tally, at: Date.now() } });
    await get().refreshMeetings();
    const newest = result.data.find((file) => file.id);
    if (newest) get().select(newest.id);
    return tally;
  },
}));

function sameView(a: View, b: View): boolean {
  return (
    a.name === b.name &&
    (a.name !== "minutes" || (b.name === "minutes" && a.id === b.id))
  );
}

/** The new screen, with the one left behind remembered for going back. */
function moved(
  state: Pick<Seogi, "view" | "backStack">,
  view: View,
): Pick<Seogi, "view" | "backStack" | "forwardStack"> | { view: View } {
  if (sameView(state.view, view)) return { view };
  return {
    view,
    backStack: [...state.backStack, state.view].slice(-30),
    forwardStack: [],
  };
}

/** Whether a screen can still be shown: a meeting's minutes only while the
 *  meeting is in the list (not moved to the trash). */
function still(view: View, meetings: MeetingSummary[]): boolean {
  return view.name !== "minutes" || meetings.some((m) => m.id === view.id);
}

/** One step back (or forward) through `from`, past meetings that are gone;
 *  the screen left behind goes onto `onto`. `null` when nothing is left. */
function stepped(
  from: View[],
  onto: View[],
  view: View,
  meetings: MeetingSummary[],
): { to: View; from: View[]; onto: View[] } | null {
  const left = [...from];
  let to = left.pop();
  while (to && !still(to, meetings)) to = left.pop();
  if (!to) return null;
  return {
    to,
    from: left,
    onto: still(view, meetings) ? [...onto, view] : onto,
  };
}

/** What a screen needs when it comes up. */
function arrived(view: View) {
  const state = useSeogi.getState();
  if (view.name === "home") void state.refreshDetail();
  if (view.name === "minutes") {
    useSeogi.setState({ selected: view.id });
    void state.refreshDetail();
  }
  if (view.name === "settings") {
    if (view.part) useSeogi.setState({ settingsPart: view.part });
    void state.refreshSetup();
  }
}

/** The folder of a meeting, from the list. */
export function folderOf(id: string): string | null {
  return useSeogi.getState().meetings.find((m) => m.id === id)?.folder ?? null;
}
