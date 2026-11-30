// bun src/seogi/lib/sound.test.ts

import assert from "node:assert/strict";
import type { Meeting } from "@/bindings";
import { fromText, hasRecording, hasTimes, soundOf } from "./sound";

const transcript = (model: string) =>
  ({ model }) as unknown as Meeting["transcript"];

// A transcript brought in as a .txt has no recording behind it.
assert.equal(hasRecording({ audio_file: "회의.txt" }), false);
assert.equal(hasRecording({ audio_file: "회의.TXT" }), false);
assert.equal(hasRecording({ audio_file: "회의.m4a" }), true);

// Its times are shown only when the other app wrote them.
assert.equal(hasTimes({ transcript: transcript("text:timed") }), true);
assert.equal(hasTimes({ transcript: transcript("text:plain") }), false);
assert.equal(hasTimes({ transcript: transcript("whisper") }), true);
assert.equal(hasTimes({ transcript: null }), true);

// It is told apart from a transcribed recording.
assert.equal(fromText({ transcript: transcript("text:plain") }), true);
assert.equal(fromText({ transcript: transcript("whisper-large") }), false);
assert.deepEqual(
  soundOf({ audio_file: "a.txt", transcript: transcript("text:timed") }),
  { audio: false, times: true },
);

console.log("sound: ok");
