// Run with: bun src/seogi/components/lostBy.test.ts

import assert from "node:assert/strict";
import type { Entry, Meeting } from "@/bindings";

// The screens' texts read the browser's language when they are loaded.
Object.defineProperty(navigator, "language", { value: "ko-KR" });
const { lostBy } = await import("./Edit");

const entry = (over: Partial<Entry>) =>
  ({
    text: "가",
    reasons: ["unsure_speech"],
    original: null,
    ...over,
  }) as Entry;
const meeting = {
  minutes: [
    {
      sections: [
        {
          entries: [
            entry({ settled: "가" }),
            // Put right while answering: one line changed, not two.
            entry({ settled: "나", original: "나" }),
            entry({ original: "다" }),
            entry({}),
          ],
        },
      ],
    },
  ],
  transcript: { segments: [] },
} as unknown as Meeting;

const speech = lostBy(meeting, "speech");
assert.equal(speech.changed, 2);
assert.equal(speech.settled, 1);
assert.equal(lostBy(meeting, "minutes").settled, 0);

console.log("lostBy: ok");
