// What a meeting needs and this computer does not have yet, so that it is
// said before a meeting is spoiled by it: the home's one line, the line on
// minutes made without the model that tells speakers apart, and the first
// run's line about who writes the minutes.

import type {
  Config,
  KeyCheck,
  Meeting,
  MeetingSummary,
  Provider,
  Readiness,
  SignIns,
} from "@/bindings";
import { fromText } from "./sound";
import { LOCAL, sameWay, type Mode } from "./summary";

/** The id downloads of the model that tells speakers apart go by
 *  (`DIARIZER_ID` in src-tauri/src/managers/model.rs). */
export const SPEAKER_MODEL = "speaker-diarizer";

/** What a meeting's `diarize_skipped` says when that model was missing
 *  (`DIARIZER_MISSING` in src-tauri/src/seogi/pipeline.rs). */
export const SPEAKER_MODEL_MISSING = "the speaker model is not installed";

/** What can be missing, the one that hurts a meeting most first: with no
 *  speech model at all nothing is even transcribed; with no AI there are no
 *  minutes; without the speaker model the minutes do not say who does what;
 *  and with another speech model standing in, a few more words are wrong. */
export const MISSING = [
  "speech",
  "summary",
  "speakers",
  "betterSpeech",
] as const;
export type Missing = (typeof MISSING)[number];

/** How long "나중에" puts a line off. It also comes back when the app is
 *  started again; Seogi stays open for weeks, so that alone would be
 *  nearly never. */
export const PUT_OFF_MS = 24 * 60 * 60 * 1000;

/** The model whose download solves it; `null` when a download does not. */
export function modelFor(
  missing: Missing,
  readiness: Pick<Readiness, "speech_model">,
): string | null {
  if (missing === "summary") return null;
  return missing === "speakers" ? SPEAKER_MODEL : readiness.speech_model;
}

/** Whether a recording can be transcribed now: the speech model is here, or
 *  another stands in. */
function canTranscribe(readiness: Readiness): boolean {
  return readiness.speech_model_ready || !!readiness.speech_model_stand_in;
}

/** Whether what is known of the AI is about the way chosen now. Just after
 *  another was chosen it is still about the one before, and says nothing. */
export function readForChosen(
  config: Pick<Config, "summary">,
  readiness: Pick<Readiness, "summary_way">,
): boolean {
  return sameWay(config.summary, readiness.summary_way);
}

/** `readiness` once a new key was saved for the way chosen and `check` is
 *  what its company said: the way is the same, so what was read before would
 *  go on being said of the new key until it is read again. */
export function withNewKey<T extends Pick<Readiness, "summary_way">>(
  config: Pick<Config, "summary">,
  readiness: T,
  check: KeyCheck,
): T {
  if (!readForChosen(config, readiness)) return readiness;
  return {
    ...readiness,
    summary_key_check: check,
    summary_ready: check === "works",
    summary_fallback: null,
  };
}

/** Whether transcribing a meeting again would give back what it takes away
 *  at once, the transcript and the minutes: not while there is no speech
 *  model, nor, for a meeting with minutes, while nothing can write them.
 *  `null` while that is not known yet. */
export function mayTranscribeAgain(
  meeting: Pick<Meeting, "minutes">,
  config: Pick<Config, "summary"> | null,
  readiness: Readiness | null,
): boolean | null {
  if (!config || !readiness) return null;
  if (!canTranscribe(readiness)) return false;
  if (!meeting.minutes?.length) return true;
  if (!readForChosen(config, readiness)) return null;
  return !nothingWrites(readiness) || aModelHereTakesOver(readiness);
}

/** Whether a model on this computer writes in place of a key with no
 *  balance left (`next_way` in src-tauri/src/seogi/llm.rs). Readiness names
 *  no fallback then, as the key is still tried first. */
function aModelHereTakesOver(
  readiness: Pick<Readiness, "summary_key_check" | "ollama_models">,
): boolean {
  return (
    readiness.summary_key_check === "no_credit" &&
    readiness.ollama_models.length > 0
  );
}

/** Whether nothing can write the minutes now, as far as is known: the way
 *  chosen is not ready and no other stands in. A key that could not be
 *  checked (no internet) may well be right, so nothing is said of it. */
export function nothingWrites(
  readiness: Pick<
    Readiness,
    "summary_ready" | "summary_fallback" | "summary_key_check"
  >,
): boolean {
  return (
    !readiness.summary_ready &&
    !readiness.summary_fallback &&
    readiness.summary_key_check !== "unchecked"
  );
}

/** Whether a meeting seen on its way is done now. Its minutes may tell that
 *  something can write them after all. */
export function justDone(
  before: Pick<MeetingSummary, "id" | "status">[],
  now: Pick<MeetingSummary, "id" | "status">[],
): boolean {
  const onTheWay = new Set(
    before.filter((m) => m.status !== "done").map((m) => m.id),
  );
  return now.some((m) => m.status === "done" && onTheWay.has(m.id));
}

/** Everything missing that the settings need, the worst first. */
export function allMissing(
  config: Pick<Config, "diarize" | "summary">,
  readiness: Readiness,
): Missing[] {
  const isMissing: Record<Missing, boolean> = {
    speech: !canTranscribe(readiness),
    summary: readForChosen(config, readiness) && nothingWrites(readiness),
    speakers: config.diarize && !readiness.diarizer_ready,
    betterSpeech:
      !readiness.speech_model_ready && !!readiness.speech_model_stand_in,
  };
  return MISSING.filter((name) => isMissing[name]);
}

/** What the home says is missing: the worst one, or nothing. */
export function missingNow({
  config,
  readiness,
  downloads,
  downloadHere,
  putOff,
  now,
}: {
  config: Pick<Config, "set_up" | "diarize" | "summary"> | null;
  /** `null` until it was read once: nothing is said on a guess. */
  readiness: Readiness | null;
  /** The downloads under way, by model id. */
  downloads: Record<string, number>;
  /** The model whose download was started from the line itself: only that
   *  one keeps its line, to show how far it is. */
  downloadHere: string | null;
  /** When each was put off. */
  putOff: Partial<Record<Missing, number>>;
  now: number;
}): Missing | null {
  if (!config?.set_up || !readiness) return null;
  const shown = allMissing(config, readiness).find((name) => {
    const since = putOff[name];
    if (since !== undefined && now - since < PUT_OFF_MS) return false;
    const model = modelFor(name, readiness);
    return !model || downloads[model] === undefined || model === downloadHere;
  });
  return shown ?? null;
}

/** What minutes made without the speaker model offer: getting it, or, once
 *  it is here, transcribing the meeting again. "" when there is nothing to
 *  say: speakers were not asked for (then or now), the meeting came as text,
 *  it is a memo by choice, it is on its way again already, or transcribing
 *  it again would lose it (`mayTranscribeAgain`). */
export function speakersMissed(
  meeting: Pick<
    Meeting,
    "stats" | "status" | "template_id" | "transcript" | "minutes"
  >,
  config: Pick<Config, "diarize" | "summary"> | null,
  readiness: Readiness | null,
): "" | "download" | "again" {
  if (
    meeting.stats?.diarize_skipped !== SPEAKER_MODEL_MISSING ||
    !meeting.transcript?.segments.length ||
    fromText(meeting) ||
    // The user, a folder's or a calendar's rule chose it. One the minutes
    // settled on by themselves is kept apart (`minutes.template_id`), and
    // may be a memo only because no speakers were heard (#263).
    meeting.template_id === "memo" ||
    meeting.status === "queued" ||
    meeting.status === "working" ||
    !config?.diarize ||
    !readiness
  )
    return "";
  if (!readiness.diarizer_ready) return "download";
  return mayTranscribeAgain(meeting, config, readiness) ? "again" : "";
}

/** Whether the model `provider` names is in Ollama's list. */
function hasModel(models: string[], provider: Provider): boolean {
  return (
    models.includes(provider.model) ||
    models.includes(`${provider.model}:latest`)
  );
}

/** On the first run: whether minutes would not be written with the way in
 *  the table as things stand. The same ways stand in as in the backend
 *  (`Ways::to_try` in src-tauri/src/seogi/llm.rs): nothing for '내 컴퓨터',
 *  whose text stays here; for the others a signed-in plan, a saved key or a
 *  model here. False while that is not known yet. */
export function minutesWait({
  mode,
  hasKey,
  readiness,
  signIns,
}: {
  mode: Mode;
  /** A key is saved, or is in the field for the way chosen. */
  hasKey: boolean;
  readiness: Pick<Readiness, "ollama_running" | "ollama_models"> | null;
  signIns: SignIns | null;
}): boolean {
  if (!readiness) return false;
  if (mode === "local")
    return (
      !readiness.ollama_running || !hasModel(readiness.ollama_models, LOCAL)
    );
  if (!signIns) return false;
  return !(
    signIns.claude === "signed_in" ||
    signIns.codex === "signed_in" ||
    hasKey ||
    readiness.ollama_models.length > 0
  );
}
