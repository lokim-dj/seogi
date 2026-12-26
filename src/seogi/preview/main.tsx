// Seogi's screens in a plain browser, on made-up data, without the backend.
// For looking at a screen while working on it and for taking pictures of
// every screen in one go (scripts/seogi-screens.mjs). Not part of the app.
//
//   http://localhost:1420/src/seogi/preview/index.html?screen=home
//   screen = home | home-going | home-going-long | home-many | minutes |
//            recording | onboarding | settings | waiting | banner-starting |
//            banner-ready | settings-dictation |
//            indicator-listening | indicator-tidying | indicator-note |
//            indicator-nowhere | card | card-empty | minutes-edited |
//            minutes-editing | minutes-fixed | settings-vocabulary |
//            minutes-polished | settings-polish | minutes-failed |
//            minutes-unwritten | minutes-text | minutes-plaintext |
//            minutes-checks
//   &claude=missing|signed_out|signed_in&codex=… sets where the two
//   subscription tools stand (settings, onboarding).
//   &summary=key starts on '내 API 키' (Anthropic); &key=anthropic has its
//   key saved.
//   &os=windows shows the screens as on Windows (no Mac Calendar, no
//   macOS permission rows).
//   &step=2 or &step=3 opens the first-run screen on that step.
//   &ollama=empty starts on '내 컴퓨터' with an Ollama that answers but
//   has no model yet, &ollama=missing with no Ollama at all;
//   &diarizer=missing has no model for telling speakers apart. Their
//   download keys take a moment; &download=fail makes them fail.
//   What the home says is missing (lib/missing.ts): &diarizer=missing;
//   &summary=login&claude=missing&ollama=missing has no AI for minutes;
//   &speech=missing has another speech model standing in, &speech=none has
//   none; &splitting=off turns telling speakers apart off. Any of them
//   together show the worst first.
//   minutes-unsplit was transcribed while the speaker model was missing;
//   with &diarizer=missing it still is.
//   minutes-edited has a task changed, one taken out, one added and a
//   transcript line fixed; minutes-editing opens the boxes for changing a
//   task and a line. minutes-fixed has a misheard word fixed by the user
//   and one fixed by the vocabulary as the recording was transcribed;
//   settings-vocabulary opens 설정 › 녹음 › 용어집.
//   minutes-polished shows the transcript polished for reading, with the
//   '말한 그대로 보기' key; settings-polish opens 설정 › 녹음 with
//   '받아쓴 글 다듬기' on.
//   minutes-failed is a recording that could not be transcribed;
//   minutes-unwritten one transcribed whose minutes could not be written.
//   minutes-text is a meeting brought in as another app's transcript with
//   speakers and times (Clova Note's export, #216): no recording, the times
//   shown alone; minutes-plaintext the same from text without times.
//   minutes-checks has several lines to check, in tasks and other parts, one
//   long, one doubted for several things, and three more marked faintly; &audio=none has no recording.
//   card opens the one-page summary of the made-up consultation; card-empty
//   the same meeting with no decisions, no numbers, nothing to check and a
//   long title. What the card's save keys would write is kept in
//   window.__savedCard (for scripts/seogi-screens.mjs).

import React from "react";
import ReactDOM from "react-dom/client";
import { emit } from "@tauri-apps/api/event";
import {
  mockConvertFileSrc,
  mockIPC,
  mockWindows,
} from "@tauri-apps/api/mocks";
import type {
  CheckReason,
  Config,
  Dictation,
  DictationStatus,
  DriveStatus,
  Entry,
  Found,
  FoundPlace,
  KeyCheck,
  Meeting,
  MeetingSummary,
  Misheard,
  Naming,
  PhoneStatus,
  Provider,
  Readiness,
  RecordingState,
  Segment,
  SignIn,
  SignIns,
  Template,
  Tool,
  Upcoming,
  Word,
  WordFix,
} from "@/bindings";
import call from "../../../src-tauri/src/seogi/templates/call.json";
import consult from "../../../src-tauri/src/seogi/templates/consult.json";
import meetingTemplate from "../../../src-tauri/src/seogi/templates/meeting.json";
import { doubtCount, doubted } from "../lib/doubts";
import { SPEAKER_MODEL, SPEAKER_MODEL_MISSING } from "../lib/missing";
import { isCloudModel } from "../lib/summary";
import memo from "../../../src-tauri/src/seogi/templates/memo.json";
import vendor from "../../../src-tauri/src/seogi/templates/vendor.json";
import consultMeeting from "./fixtures/consult.json";

const screen =
  new URLSearchParams(window.location.search).get("screen") ?? "home";
const now = Date.now();
const minute = 60000;
const today = (hours: number, minutes: number) => {
  const d = new Date(now);
  d.setHours(hours, minutes, 0, 0);
  return d.getTime();
};

const done = consultMeeting as unknown as Meeting;
// Minutes asked to be written again, the old ones kept meanwhile:
// `&rewrite=waiting`, `writing`, `retrying` or `failed` (#210).
{
  const rewrite = new URLSearchParams(window.location.search).get("rewrite");
  if (rewrite) {
    done.rewrite_minutes = true;
    done.status = rewrite === "writing" ? "working" : "transcribed";
    done.error =
      rewrite === "retrying" || rewrite === "failed" ? "summary_model" : "";
    done.retry_at_ms = rewrite === "retrying" ? Date.now() + 600_000 : 0;
  }
}
// A draft shown while the meeting is read: `&draft=checking`, `waiting`,
// `retrying` or `failed`; and finished minutes with a part that could not
// be read and one that may miss a task: `&parts=said` (#227).
const draft = new URLSearchParams(window.location.search).get("draft");
if (draft && done.minutes?.[0]) {
  done.minutes[0].draft = true;
  done.minutes[0].parts = [
    { from_ms: 0, to_ms: 26 * minute, state: "read" },
    { from_ms: 25 * minute, to_ms: 52 * minute, state: "waiting" },
  ];
  done.status = draft === "checking" ? "working" : "transcribed";
  done.error =
    draft === "retrying" || draft === "failed" ? "summary_model" : "";
  done.retry_at_ms = draft === "retrying" ? Date.now() + 600_000 : 0;
}
if (
  new URLSearchParams(window.location.search).get("parts") === "said" &&
  done.minutes?.[0]
) {
  done.minutes[0].parts = [
    { from_ms: 0, to_ms: 18 * minute, state: "full" },
    { from_ms: 17 * minute, to_ms: 35 * minute, state: "read" },
    { from_ms: 34 * minute, to_ms: 52 * minute, state: "unread" },
  ];
}
// Every task has its id, as a meeting in Drive does (issue #67).
(done.minutes?.[0]?.sections ?? []).forEach((section, s) =>
  section.entries.forEach((entry, e) => {
    if (!entry.id) entry.id = `preview-${s}-${e}`;
  }),
);
done.started_at_ms = today(10, 30);
if (new URLSearchParams(window.location.search).get("mic") === "lost") {
  // `?screen=minutes&mic=lost`: the lid closed for a moment mid-meeting.
  done.gaps = [{ at_ms: 100_000, gap_ms: 17_000 }];
}
if (
  new URLSearchParams(window.location.search).get("missed") === "1" &&
  done.transcript
) {
  // `?screen=minutes&missed=1`: a stretch the speech model could not get
  // through (music, a noise it loops on).
  done.transcript.missed = [{ start_ms: 60_000, end_ms: 88_000 }];
}
if (screen === "minutes-edited" || screen === "minutes-editing") {
  // What the user changed: a task's words, one taken out, one added, and a
  // transcript line fixed (src-tauri/src/seogi/minutes.rs, transcript.rs).
  const tasks = done.minutes?.[0]?.sections.find(
    (section) => section.kind === "actions",
  );
  if (tasks && screen === "minutes-edited") {
    const changed = tasks.entries[2];
    changed.original = changed.text;
    changed.text = "공사 신고와 엘리베이터 보양을 착공 전에 처리하기로 했다.";
    const [gone] = tasks.entries.splice(1, 1);
    tasks.removed = [{ index: 1, entry: gone }];
    tasks.entries.push({
      text: "현관 중문 견적을 두 곳에서 받아 보기로 했다.",
      owner: "",
      due: "",
      sources: [],
      reasons: [],
      done: false,
      faint: false,
      original: null,
      added: true,
      id: "added-1",
    });
    const line = done.transcript?.segments[1];
    if (line) line.edited = line.text.replace(/\s*$/, " 거실부터 볼게요.");
  }
}
if (screen === "minutes-fixed") {
  // A word the user fixed, and one the vocabulary fixed as the recording was
  // transcribed (src-tauri/src/seogi/transcript.rs, WordFix).
  const segments = done.transcript?.segments ?? [];
  const user = segments[5];
  if (user) {
    const at = Array.from(user.text).join("").indexOf("우물천장탄");
    user.fixes = [{ at, from: "우물천장탄", to: "우물천장", auto: false }];
    user.edited = user.text.replace("우물천장탄", "우물천장");
  }
  // The vocabulary's fix is in the words as transcribed already.
  const auto = segments[9];
  if (auto) auto.fixes = [{ at: 4, from: "삼연동", to: "3연동", auto: true }];
}
if (screen === "minutes-polished") {
  // The transcript polished for reading (src-tauri/src/seogi/polish.rs):
  // a few lines read tidied, the rest as said.
  const tidied: Record<number, string> = {
    0: "안녕하세요, 이서진 고객님. 저는 디자인을 맡은 김서윤 실장입니다.",
    2: "네, 안녕하세요. 32평인데 예산은 4500만원 안쪽으로 맞추고 싶어요.",
    3: "알겠습니다. 먼저 거실부터 말씀드리면, 우물천장을 살리고 간접등을 넣는 안을 준비했습니다.",
    13: "거실과 방은 각마루로 하고, 주방만 타일로 나누는 분들이 많습니다.",
    20: "주방은 상부장을 없애고 싶은데, 수납이 부족할까 봐 걱정이에요.",
    22: "그건 견적을 보고 결정할게요.",
    24: "안방에는 붙박이장을 새로 짜고 싶어요.",
  };
  const segments = done.transcript?.segments ?? [];
  done.polish = {
    model: "claude sonnet",
    lines: Object.entries(tidied).flatMap(([index, text]) => {
      const line = segments[Number(index)];
      return line ? [{ start_ms: line.start_ms, from: line.text, text }] : [];
    }),
    note: "",
    kept_as_said: 1,
  };
}
if (screen === "minutes-failed") {
  // Tried and given up: the file could not be read (app/queue.rs, set_back).
  done.status = "failed";
  done.error = "cannot_decode";
  done.transcript = null;
  done.minutes = [];
}
if (screen === "minutes-unwritten") {
  // Transcribed, and the minutes could not be written: the queue keeps it
  // transcribed with the error and, having given up, retry_at_ms 0
  // (app/queue.rs).
  done.status = "transcribed";
  done.error = "summary_model_refused";
  done.retry_at_ms = 0;
  done.minutes = [];
}
if (screen === "minutes-unsplit") {
  // Transcribed without the model that tells speakers apart
  // (src-tauri/src/seogi/pipeline.rs): no speakers, tasks without owners.
  done.people = [];
  if (done.stats) {
    done.stats.diarized = false;
    done.stats.diarize_skipped = SPEAKER_MODEL_MISSING;
  }
  if (done.transcript) {
    done.transcript.speakers = [];
    for (const line of done.transcript.segments) line.speaker = 0;
  }
  for (const section of done.minutes?.[0]?.sections ?? [])
    for (const entry of section.entries) entry.owner = "";
}
if (screen === "minutes-text" || screen === "minutes-plaintext") {
  // Brought in as a .txt another app wrote (src-tauri/src/seogi/text_in.rs):
  // nothing to play, and for plain text no times to show.
  done.audio_file = "한빛아파트 상담.txt";
  done.stats = null;
  if (done.transcript) {
    done.transcript.model =
      screen === "minutes-text" ? "text:timed" : "text:plain";
    done.transcript.corrections = [];
  }
}
if (screen === "minutes-split" || screen === "minutes-split-recorded") {
  // Two people heard as many (#224): a Clova Note .txt that split them
  // into "참석자 N", or a recording whose speaker model did.
  const text = screen === "minutes-split";
  const segments = done.transcript?.segments ?? [];
  const label = (id: number) => (text ? `참석자 ${id}` : `화자 ${id}`);
  segments.forEach((line) => {
    if (line.speaker === 3) line.speaker = 2;
  });
  const split: Record<number, number> = {
    5: 4,
    9: 5,
    13: 4,
    15: 6,
    17: 7,
    21: 8,
    25: 6,
    31: 9,
    33: 10,
    38: 11,
  };
  Object.entries(split).forEach(([index, speaker]) => {
    const line = segments[Number(index)];
    if (line) line.speaker = speaker;
  });
  if (done.transcript) {
    const ids = [...new Set(segments.map((line) => line.speaker))].sort(
      (a, b) => a - b,
    );
    done.transcript.speakers = ids.map((id) => ({ id, name: label(id) }));
  }
  if (text) {
    done.audio_file = "한빛아파트 상담.txt";
    done.stats = null;
    done.people = [];
    if (done.transcript) done.transcript.model = "text:timed";
  } else {
    done.people = ["김서윤", "이서진"];
  }
}
if (screen === "minutes-checks") {
  // Doubts in tasks and in other parts, a long one, one with no moment
  // behind it, and faint ones past those put first
  // (src-tauri/src/seogi/minutes/tasks.rs, keep_checks).
  const doubt = (
    key: string,
    index: number,
    reason: CheckReason,
    faint = false,
  ) => {
    const entry = done.minutes?.[0]?.sections.find((s) => s.key === key)
      ?.entries[index];
    if (entry) Object.assign(entry, { reasons: [reason], faint });
    return entry;
  };
  for (const section of done.minutes?.[0]?.sections ?? [])
    section.entries.forEach((entry, index) => {
      entry.id = `${section.key}-${index}`;
    });
  const long = doubt("our_tasks", 1, "due_unclear");
  if (long)
    long.text =
      "박도현 소장이 주방 가구 견적을 두 곳에서 받아 상부장이 있는 안과 없는 안으로 나누고, 키 큰 장과 냉장고장 치수를 고친 도면과 함께 다음 주 안에 고객에게 전달하기로 했다.";
  // Doubted for more than one thing, the lightest said first.
  const several = doubt("decisions", 1, "unsure_speech");
  several?.reasons.push("weak_support", "conflicting", "numbers_differ");
  // For the flows: the backend's record moves on while the screen is open.
  Object.assign(window, {
    __meeting: done,
    __changed: () => emit("meeting-changed", { id: done.id }),
  });
  doubt("budget", 4, "number_not_in_source");
  const nowhere = doubt("customer_tasks", 0, "owner_unclear");
  if (nowhere) nowhere.sources = [];
  doubt("materials", 1, "unsure_speech", true);
  doubt("materials", 4, "loose_quote", true);
  doubt("site", 1, "unsure_speech", true);
  if (new URLSearchParams(window.location.search).get("audio") === "none") {
    done.audio_file = "한빛아파트 상담.txt";
    done.stats = null;
    if (done.transcript) done.transcript.model = "text:timed";
  }
}
if (screen === "card-empty") {
  // Nothing decided, no amounts, nothing doubted, and a long title.
  done.customer = "";
  done.title =
    "한빛아파트 103동 1502호 거실 천장과 바닥, 주방 상부장과 붙박이장까지 길게 이야기한 두 번째 상담";
  const minutes = done.minutes?.[0];
  if (minutes) {
    minutes.title = done.title;
    minutes.sections = minutes.sections.filter(
      (section) =>
        section.kind === "actions" ||
        section.key === "open" ||
        section.key === "concerns",
    );
    for (const section of minutes.sections) {
      for (const entry of section.entries) entry.reasons = [];
    }
  }
}

// Whether the preview may read the Mac's calendars: asked once, like the
// system does.
let macAccess = "not_determined";
// The first-run screen starts with the microphone not yet allowed, so its
// permission rows show their buttons.
let micAllowed = screen !== "onboarding";

const config: Config = {
  library_dir: "",
  watched: [
    {
      path: "/Users/me/Library/CloudStorage/GoogleDrive-me@work.example/내 드라이브/녹음함",
      enabled: true,
      template_id: "",
      since_ms: 0,
    },
  ],
  language: "ko",
  diarize:
    new URLSearchParams(window.location.search).get("splitting") !== "off",
  speech_model: "",
  summary:
    {
      key: {
        kind: "anthropic",
        model: "claude-opus-5-5",
        key: "anthropic",
      } as Provider,
      // An Ollama cloud model saved before ADR 0002: shown, not used.
      cloud: {
        kind: "ollama",
        base_url: "http://localhost:11434",
        model: "gemma4:cloud",
      } as Provider,
      login: { kind: "claude_cli", model: "claude-sonnet-5-5" } as Provider,
    }[new URLSearchParams(window.location.search).get("summary") ?? ""] ??
    (new URLSearchParams(window.location.search).has("ollama")
      ? {
          kind: "ollama",
          model: "gemma3:12b",
          base_url: "http://localhost:11434",
        }
      : { kind: "claude_cli", model: "claude-sonnet-5-5" }),
  vocabulary_path: "",
  input_device: "",
  calendar_urls: ["https://calendar.example/secret.ics"],
  mac_calendars: [],
  remind: true,
  remind_minutes_before: 1,
  set_up: screen !== "onboarding",
  record_shortcut: "Ctrl+Alt+R",
  mark_shortcut: "Ctrl+Alt+M",
  muted_events: ["weekly"],
  minutes_beside_source: true,
  drive_upload_own: false,
  drive_upload_audio: true,
  polish: screen === "settings-polish",
  dictation: {
    enabled: screen === "settings-dictation" || screen === "onboarding",
    tidy: screen === "settings-dictation",
    tidy_with: {
      kind: "ollama",
      base_url: "http://localhost:11434",
      model: "gemma3:4b",
    },
    numbers: true,
  },
};

const qwen = "handy-computer/Qwen3-ASR-1.7B-gguf/Qwen3-ASR-1.7B-Q8_0.gguf";
const dictation: Dictation = {
  enabled: config.dictation.enabled,
  shortcut: "option+space",
  press: "both",
  typing: "paste",
  model: qwen,
  sounds: false,
  fillers: true,
  tidy: config.dictation.tidy,
  tidy_with: config.dictation.tidy_with,
  numbers: config.dictation.numbers,
  keep: 5,
};

// The recent dictations; "지우기" takes them out for the rest of the visit.
let recentDictations = [
  {
    id: 2,
    text: "내일 회의는 3시로 옮기고요, 자료는 다음 두 가지를 준비해 주세요.\n1. 매출표\n2. 일정표",
    at_ms: now - 4 * minute,
  },
  { id: 1, text: "네, 오늘 안에 보내 드릴게요.", at_ms: now - 31 * minute },
];
const dictationStatus = (): DictationStatus => ({
  permitted: screen !== "settings-dictation" && screen !== "onboarding",
  active: dictation.enabled,
  handy_installed: true,
  handy_running: true,
  shortcut_trouble: null,
  taken: [
    { keys: "Ctrl+Alt+R", by: "record" },
    { keys: "Ctrl+Alt+M", by: "mark" },
    { keys: "option+space", by: "handy" },
    { keys: "option+shift+space", by: "handy" },
  ],
  models: [
    {
      id: qwen,
      label: "Qwen3 ASR 1.7B",
      downloaded: true,
      size_mb: 2100,
      speed: "fair",
      accurate: true,
      recommended: false,
    },
    {
      id: "handy-computer/Fun-ASR-MLT-Nano-2512-gguf/Fun-ASR-MLT-Nano-2512-Q8_0.gguf",
      label: "Fun-ASR Nano",
      downloaded: false,
      size_mb: 1000,
      speed: "fast",
      accurate: true,
      recommended: true,
    },
  ],
  tidy_choices: [
    {
      provider: {
        kind: "ollama",
        base_url: "http://localhost:11434",
        model: "gemma3:4b",
      },
      label: "gemma3:4b",
      speed: "fast",
      last_ms: 620,
      metered: false,
    },
    {
      provider: {
        kind: "ollama",
        base_url: "http://localhost:11434",
        model: "gemma3:12b",
      },
      label: "gemma3:12b",
      speed: "fair",
      last_ms: null,
      metered: false,
    },
    {
      provider: { kind: "claude_cli", model: "haiku" },
      label: "Claude Haiku",
      speed: "slow",
      last_ms: null,
      metered: true,
    },
  ],
  ollama_running: true,
  recent: [...recentDictations],
});

// `?speech=missing` shows the speech model not downloaded yet, with the
// old default standing in; `?speech=none` with nothing standing in.
const speechParam = new URLSearchParams(window.location.search).get("speech");
const speechMissing = speechParam === "missing" || speechParam === "none";
const readiness: Readiness = {
  speech_model: qwen,
  speech_model_ready: !speechMissing,
  speech_model_stand_in:
    speechParam === "missing"
      ? "handy-computer/whisper-large-v3-turbo-gguf/whisper-large-v3-turbo-Q8_0.gguf"
      : null,
  speech_model_bytes: 2083 * 1024 * 1024,
  speech_model_chosen: false,
  speech_models: [
    {
      id: qwen,
      downloaded: !speechMissing,
      downloading: false,
      bytes: 2083 * 1024 * 1024,
    },
    {
      id: "handy-computer/whisper-large-v3-turbo-gguf/whisper-large-v3-turbo-Q8_0.gguf",
      downloaded: true,
      downloading: false,
      bytes: 845 * 1024 * 1024,
    },
    {
      id: "handy-computer/Fun-ASR-MLT-Nano-2512-gguf/Fun-ASR-MLT-Nano-2512-Q8_0.gguf",
      downloaded: true,
      downloading: false,
      bytes: 849 * 1024 * 1024,
    },
  ],
  diarizer_ready:
    new URLSearchParams(window.location.search).get("diarizer") !== "missing",
  ffmpeg: true,
  ollama_running:
    new URLSearchParams(window.location.search).get("ollama") !== "missing",
  ollama_models: new URLSearchParams(window.location.search).has("ollama")
    ? []
    : ["gemma3:12b"],
  claude_cli: true,
  codex_cli: false,
  summary: "claude sonnet",
  summary_way: { kind: "claude_cli", model: "sonnet" },
  summary_ready: true,
  summary_key_check: null,
  summary_model_refused: false,
  summary_fallback: null,
  codex_old: new URLSearchParams(window.location.search).get("codex") === "old",
  claude_models: [
    { id: "claude-opus-5-5", label: "Opus 5.5" },
    { id: "claude-sonnet-5-5", label: "Sonnet 5.5" },
  ],
  codex_models: [
    { id: "gpt-6.2-sol", label: "GPT-6.2 Sol" },
    { id: "gpt-6.2-astra", label: "GPT-6.2 Astra" },
  ],
  vocabulary_path: "/Users/me/Documents/서기 용어집",
  vocabulary_terms: 312,
  library: "/Users/me/Documents/서기",
  drives: [
    {
      account: "me@example.com",
      inbox:
        "/Users/me/Library/CloudStorage/GoogleDrive-me@example.com/내 드라이브/녹음함",
      inbox_exists: false,
    },
    {
      account: "me@work.example",
      inbox:
        "/Users/me/Library/CloudStorage/GoogleDrive-me@work.example/내 드라이브/녹음함",
      inbox_exists: true,
    },
  ],
  local_inbox: "/Users/me/녹음함",
  microphone: "granted",
};

const summary = (over: Partial<MeetingSummary>): MeetingSummary => ({
  id: "x",
  title: "",
  started_at_ms: now,
  duration_ms: 0,
  origin: "recorded",
  status: "done",
  stage: "",
  percent: 0,
  error: "",
  kind: "",
  template_id: "",
  summary: "",
  actions: 0,
  verified: 0,
  to_check: 0,
  done: 0,
  speakers: 0,
  folder: "/Users/me/Documents/서기/2026-11-24 1030 이서진 1차 상담",
  ...over,
});

const minutes = done.minutes?.[0];
const meetings: MeetingSummary[] = [
  summary({
    id: done.id,
    title: "[회의실A] 이서진 / 마감재 선택",
    started_at_ms: today(10, 30),
    duration_ms: 52 * minute,
    kind: "고객 상담",
    template_id: "consult",
    summary: minutes?.summary ?? "",
    actions: 8,
    verified: minutes?.verified ?? 0,
    to_check: 1,
    ...(draft === "checking"
      ? {
          status: "working" as const,
          stage: "reading_minutes",
          percent: 88,
          step: 1,
          steps: 2,
        }
      : {}),
  }),
  summary({
    id: "working",
    title: "[미팅] 새봄마루 / 원목마루 단가",
    started_at_ms: today(9, 0),
    duration_ms: 38 * minute,
    origin: "watched",
    status: "working",
    stage: "reading_minutes",
    percent: 86,
    step: 4,
    steps: 9,
    template_id: "vendor",
  }),
  summary({
    id: "yesterday-1",
    title: "[회의] 11월 착공 일정 조율",
    started_at_ms: today(17, 10) - 24 * 60 * minute,
    duration_ms: 44 * minute,
    kind: "회의",
    template_id: "meeting",
    actions: 4,
    verified: 21,
  }),
  summary({
    id: "yesterday-2",
    title: "[회의실B] 정하람 / 2차 상담",
    started_at_ms: today(13, 0) - 24 * 60 * minute,
    duration_ms: 81 * minute,
    origin: "watched",
    kind: "고객 상담",
    template_id: "consult",
    actions: 3,
    verified: 17,
    to_check: 2,
  }),
  summary({
    id: "transcribing",
    title: "[미팅] 새봄창호 / 중문 실측",
    started_at_ms: today(15, 30) - 4 * 24 * 60 * minute,
    duration_ms: 27 * minute,
    origin: "watched",
    status: "working",
    stage: "transcribing",
    percent: 62,
    template_id: "vendor",
  }),
  summary({
    id: "queued",
    title: "",
    started_at_ms: today(11, 0) - 4 * 24 * 60 * minute,
    duration_ms: 12 * minute,
    origin: "imported",
    status: "queued",
  }),
  summary({
    id: "older",
    title: "[회의] 주간 공정 회의",
    started_at_ms: today(9, 30) - 4 * 24 * 60 * minute,
    duration_ms: 35 * minute,
    kind: "회의",
    template_id: "meeting",
    actions: 5,
    verified: 19,
  }),
];

const upcoming: Upcoming[] = [
  {
    event: {
      uid: "consult",
      title: "[회의실A] 김서윤 / 초도 상담",
      start_ms: now + 12 * minute,
      end_ms: now + 72 * minute,
      location: "회의실A",
      attendees: ["박도현"],
    },
    muted: false,
  },
  {
    event: {
      uid: "vendor",
      title: "[미팅] 새봄타일 / 욕실 타일 샘플",
      start_ms: now + 162 * minute,
      end_ms: now + 222 * minute,
      location: "",
      attendees: [],
    },
    muted: false,
  },
  {
    event: {
      uid: "weekly",
      title: "[회의] 주간 공정 회의",
      start_ms: now + 252 * minute,
      end_ms: now + 312 * minute,
      location: "",
      attendees: [],
    },
    muted: true,
  },
];

// An event going on since early afternoon, and the next one soon: the
// record key names the going one, the next one is beside it
// (screen=home-going; home-going-long gives the going one a long name).
const going: Upcoming[] = [
  {
    event: {
      uid: "review",
      title: "[회의실B] 한결 / 3차 디자인 검토",
      start_ms: now - 163 * minute,
      end_ms: now + 77 * minute,
      location: "회의실B",
      attendees: [],
    },
    muted: false,
  },
  {
    event: {
      uid: "site",
      title: "[미팅] 새봄타일 / 현장 실측",
      start_ms: now + 17 * minute,
      end_ms: now + 77 * minute,
      location: "",
      attendees: [],
    },
    muted: false,
  },
];

const goingLong: Upcoming[] = going.map((upcoming, index) =>
  index === 0
    ? {
        ...upcoming,
        event: {
          ...upcoming.event,
          title:
            "[회의실B] 한결 / 3차 디자인 검토 · 주방 상판 · 욕실 타일 · 조명 위치 최종 확인",
        },
      }
    : upcoming,
);

// A full afternoon: one leads, three are listed, the rest counted
// (screen=home-many).
const many: Upcoming[] = [
  ["m1", "[회의실A] 윤슬 / 2차 상담", 25],
  ["m2", "[미팅] 새봄조명 / 조명 견본", 85],
  ["m3", "[회의] 공정 점검", 130],
  ["m4", "[회의실B] 다온 / 계약 전 확인", 190],
  ["m5", "[미팅] 새봄창호 / 견적 설명", 250],
].map(([uid, title, from]) => ({
  event: {
    uid: String(uid),
    title: String(title),
    start_ms: now + Number(from) * minute,
    end_ms: now + (Number(from) + 50) * minute,
    location: "",
    attendees: [],
  },
  muted: false,
}));

const recording: RecordingState = {
  id: "recording",
  started_at_ms: now - 23 * minute - 41000,
  elapsed_ms: 23 * minute + 41000,
  level: 0.31,
  marks_ms: [4 * minute + 12000, 12 * minute + 41000, 19 * minute + 5000],
  device: "MacBook Pro 마이크",
  no_sound: false,
  // `?screen=recording&mic=lost`: the lid closed mid-meeting.
  reconnecting:
    new URLSearchParams(window.location.search).get("mic") === "lost",
};

const recordingMeeting: Meeting = {
  ...done,
  id: "recording",
  title: "김서윤 초도 상담",
  status: "recording",
  transcript: null,
  minutes: [],
  template_id: "consult",
  customer: "김서윤",
  people: ["박도현"],
  marks_ms: recording.marks_ms,
  mark_notes: ["예산 이야기", "", "착공일"],
  event: {
    uid: "consult",
    title: "[회의실A] 김서윤 / 초도 상담",
    start_ms: now - 24 * minute,
    end_ms: now + 36 * minute,
  },
};

/** A section of the made-up minutes, by its key. */
/** Gives an entry the user's words, as `Entry::rewrite` does. */
const rewrite = (entry: Entry, words: string) => {
  const text = words.trim();
  const written = entry.original ?? entry.text;
  entry.original = written !== text && !entry.added ? written : null;
  if (typeof entry.settled === "string") entry.settled = text;
  entry.text = text;
};

/** Whether an entry is still what the screen showed, as `Entry::reads_as`. */
const readsAs = (entry: Entry, shown: Entry) =>
  (["text", "owner", "due", "reasons", "sources"] as const).every(
    (part) => JSON.stringify(entry[part]) === JSON.stringify(shown[part]),
  );

/** Takes the user's word on an entry, as `Entry::settle` does. */
const settle = (entry: Entry, words: string | null) => {
  const before = entry.text;
  if (words !== null) rewrite(entry, words);
  if (doubted(entry)) entry.settled = before;
};

const taskSection = (key: unknown) =>
  done.minutes?.[0]?.sections.find((section) => section.key === key);

/** What the backend's search gives for the one meeting with minutes here,
 *  in the same order (src-tauri/src/seogi/store.rs, `Meeting::found`). */
function search(query: string): Found[] {
  const words = query.trim().toLowerCase();
  if (!words) return [];
  const has = (text: string) => text.toLowerCase().includes(words);
  const places: FoundPlace[] = [];
  const add = (
    kind: FoundPlace["kind"],
    text: string,
    section = "",
    index = 0,
    ms: number | null = null,
  ) => places.push({ kind, text, section, index, ms });
  if (has(done.title)) add("title", done.title);
  const minutes = done.minutes?.[0];
  if (minutes) {
    const entries = (sections: typeof minutes.sections) => {
      for (const section of sections) {
        section.entries.forEach((entry, index) => {
          if (has(entry.text)) add("entry", entry.text, section.key, index);
          else if (has(entry.owner)) {
            add("entry", `${entry.owner} ${entry.text}`, section.key, index);
          }
        });
      }
    };
    entries(minutes.sections.filter((s) => s.kind === "actions"));
    (minutes.story ?? []).forEach((part, index) => {
      if (has(part.text)) add("story", part.text, "", index);
      else if (has(part.title)) {
        add("story", `${part.title} · ${part.text}`, "", index);
      }
    });
    if ((minutes.story ?? []).length === 0 && has(minutes.summary)) {
      add("summary", minutes.summary);
    }
    const rest = minutes.sections.filter((s) => s.kind !== "actions");
    entries([
      ...rest.filter((s) => s.key !== "open"),
      ...rest.filter((s) => s.key === "open"),
    ]);
  }
  (done.transcript?.segments ?? []).forEach((segment, index) => {
    if (has(segment.text)) {
      add("transcript", segment.text, "", index, segment.start_ms);
    }
  });
  const people = (done.people ?? []).join(", ");
  if (has(people)) add("people", people);
  if (places.length === 0) return [];
  return [{ id: done.id, places: places.slice(0, 5), total: places.length }];
}

/** Each speaker's talking in a meeting, the way talk.rs measures it. */
function talkOf(meeting: Meeting) {
  const totals = new Map<number, number>();
  for (const line of meeting.transcript?.segments ?? []) {
    if (line.speaker === 0) continue;
    const ms = line.end_ms - line.start_ms;
    totals.set(line.speaker, (totals.get(line.speaker) ?? 0) + ms);
  }
  const all = [...totals.values()].reduce((n, ms) => n + ms, 0) || 1;
  return [...totals.entries()]
    .sort((a, b) => b[1] - a[1])
    .map(([speaker, talk_ms]) => ({
      speaker,
      talk_ms,
      share: Math.round((talk_ms * 1000) / all) / 10,
      turns: 5,
      longest_ms: 12000,
      longest_at_ms: 15000,
      questions: 1,
      cut_ins: 1,
    }));
}

const templates = [
  meetingTemplate,
  consult,
  vendor,
  call,
  memo,
] as unknown as Template[];

const windows =
  new URLSearchParams(window.location.search).get("os") === "windows";

// The vocabulary, as the settings list it: generic words, two learnt in a
// meeting (src-tauri/src/seogi/vocab.rs).
const todayIso = (() => {
  const d = new Date(now);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
})();
let vocabularyWords: Word[] = [
  {
    term: "우물천장",
    misheard: [
      { form: "우물천장탄", added_on: todayIso, meeting: done.title },
      { form: "우물 천정", added_on: "", meeting: "" },
    ],
    editable: true,
  },
  { term: "간접등", misheard: [], editable: true },
  { term: "포세린 타일", misheard: [], editable: true },
  {
    term: "3연동",
    misheard: [{ form: "삼연동", added_on: "", meeting: "" }],
    editable: true,
  },
  {
    term: "방마루",
    misheard: [{ form: "방마로", added_on: "", meeting: "" }],
    editable: true,
  },
  ...[
    "걸레받이",
    "몰딩",
    "중문",
    "도배",
    "줄눈",
    "실리콘",
    "붙박이장",
    "아트월",
  ].map((term) => ({ term, misheard: [], editable: true })),
];

/** How many characters of a line as transcribed a fix covers. */
const covers = (fix: WordFix) =>
  Array.from(fix.auto ? fix.to : fix.from).length;

/** A line's words with the user's word fixes put in, as the backend reads
 *  it (the vocabulary's are in its words already). */
function refix(line: Segment) {
  const fixes = [...(line.fixes ?? [])].sort((a, b) => a.at - b.at);
  line.fixes = fixes;
  const text = Array.from(line.text);
  let out = "";
  let next = 0;
  for (const fix of fixes) {
    out += text.slice(next, fix.at).join("") + fix.to;
    next = fix.at + covers(fix);
  }
  out += text.slice(next).join("");
  line.edited = out === line.text ? null : out;
}

/** The places a misheard word is fixed in the preview's meeting: where it
 *  was picked, and where else it starts a word (simpler than the backend's
 *  rules, enough to walk the flow). */
function fixPlaces(atMs: number, at: number, from: string) {
  const segments = done.transcript?.segments ?? [];
  const n = Array.from(from).length;
  const places: { line: Segment; at: number }[] = [];
  for (const line of segments) {
    const rewritten =
      line.edited !== null &&
      line.edited !== undefined &&
      !(line.fixes ?? []).length;
    if (rewritten) continue;
    const text = Array.from(line.text);
    // The picked place, from the line as read to the line as transcribed.
    let picked = -1;
    if (line.start_ms === atMs) {
      picked = at;
      for (const fix of line.fixes ?? []) {
        if (fix.at < picked) picked += covers(fix) - Array.from(fix.to).length;
      }
    }
    for (let i = 0; i + n <= text.length; i += 1) {
      if (text.slice(i, i + n).join("") !== from) continue;
      const taken = (line.fixes ?? []).some(
        (fix) => i < fix.at + covers(fix) && fix.at < i + n,
      );
      const starts = i === 0 || !/[\p{L}\p{N}]/u.test(text[i - 1]);
      if (!taken && (i === picked || (starts && n >= 2)))
        places.push({ line, at: i });
    }
  }
  return places;
}

mockWindows("main");
mockConvertFileSrc(windows ? "windows" : "macos");
Object.assign(window, {
  __TAURI_OS_PLUGIN_INTERNALS__: windows
    ? {
        platform: "windows",
        os_type: "windows",
        family: "windows",
        arch: "x86_64",
        eol: "\r\n",
        version: "10.0.26100",
        exe_extension: "exe",
      }
    : {
        platform: "macos",
        os_type: "macos",
        family: "unix",
        arch: "aarch64",
        eol: "\n",
        version: "15.0.0",
        exe_extension: "",
      },
});

// Where the two subscription tools stand: `&claude=missing&codex=signed_in`
// picks a state for each. A sign-in or an installation finishes a few
// seconds after it is started, as it would in the browser.
const query = new URLSearchParams(window.location.search);
const signInState = (name: string, fallback: SignIn): SignIn => {
  const value = query.get(name);
  // `&codex=old`: signed in, but too old to be asked.
  if (value === "old") return "signed_in";
  return value === "missing" || value === "signed_out" || value === "signed_in"
    ? value
    : fallback;
};
// The keys "saved" in the preview's keychain; `&key=anthropic` starts with
// one.
const savedKeys = new Set(query.getAll("key"));
// What checking a saved key says: `&keycheck=wrong`, `no_credit` or
// `unchecked`; it works otherwise.
const keyCheckParam = query.get("keycheck");
const keyCheck: KeyCheck =
  keyCheckParam === "wrong" ||
  keyCheckParam === "no_credit" ||
  keyCheckParam === "unchecked"
    ? keyCheckParam
    : "works";
const keyChecks = new Map<string, KeyCheck>(
  [...savedKeys].map((name) => [name, keyCheck]),
);
const signIns: SignIns = {
  claude: signInState("claude", "signed_in"),
  codex: signInState("codex", "signed_out"),
};

// With '내 API 키' chosen and no key saved, the backend names the way that
// writes instead: the signed-in Claude, ChatGPT, or none.
const readinessNow = (): Readiness => {
  const keyChosen =
    new URLSearchParams(window.location.search).get("summary") === "key";
  const checked = keyChosen ? (keyChecks.get("anthropic") ?? null) : null;
  const keyMissing =
    keyChosen && (!savedKeys.has("anthropic") || checked !== "works");
  if (config.summary.kind === "ollama")
    return {
      ...readiness,
      summary_ready: readiness.ollama_models.some(
        (name) => name === config.summary.model,
      ),
      // A cloud model saved under Ollama gives way only to a model on this
      // computer, as the backend's list of ways does (ADR 0002, decision 2).
      summary_fallback:
        isCloudModel(config.summary.model) && readiness.ollama_models[0]
          ? {
              kind: "ollama",
              base_url: "http://localhost:11434",
              model: readiness.ollama_models[0],
            }
          : null,
    };
  if (
    config.summary.kind === "claude_cli" ||
    config.summary.kind === "codex_cli"
  ) {
    // Signed out, or not here: the other plan writes, then a model here.
    const chosen = config.summary.kind === "claude_cli" ? "claude" : "codex";
    const other = chosen === "claude" ? "codex" : "claude";
    const writes = (tool: "claude" | "codex") =>
      signIns[tool] === "signed_in" &&
      !(tool === "codex" && readiness.codex_old);
    const ready = writes(chosen);
    return {
      ...readiness,
      claude_cli: signIns.claude !== "missing",
      codex_cli: signIns.codex !== "missing",
      summary_ready: ready,
      summary_fallback: ready
        ? null
        : writes(other)
          ? {
              kind: other === "claude" ? "claude_cli" : "codex_cli",
              model: "",
            }
          : readiness.ollama_models[0]
            ? {
                kind: "ollama",
                base_url: "http://localhost:11434",
                model: readiness.ollama_models[0],
              }
            : null,
    };
  }
  if (!keyMissing) return readiness;
  return {
    ...readiness,
    summary_ready: false,
    summary_key_check: checked,
    summary_fallback:
      signIns.claude === "signed_in"
        ? { kind: "claude_cli", model: "" }
        : signIns.codex === "signed_in"
          ? { kind: "codex_cli", model: "" }
          : null,
  };
};

// What the screens asked of the backend, for scripts/seogi-flows.mjs to read.
const calls: { command: string; args: Record<string, unknown> }[] = [];
Object.assign(window, { __seogiCalls: calls });
let isRecording = screen === "recording";
const phone: PhoneStatus = {
  available: true,
  account: "someone@example.com",
  connected: true,
  needs_reconnect: false,
  connecting: false,
  pulling: false,
  last_look_ms: Date.now() - 4 * 60_000,
  brought_in: 2,
  trouble: "",
};
// Meetings in Drive: one put up already, and "지난 회의 올리기" offering
// the ones done before connecting.
const drive: DriveStatus = {
  uploading: false,
  waiting: 0,
  audio_waiting: 0,
  excluded: [],
  uploaded: [],
  trouble: "",
};
let backlogLeft = 7;
// `?atLogin=off`: Seogi does not open at login (the phone row offers it, #232).
let atLogin =
  new URLSearchParams(window.location.search).get("atLogin") !== "off";
const trashedRows: MeetingSummary[] = [];

/** A model's download as the app reports it: progress, then its end;
 *  `&download=fail` makes it fail half way. */
async function pretendDownload(id: string, done: () => void) {
  for (let percent = 0; percent < 100; percent += 10) {
    if (percent === 50 && query.get("download") === "fail")
      throw "could not reach the download server";
    await emit("model-download-progress", {
      model_id: id,
      percentage: percent,
      downloaded: percent * 1.4e6,
      total: 1.4e8,
      bytes_per_sec: percent > 0 ? 2e6 : null,
    });
    await new Promise((resolve) => window.setTimeout(resolve, 300));
  }
  done();
  await emit("model-download-complete", id);
  return null;
}

mockIPC(
  (command, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    if (command.startsWith("seogi_") || command.startsWith("plugin:macos")) {
      calls.push({ command, args });
    }
    switch (command) {
      // The few commands that change something, so a flow can be walked.
      case "seogi_set_config":
        Object.assign(config, args.after as Config);
        return null;
      case "seogi_set_shortcut": {
        // F9 stands for a key another program holds, to see the refusal.
        const keys = String(args.keys);
        if (/F9$/.test(keys)) throw "shortcut_refused";
        const field =
          args.kind === "record" ? "record_shortcut" : "mark_shortcut";
        const other =
          args.kind === "record" ? "mark_shortcut" : "record_shortcut";
        if (keys && keys.toLowerCase() === config[other].toLowerCase()) {
          throw `shortcut_taken:${args.kind === "record" ? "mark" : "record"}`;
        }
        config[field] = keys;
        return null;
      }
      case "seogi_shortcuts_not_working":
        // A key written out the old way stands for one that never worked.
        return (["record", "mark"] as const).filter((kind) =>
          /[⌃⌥⌘⇧]/.test(
            config[kind === "record" ? "record_shortcut" : "mark_shortcut"],
          ),
        );
      case "seogi_copy_last_dictation":
        return null;
      case "seogi_forget_dictations": {
        const ids = args.ids as number[] | null;
        const before = recentDictations.length;
        recentDictations = ids
          ? recentDictations.filter((item) => !ids.includes(item.id))
          : [];
        return before - recentDictations.length;
      }
      case "seogi_sign_ins":
        return { ...signIns };
      case "seogi_phone_status":
        return { ...phone };
      case "seogi_phone_connect":
        Object.assign(phone, {
          connected: true,
          account: "someone@example.com",
        });
        return { ...phone };
      case "seogi_phone_disconnect":
        Object.assign(phone, { connected: false, account: "" });
        return { ...phone };
      case "seogi_drive_status":
        return { ...drive, excluded: [...drive.excluded] };
      case "seogi_drive_backlog":
        return {
          meetings: backlogLeft,
          bytes: backlogLeft > 0 ? 3.4 * 1024 ** 3 : 0,
        };
      case "seogi_drive_upload_backlog": {
        const n = backlogLeft;
        backlogLeft = 0;
        drive.waiting += n;
        return n;
      }
      case "seogi_drive_exclude": {
        const id = String(args.id);
        drive.excluded = drive.excluded.filter((item) => item !== id);
        if (args.excluded) drive.excluded.push(id);
        return null;
      }
      case "seogi_sign_in": {
        const tool = args.tool as Tool;
        window.setTimeout(() => (signIns[tool] = "signed_in"), 4000);
        return null;
      }
      case "seogi_open_install_page": {
        const tool = args.tool as Tool;
        window.setTimeout(() => (signIns[tool] = "signed_out"), 4000);
        return null;
      }
      case "seogi_ask": {
        // Asking can fail: with a code the screen knows, or with English it
        // must not show.
        const question = String(args.question);
        if (question.includes("방법"))
          return Promise.reject(
            "[seogi:no_way] the chosen way cannot be used and no model runs here",
          );
        if (question.includes("오류"))
          return Promise.reject(
            "Ollama is not running at http://localhost:11434",
          );
        // Nothing said backs this one.
        if (question.includes("다시"))
          return {
            text: "다음 주 화요일 오전 10시에 다시 보기로 했습니다.",
            found: true,
            sources: [],
            unsupported: true,
          };
        const source = done.minutes?.[0]?.sections[0]?.entries[0]?.sources[0];
        return {
          text: "신발장 도면을 다시 그려 금요일까지 보내기로 했습니다.",
          found: true,
          sources: source ? [source] : [],
          unsupported: false,
        };
      }
      case "seogi_try_summary":
        return { ok: true, ms: 2100, model: "claude sonnet", trouble: "" };
      case "seogi_dictation":
        return { ...dictation };
      case "seogi_dictation_status":
        return dictationStatus();
      case "seogi_set_dictation": {
        const next = args.dictation as Dictation;
        if (next.shortcut === "ctrl+option+r")
          return Promise.reject("shortcut_taken:record");
        Object.assign(dictation, next);
        return null;
      }
      case "seogi_name_speaker": {
        const speaker = done.transcript?.speakers.find(
          (one) => one.id === args.speaker,
        );
        if (speaker && args.scope === "all") speaker.name = String(args.name);
        return null;
      }
      case "seogi_tidy_speakers": {
        // As the backend does it: names given, then speakers joined.
        const t = done.transcript;
        if (!t) return null;
        for (const named of args.names as { id: number; name: string }[]) {
          const one = t.speakers.find((s) => s.id === named.id);
          if (one) one.name = named.name;
        }
        for (const join of args.joins as { speaker: number; into: number }[]) {
          t.segments.forEach((line) => {
            if (line.speaker === join.speaker) line.speaker = join.into;
          });
          t.speakers = t.speakers.filter((s) => s.id !== join.speaker);
        }
        return null;
      }
      case "seogi_restore_naming": {
        // As the backend does it: who said each line and who was given
        // each task, as kept before the naming.
        const kept = args.kept as Naming;
        if (done.transcript) {
          done.transcript.speakers = kept.speakers.map((one) => ({ ...one }));
          done.transcript.segments.forEach((line, i) => {
            line.speaker = kept.lines[i]?.speaker ?? line.speaker;
          });
        }
        const entries = (done.minutes ?? []).flatMap((m) =>
          m.sections.flatMap((section) => section.entries),
        );
        entries.forEach((entry, i) => {
          entry.owner = kept.tasks[i]?.owner ?? entry.owner;
        });
        return null;
      }
      case "seogi_talk":
        return {
          // Measured from the made-up meeting, as the backend would.
          speakers: talkOf(done),
          moments: [
            { at_ms: 40000, by: 1, from: 3, overlap_ms: 600 },
            { at_ms: 126000, by: 2, from: 3, overlap_ms: 300 },
          ],
        };

      case "seogi_terms_from_documents":
        return {
          terms: ["한빛마을", "새봄마루", "포세린 타일", "걸레받이"],
          skipped: [{ file: "현장 사진.jpg", reason: "pictures_local" }],
        };
      case "seogi_add_to_vocabulary":
        return (args.terms as string[]).length;
      case "plugin:dialog|open":
        if ((args.options as { directory?: boolean }).directory)
          return "/Users/me/Documents/새 회의 보관";
        return [
          "/Users/me/Documents/견적서.pdf",
          "/Users/me/Documents/현장 사진.jpg",
        ];
      case "seogi_delete_meeting": {
        const at = meetings.findIndex((one) => one.id === args.id);
        if (at >= 0) trashedRows.push(...meetings.splice(at, 1));
        return null;
      }
      case "seogi_undo_delete":
        meetings.push(...trashedRows.splice(0));
        meetings.sort((a, b) => b.started_at_ms - a.started_at_ms);
        return null;
      case "seogi_rename_meeting": {
        // As the backend does: the name, and the folder named after it.
        const title = String(args.title).trim();
        done.title = title;
        const row = meetings.find((m) => m.id === args.id);
        if (row) {
          row.title = title;
          row.folder = row.folder.replace(
            /(\d{4}-\d{2}-\d{2} \d{4}).*$/,
            `$1 ${title}`,
          );
        }
        return null;
      }
      case "seogi_set_meeting_info": {
        const info = args.info as Record<string, unknown>;
        const target = done as unknown as Record<string, unknown>;
        for (const [field, value] of Object.entries(info)) {
          if (value !== null) target[field] = value;
        }
        return null;
      }
      case "seogi_retry":
      case "seogi_retranscribe":
        // Queued again, as app/library.rs requeue does.
        if (command === "seogi_retranscribe") done.transcript = null;
        if (command === "seogi_retranscribe" || args.rewrite === true)
          done.minutes = [];
        done.status = done.transcript ? "transcribed" : "queued";
        done.error = "";
        return null;
      case "seogi_watch_folder":
        config.watched.push({
          path: String(args.path),
          enabled: true,
          template_id: "",
          since_ms: now,
        });
        return null;
      case "seogi_start_recording":
        isRecording = true;
        void emit("recording-changed", { recording: true });
        return "recording";
      case "seogi_stop_recording":
        isRecording = false;
        void emit("recording-changed", { recording: false });
        return "recording";
      case "seogi_mark":
        recording.marks_ms = [...recording.marks_ms, recording.elapsed_ms];
        return recording.elapsed_ms;
      case "seogi_remove_mark": {
        const shown = Number(args.index);
        const at = Number(args.atMs);
        const place =
          recording.marks_ms[shown] === at
            ? shown
            : recording.marks_ms.indexOf(at);
        if (place >= 0) {
          recording.marks_ms = recording.marks_ms.filter((_, i) => i !== place);
          recordingMeeting.marks_ms = recording.marks_ms;
          recordingMeeting.mark_notes = (
            recordingMeeting.mark_notes ?? []
          ).filter((_, i) => i !== place);
        }
        return null;
      }
      case "seogi_edit_task": {
        const entry = taskSection(args.section)?.entries[Number(args.index)];
        if (entry) rewrite(entry, String(args.text));
        return null;
      }
      case "seogi_settle_check":
      case "seogi_reopen_check": {
        const entry = taskSection(args.section)?.entries[Number(args.index)];
        if (!entry || !readsAs(entry, args.shown as Entry))
          return Promise.reject("[seogi:changed]");
        if (command === "seogi_settle_check") {
          settle(entry, args.text === null ? null : String(args.text));
        } else if (typeof entry.settled === "string") {
          rewrite(entry, entry.settled);
          entry.settled = null;
        }
        void emit("meeting-changed", { id: done.id });
        return null;
      }
      case "seogi_remove_task": {
        const section = taskSection(args.section);
        if (!section) return null;
        const index = Number(args.index);
        const [entry] = section.entries.splice(index, 1);
        section.removed = [...(section.removed ?? []), { index, entry }];
        return null;
      }
      case "seogi_restore_task": {
        const section = taskSection(args.section);
        const removed = section?.removed ?? [];
        const [back] = removed.splice(Number(args.removed), 1);
        if (section && back) {
          section.entries.splice(
            Math.min(back.index, section.entries.length),
            0,
            back.entry,
          );
        }
        return null;
      }
      case "seogi_add_task": {
        const section =
          taskSection(args.section) ??
          done.minutes?.[0]?.sections.find((item) => item.kind === "actions");
        section?.entries.push({
          text: String(args.text).trim(),
          owner: "",
          due: "",
          sources: [],
          reasons: [],
          done: false,
          faint: false,
          original: null,
          added: true,
          id: `added-${Date.now()}`,
        });
        return null;
      }
      case "seogi_word_places":
        return Math.max(
          1,
          fixPlaces(Number(args.atMs), Number(args.at), String(args.from))
            .length,
        );
      case "seogi_fix_word": {
        const from = String(args.from);
        const to = String(args.to);
        const places = fixPlaces(Number(args.atMs), Number(args.at), from);
        const before: Segment[] = [];
        for (const place of places) {
          if (!before.some((line) => line.start_ms === place.line.start_ms))
            before.push(structuredClone(place.line));
          place.line.fixes = [
            ...(place.line.fixes ?? []),
            { at: place.at, from, to, auto: false },
          ];
          refix(place.line);
        }
        let remembered = false;
        const known = vocabularyWords.some(
          (word) =>
            word.term === from || word.misheard.some((m) => m.form === from),
        );
        if (args.remember && Array.from(from).length >= 2 && !known) {
          const word = vocabularyWords.find((one) => one.term === to);
          const learnt = {
            form: from,
            added_on: todayIso,
            meeting: done.title,
          };
          if (word) word.misheard = [...word.misheard, learnt];
          else
            vocabularyWords.unshift({
              term: to,
              misheard: [learnt],
              editable: true,
            });
          remembered = true;
        }
        return { places: places.length, before, remembered };
      }
      case "seogi_unfix_words": {
        for (const kept of args.before as Segment[]) {
          const line = done.transcript?.segments.find(
            (one) => one.start_ms === kept.start_ms,
          );
          if (line) {
            line.edited = kept.edited;
            line.fixes = kept.fixes;
          }
        }
        if (args.forget) {
          for (const word of vocabularyWords) {
            if (word.term === args.to)
              word.misheard = word.misheard.filter((m) => m.form !== args.from);
          }
        }
        return null;
      }
      case "seogi_unfix_word": {
        for (const line of done.transcript?.segments ?? []) {
          if (
            line.start_ms < Number(args.fromMs) ||
            line.start_ms > Number(args.toMs)
          )
            continue;
          const fixes = line.fixes ?? [];
          const mine = (fix: WordFix) =>
            fix.from === args.from && fix.to === args.to;
          if (!fixes.some(mine)) continue;
          // The vocabulary's fix is in the words as transcribed: the heard
          // words come back as the user's fix over them.
          line.fixes = fixes.flatMap((fix) =>
            !mine(fix)
              ? [fix]
              : fix.auto
                ? [{ at: fix.at, from: fix.to, to: fix.from, auto: false }]
                : [],
          );
          refix(line);
        }
        return null;
      }
      case "seogi_vocabulary":
        return { words: structuredClone(vocabularyWords), writable: true };
      case "seogi_save_word": {
        const term = String(args.term).trim();
        const misheard = (args.misheard as Misheard[]).map((m) => ({
          ...m,
          added_on: m.added_on || todayIso,
        }));
        const old = args.old === null ? term : String(args.old);
        const at = vocabularyWords.findIndex((word) => word.term === old);
        const word = { term, misheard, editable: true };
        if (at >= 0) vocabularyWords[at] = word;
        else vocabularyWords.push(word);
        return null;
      }
      case "seogi_remove_word":
        vocabularyWords = vocabularyWords.filter(
          (word) => word.term !== args.term,
        );
        return null;
      case "seogi_edit_lines": {
        // Simpler than the backend's: the paragraph's words go to its first
        // line, unless they are the words transcribed.
        const segments = done.transcript?.segments ?? [];
        const first = segments.findIndex(
          (line) => line.start_ms === Number(args.fromMs),
        );
        if (first < 0) throw new Error("no line starts there");
        let last = first;
        while (
          segments[last + 1] &&
          segments[last + 1].speaker === segments[first].speaker &&
          segments[last + 1].end_ms <= Number(args.toMs)
        )
          last += 1;
        const lines = segments.slice(first, last + 1);
        const text = String(args.text).trim();
        const asTranscribed = lines.map((line) => line.text.trim()).join(" ");
        lines.forEach((line, index) => {
          line.edited = text === asTranscribed ? null : index === 0 ? text : "";
          line.fixes = [];
        });
        return null;
      }
      case "seogi_edit_conflicts": {
        // One task ticked on the computer and later taken back on the phone.
        const entry = done.minutes?.[0]?.sections[0]?.entries[0];
        return entry
          ? [
              {
                key: `done:${entry.id}`,
                other: "true",
                other_side: "computer",
                other_at_ms: 0,
              },
            ]
          : [];
      }
      case "seogi_set_action_done": {
        const section = done.minutes?.[0]?.sections.find(
          (item) => item.key === args.section,
        );
        const entry = section?.entries[Number(args.index)];
        if (entry) entry.done = Boolean(args.done);
        return null;
      }
      case "get_app_settings":
        return { app_language: "ko", autostart_enabled: atLogin };
      case "change_autostart_setting":
        atLogin = Boolean(args.enabled);
        return null;
      case "seogi_login_item":
        // `?loginItem=needs_approval` shows it switched off in System Settings.
        return (
          new URLSearchParams(window.location.search).get("loginItem") ??
          (atLogin ? "on" : "off")
        );
      case "seogi_open_login_items":
        return null;
      case "seogi_download_dictation_model":
        return null;
      case "plugin:opener|open_url":
        // Ollama's page: installed and running a few seconds later.
        window.setTimeout(() => (readiness.ollama_running = true), 4000);
        return null;
      case "seogi_download_diarizer":
        return pretendDownload(SPEAKER_MODEL, () => {
          readiness.diarizer_ready = true;
        });
      case "seogi_download_speech_model":
        return pretendDownload(String(args.model), () => {
          readiness.speech_model_ready = true;
          readiness.speech_model_stand_in = null;
        });
      case "seogi_pull_summary_model":
        // A download takes a while; `&download=fail` makes it fail.
        return new Promise((resolve, reject) =>
          window.setTimeout(
            () =>
              new URLSearchParams(window.location.search).get("download") ===
              "fail"
                ? reject("could not reach the download server")
                : resolve(null),
            2500,
          ),
        );
      case "seogi_config":
        return config;
      case "seogi_templates":
        return templates;
      case "seogi_ollama_answers":
        return readiness.ollama_running;
      case "seogi_readiness":
        return { ...readinessNow(), summary_way: { ...config.summary } };
      case "seogi_meetings":
        // The home counts what is left to check, as the backend does.
        meetings[0].to_check = doubtCount(done.minutes?.[0]?.sections ?? []);
        return isRecording
          ? [
              summary({
                id: "recording",
                status: "recording",
                folder:
                  "/Users/me/Documents/서기/2026-11-24 1400 김서윤 초도 상담",
              }),
              ...meetings,
            ]
          : [...meetings];
      case "seogi_save_summary_card":
        (window as unknown as { __savedCard: unknown }).__savedCard = {
          kind: args.kind,
          data: args.data,
        };
        return args.kind === "report"
          ? `/Users/me/Documents/서기/${done.id}/${done.title} 회의 보고서.pdf`
          : `/Users/me/Documents/서기/${done.id}/${done.title} 한 장 요약.${String(args.kind)}`;
      case "seogi_copy_image":
        return null;
      case "seogi_meeting":
        if (args.id === "recording") return recordingMeeting;
        // A fresh copy each time, as the backend gives.
        if (args.id === done.id) return structuredClone(done);
        throw new Error("no such meeting in the preview");
      case "seogi_recording":
        // A fresh copy each time, as the backend gives: the screen redraws
        // only for a new object, so marks added or taken back show.
        return isRecording ? structuredClone(recording) : null;
      case "seogi_today":
        // A fresh copy each time, as the backend gives.
        return structuredClone(
          screen === "home-going"
            ? going
            : screen === "home-going-long"
              ? goingLong
              : screen === "home-many"
                ? many
                : upcoming,
        );
      case "seogi_upcoming":
        return [...upcoming, ...going, ...many].map((shown) => shown.event);
      case "seogi_mute_event": {
        // Turned off: the next one takes its place, as in the app.
        const off = args.muted === true;
        for (const list of [upcoming, going, many]) {
          for (const shown of list) {
            if (shown.event.uid === args.uid) shown.muted = off;
          }
        }
        config.muted_events = config.muted_events.filter(
          (uid) => uid !== args.uid,
        );
        if (off) config.muted_events.push(String(args.uid));
        return null;
      }
      case "seogi_banner":
        if (screen === "banner-starting") {
          return { kind: "starting", event: upcoming[0].event };
        }
        if (screen === "banner-ready") {
          return {
            kind: "ready",
            id: done.id,
            title: "[미팅] 새봄마루 / 원목마루 단가",
            actions: 4,
            to_check: 1,
          };
        }
        return null;
      case "seogi_search":
        return search(String(args.query));
      case "seogi_microphones":
        return [];
      case "seogi_has_key":
        return savedKeys.has(String(args.name));
      case "seogi_set_key":
        if (keyCheck !== "wrong") {
          savedKeys.add(String(args.name));
          keyChecks.set(String(args.name), keyCheck);
        }
        return keyCheck;
      case "seogi_remove_key":
        savedKeys.delete(String(args.name));
        keyChecks.delete(String(args.name));
        return null;
      case "seogi_key_models":
        return [
          "claude-sonnet-5-5",
          "claude-opus-5-5",
          "claude-haiku-5-5",
          "claude-fable-5-2",
        ];
      case "plugin:macos-permissions|check_microphone_permission":
        return micAllowed;
      case "plugin:macos-permissions|check_accessibility_permission":
        return dictationStatus().permitted;
      case "plugin:macos-permissions|request_microphone_permission":
        micAllowed = true;
        return null;
      case "seogi_try_notification":
        return null;
      case "get_windows_microphone_permission_status":
        return {
          supported: true,
          app_access: "allowed",
          desktop_app_access: "allowed",
          device_access: "allowed",
          overall_access: micAllowed ? "allowed" : "denied",
        };
      case "seogi_check_calendar": {
        const source = String(args.source ?? "").trim();
        const good = source.endsWith(".ics");
        // A real calendar takes a moment to answer over the network.
        return new Promise((resolve) => window.setTimeout(resolve, 800)).then(
          () => ({
            ok: good,
            today: good ? upcoming.length : 0,
            error: good ? "" : "could not read the calendar file",
            reason: good ? "" : "not_address",
            address: source.replace(/^webcal:\/\//i, "https://"),
            next: good ? upcoming[0].event : null,
            read_at_ms: now,
          }),
        );
      }
      case "seogi_calendar_status": {
        const read = {
          ok: true,
          today: upcoming.length,
          error: "",
          reason: "",
          address: "",
          next: upcoming[0].event,
          read_at_ms: now,
        };
        return {
          mac: config.mac_calendars.length > 0 ? read : null,
          addresses: config.calendar_urls.map(() => read),
        };
      }
      case "get_active_notices":
        // `?permission-lost` shows the bands for lost permissions.
        return new URLSearchParams(window.location.search).has(
          "permission-lost",
        )
          ? [
              {
                code: "CalendarPermissionLost",
                level: "error",
                source: "calendar",
                detail: "not_determined",
              },
              {
                code: "TypingPermissionLost",
                level: "error",
                source: "typing",
                detail: null,
              },
            ]
          : [];
      case "plugin:app|version":
        return "0.1.0";
      case "plugin:updater|check":
        // `?update` shows a new version on offer.
        return new URLSearchParams(window.location.search).has("update")
          ? {
              rid: 1,
              currentVersion: "0.1.0",
              version: "0.1.1",
              date: new Date(now).toISOString(),
              body: "- 회의록 모델을 목록에서 고릅니다.\n- 맥 캘린더 앱의 일정을 읽습니다.\n- 그 밖의 고친 점",
              rawJson: {},
            }
          : null;
      case "seogi_mac_calendar_access":
        return macAccess;
      case "seogi_mac_calendar_request":
        macAccess = "granted";
        return macAccess;
      case "seogi_mac_calendars":
        return [
          { id: "work", title: "업무", account: "me@work.example" },
          { id: "home", title: "개인", account: "iCloud" },
        ];
      default:
        return null;
    }
  },
  { shouldMockEvents: true },
);

async function show() {
  const root = ReactDOM.createRoot(
    document.getElementById("root") as HTMLElement,
  );
  if (screen.startsWith("indicator-")) {
    await import("../i18n");
    const { default: RecordingOverlay } = await import(
      "../../overlay/RecordingOverlay"
    );
    document.body.style.background = "#d9dbdf";
    root.render(
      <div style={{ width: 440, height: 50, position: "relative" }}>
        <RecordingOverlay />
      </div>,
    );
    const kind = screen.slice(10);
    window.setTimeout(() => {
      if (kind === "listening") {
        void emit("show-overlay", "recording");
        void emit("recording-ready", null);
        window.setInterval(
          () =>
            void emit(
              "mic-level",
              Array.from({ length: 16 }, () => 0.2 + Math.random() * 0.7),
            ),
          80,
        );
      } else if (kind === "tidying") {
        void emit("show-overlay", "processing");
      } else if (kind === "nowhere") {
        void emit("overlay-note", "nowhere");
        void emit("show-overlay", "notice");
      } else {
        void emit("overlay-note", "tidyLimit");
        void emit("show-overlay", "notice");
      }
    }, 300);
    return;
  }
  if (screen.startsWith("banner")) {
    await import("../i18n");
    await import("../seogi.css");
    const { default: Banner } = await import("../banner/Banner");
    document.body.style.background = "#d9dbdf";
    root.render(
      <div style={{ width: 384 }}>
        <Banner />
      </div>,
    );
    return;
  }
  const { default: SeogiApp } = await import("../App");
  const { useSeogi } = await import("../store");
  root.render(
    <React.StrictMode>
      <SeogiApp />
    </React.StrictMode>,
  );
  // Go to the screen asked for once the first load is in.
  const stop = useSeogi.subscribe((state) => {
    if (!state.loaded) return;
    stop();
    if (screen === "minutes" || screen.startsWith("minutes-"))
      state.open(done.id);
    if (screen === "minutes-editing") {
      // Press "고치기" on the second task and on the third transcript line
      // once they are on the screen.
      const press = window.setInterval(() => {
        const task = document.querySelector<HTMLElement>(
          '[data-task="1"] .acts button',
        );
        if (!task) return;
        window.clearInterval(press);
        task.click();
        const details = Array.from(
          document.querySelectorAll<HTMLDetailsElement>("details"),
        );
        for (const fold of details) fold.open = true;
        window.setTimeout(() => {
          document
            .querySelectorAll<HTMLElement>(".tline .acts button")[2]
            ?.click();
        }, 100);
      }, 50);
    }
    if (screen.startsWith("card")) {
      state.open(done.id);
      // Press "한 장 요약" once the minutes are on the screen.
      const press = window.setInterval(() => {
        const key = document.querySelector<HTMLElement>("[data-card-open]");
        if (!key) return;
        window.clearInterval(press);
        key.click();
      }, 50);
    }
    if (screen === "onboarding") {
      // `&step=2` or `&step=3`: press "다음" that many times less one.
      let presses = Number(query.get("step") ?? 1) - 1;
      const press = window.setInterval(() => {
        const key = document.querySelector<HTMLElement>("[data-step-next]");
        if (presses <= 0 || !key) {
          if (presses <= 0) window.clearInterval(press);
          return;
        }
        presses -= 1;
        key.click();
      }, 50);
    }
    if (screen === "settings") state.go({ name: "settings" });
    if (screen === "settings-dictation")
      state.go({ name: "settings", part: "dictation" });
    if (screen === "settings-polish")
      state.go({ name: "settings", part: "recording" });
    // The phone and Drive (with `&atLogin=off`, the line offering to open at login).
    if (screen === "settings-keep")
      state.go({ name: "settings", part: "keep" });
    if (screen === "settings-vocabulary") {
      state.go({ name: "settings", part: "recording" });
      // Press the vocabulary's "열기" once the settings are on the screen.
      const press = window.setInterval(() => {
        const key = document.querySelector<HTMLElement>(
          'button[aria-label="용어집 열기"]',
        );
        if (!key) return;
        window.clearInterval(press);
        key.click();
      }, 50);
    }
    if (screen === "waiting") state.select("working");
  });
}

void show();
