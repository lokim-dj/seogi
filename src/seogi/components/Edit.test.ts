// Run with: bun src/seogi/components/Edit.test.ts

import assert from "node:assert/strict";
import type { Meeting } from "@/bindings";

// The screens' texts read the browser's language when they are loaded, then
// ask the backend for the app's; it is not there, which is logged.
Object.defineProperty(navigator, "language", { value: "ko-KR" });
const { lostBy } = await import("./Edit");

const meeting = {
  minutes: [
    {
      sections: [
        {
          entries: [
            { done: true, original: null, added: false },
            { done: true, original: "as written", added: false },
            { done: false, original: null, added: false },
          ],
        },
      ],
    },
  ],
  transcript: { segments: [] },
} as unknown as Meeting;

// Transcribing again takes every tick; writing the minutes again keeps them.
assert.equal(lostBy(meeting, "speech").done, 2);
assert.equal(lostBy(meeting, "minutes").done, 0);
assert.equal(lostBy(meeting, "speech").changed, 1);

console.log("edit: ok");
