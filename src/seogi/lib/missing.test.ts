// Run with: bun src/seogi/lib/missing.test.ts

import assert from "node:assert/strict";
import type { Meeting, Provider, Readiness, SignIns } from "@/bindings";
import {
  allMissing,
  justDone,
  mayTranscribeAgain,
  minutesWait,
  missingNow,
  nothingWrites,
  PUT_OFF_MS,
  readForChosen,
  SPEAKER_MODEL,
  SPEAKER_MODEL_MISSING,
  speakersMissed,
  withNewKey,
} from "./missing";

const claude: Provider = { kind: "claude_cli", model: "m" };
const key: Provider = { kind: "anthropic", model: "m", key: "anthropic" };
const ready = {
  speech_model: "qwen",
  speech_model_ready: true,
  speech_model_stand_in: null,
  diarizer_ready: true,
  summary_way: claude,
  summary_ready: true,
  summary_fallback: null,
  summary_key_check: null,
  ollama_running: true,
  ollama_models: ["gemma3:12b"],
} as unknown as Readiness;
const noSpeech = { ...ready, speech_model_ready: false };
const standIn = { ...noSpeech, speech_model_stand_in: "turbo" };
const noAi = { ...ready, summary_ready: false };
const noSpeakers = { ...ready, diarizer_ready: false };

type Asked = Parameters<typeof missingNow>[0];
const now = 1_800_000_000_000;
const ask = (over: Partial<Asked>) =>
  missingNow({
    config: { set_up: true, diarize: true, summary: claude },
    readiness: ready,
    downloads: {},
    downloadHere: null,
    putOff: {},
    now,
    ...over,
  });

// Nothing missing, nothing said; each missing thing alone is said.
assert.equal(ask({}), null);
assert.equal(ask({ readiness: noSpeech }), "speech");
assert.equal(ask({ readiness: noAi }), "summary");
assert.equal(ask({ readiness: noSpeakers }), "speakers");
assert.equal(ask({ readiness: standIn }), "betterSpeech");

// A new key for the same way: what was said of the old one is not said of it.
const onKey = { set_up: true, diarize: true, summary: key };
const badKey: Readiness = {
  ...noAi,
  summary_way: key,
  summary_key_check: "wrong",
};
assert.equal(ask({ config: onKey, readiness: badKey }), "summary");
for (const [check, said] of [
  ["works", null],
  ["unchecked", null],
  ["no_credit", "summary"],
] as const)
  assert.equal(
    ask({ config: onKey, readiness: withNewKey(onKey, badKey, check) }),
    said,
  );
// What was read is about another way: it stays as it is.
assert.equal(withNewKey(onKey, noAi, "works"), noAi);

// Several at once: only the worst.
const nothing = { ...noSpeech, summary_ready: false, diarizer_ready: false };
assert.equal(ask({ readiness: nothing }), "speech");
assert.equal(
  ask({ readiness: { ...nothing, speech_model_stand_in: "turbo" } }),
  "summary",
);
assert.equal(
  ask({ readiness: { ...standIn, diarizer_ready: false } }),
  "speakers",
);

// Not before it is known, nor before set-up.
assert.equal(ask({ readiness: null }), null);
assert.equal(ask({ config: null, readiness: nothing }), null);
assert.equal(
  ask({
    config: { set_up: false, diarize: true, summary: claude },
    readiness: nothing,
  }),
  null,
);

// Telling speakers apart turned off: its model is not missed.
assert.equal(
  ask({
    config: { set_up: true, diarize: false, summary: claude },
    readiness: noSpeakers,
  }),
  null,
);

assert.deepEqual(
  allMissing({ diarize: false, summary: claude }, noSpeakers),
  [],
);
assert.deepEqual(allMissing({ diarize: true, summary: claude }, nothing), [
  "speech",
  "summary",
  "speakers",
]);

// Another way was chosen since: what was read says nothing of the AI, only
// of the rest, until it is read for that one.
const chosen = { set_up: true, diarize: true, summary: key };
assert.equal(readForChosen({ summary: claude }, ready), true);
assert.equal(
  readForChosen({ summary: { model: "m", kind: "claude_cli" } }, ready),
  true,
);
assert.equal(
  readForChosen({ summary: { ...claude, model: "n" } }, ready),
  false,
);
assert.equal(ask({ config: chosen, readiness: noAi }), null);
assert.equal(ask({ config: chosen, readiness: nothing }), "speech");
assert.equal(
  ask({ config: chosen, readiness: { ...noAi, diarizer_ready: false } }),
  "speakers",
);
assert.equal(
  ask({ config: chosen, readiness: { ...noAi, summary_way: key } }),
  "summary",
);

// Downloading elsewhere it is quiet; from the line itself it stays, for the
// progress. Another missing thing is still said meanwhile.
const downloads = { [SPEAKER_MODEL]: 0 };
assert.equal(ask({ readiness: noSpeakers, downloads }), null);
assert.equal(
  ask({ readiness: noSpeakers, downloads, downloadHere: SPEAKER_MODEL }),
  "speakers",
);
assert.equal(
  ask({ readiness: { ...noSpeakers, summary_ready: false }, downloads }),
  "summary",
);
assert.equal(ask({ readiness: noSpeech, downloads: { qwen: 40 } }), null);

// Put off, it gives way to the next and comes back a day later.
const both = { ...noSpeakers, summary_ready: false };
assert.equal(ask({ readiness: both, putOff: { summary: now } }), "speakers");
assert.equal(
  ask({ readiness: both, putOff: { summary: now, speakers: now } }),
  null,
);
assert.equal(
  ask({ readiness: both, putOff: { summary: now - PUT_OFF_MS + 1 } }),
  "speakers",
);
assert.equal(
  ask({ readiness: both, putOff: { summary: now - PUT_OFF_MS } }),
  "summary",
);

// Another way writes the minutes, or the key may well be right: no line.
assert.equal(
  nothingWrites({
    ...noAi,
    summary_fallback: { kind: "claude_cli", model: "" },
  }),
  false,
);
assert.equal(nothingWrites({ ...noAi, summary_key_check: "unchecked" }), false);
assert.equal(nothingWrites({ ...noAi, summary_key_check: "no_credit" }), true);

// A meeting that was on its way is done; not one that was already, nor one
// seen for the first time.
const at = (id: string, status: Meeting["status"]) => ({ id, status });
assert.equal(justDone([at("a", "working")], [at("a", "done")]), true);
assert.equal(justDone([at("a", "transcribed")], [at("a", "done")]), true);
assert.equal(justDone([at("a", "working")], [at("a", "transcribed")]), false);
assert.equal(justDone([at("a", "done")], [at("a", "done")]), false);
assert.equal(justDone([], [at("a", "done")]), false);
assert.equal(
  justDone(
    [at("a", "done"), at("b", "working")],
    [at("a", "done"), at("b", "working")],
  ),
  false,
);

// Minutes made without the speaker model.
const unsplit = {
  status: "done",
  template_id: "",
  stats: { diarize_skipped: SPEAKER_MODEL_MISSING },
  transcript: { model: "qwen", segments: [{}] },
  minutes: [{ template_id: "memo" }],
} as unknown as Meeting;
const on = { diarize: true, summary: claude };
assert.equal(speakersMissed(unsplit, on, noSpeakers), "download");
assert.equal(speakersMissed(unsplit, on, ready), "again");
// Transcribing again takes the old minutes away: not while none can come.
assert.equal(speakersMissed(unsplit, on, noAi), "");
assert.equal(speakersMissed({ ...unsplit, minutes: [] }, on, noAi), "again");
// Nor while no speech model is here to give the transcript back.
assert.equal(speakersMissed(unsplit, on, noSpeech), "");
assert.equal(speakersMissed({ ...unsplit, minutes: [] }, on, noSpeech), "");
assert.equal(speakersMissed(unsplit, on, standIn), "again");
assert.equal(mayTranscribeAgain(unsplit, on, ready), true);
assert.equal(mayTranscribeAgain(unsplit, on, noSpeech), false);
assert.equal(mayTranscribeAgain(unsplit, on, noAi), false);
// A key out of balance gives way to a model here, and to nothing else.
const noCredit: Readiness = { ...noAi, summary_key_check: "no_credit" };
assert.equal(mayTranscribeAgain(unsplit, on, noCredit), true);
assert.equal(
  mayTranscribeAgain(unsplit, on, { ...noCredit, ollama_models: [] }),
  false,
);
assert.equal(speakersMissed(unsplit, on, null), "");
assert.equal(
  speakersMissed(unsplit, { ...on, diarize: false }, noSpeakers),
  "",
);
// Nor before that is known: not read yet, or read for the way before. A
// meeting with no minutes to lose does not depend on the AI.
const other = { diarize: true, summary: key };
const bare = { ...unsplit, minutes: [] };
assert.equal(mayTranscribeAgain(unsplit, on, null), null);
assert.equal(mayTranscribeAgain(unsplit, null, ready), null);
assert.equal(mayTranscribeAgain(unsplit, other, ready), null);
assert.equal(mayTranscribeAgain(unsplit, other, noAi), null);
assert.equal(mayTranscribeAgain(unsplit, other, noSpeech), false);
assert.equal(mayTranscribeAgain(bare, other, noAi), true);
assert.equal(speakersMissed(unsplit, other, ready), "");
assert.equal(speakersMissed(unsplit, other, noSpeakers), "download");
const quiet: Partial<Meeting>[] = [
  // Splitting was off when it was transcribed, or failed for another reason.
  { stats: { ...unsplit.stats!, diarize_skipped: null } },
  { stats: { ...unsplit.stats!, diarize_skipped: "it crashed" } },
  { stats: null },
  { transcript: { ...unsplit.transcript!, model: "text:timed" } },
  { transcript: { ...unsplit.transcript!, segments: [] } },
  { transcript: null },
  { template_id: "memo" },
  { status: "queued" },
  { status: "working" },
];
for (const change of quiet)
  assert.equal(speakersMissed({ ...unsplit, ...change }, on, noSpeakers), "");

// The first run: whether minutes would wait with the way in the table.
const out: SignIns = { claude: "missing", codex: "signed_out" };
const noOllama = { ollama_running: false, ollama_models: [] };
const wait = (over: Partial<Parameters<typeof minutesWait>[0]>) =>
  minutesWait({
    mode: "local",
    hasKey: false,
    readiness: noOllama,
    signIns: out,
    ...over,
  });
assert.equal(wait({}), true);
assert.equal(
  wait({ readiness: { ollama_running: true, ollama_models: [] } }),
  true,
);
assert.equal(wait({ readiness: ready }), false);
// Chosen to stay on this computer, a signed-in plan does not stand in.
assert.equal(
  wait({ signIns: { claude: "signed_in", codex: "missing" } }),
  true,
);
assert.equal(wait({ mode: "login" }), true);
assert.equal(wait({ mode: "key" }), true);
assert.equal(wait({ mode: "key", hasKey: true }), false);
for (const mode of ["login", "key"] as const) {
  assert.equal(
    wait({ mode, signIns: { claude: "missing", codex: "signed_in" } }),
    false,
  );
  assert.equal(wait({ mode, readiness: ready }), false);
}
// Not known yet: nothing is said.
assert.equal(wait({ readiness: null }), false);
assert.equal(wait({ mode: "login", signIns: null }), false);

console.log("missing: ok");
