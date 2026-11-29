// bun src/seogi/lib/waiting.test.ts

import assert from "node:assert/strict";
import { minutesStopped, troubleWord } from "./waiting";

// Minutes still being tried again: the meeting waits for them.
assert.equal(
  minutesStopped({ status: "transcribed", error: "", retry_at_ms: 0 }),
  false,
);
for (const error of ["summary_model", "summary_limit", "summary_unavailable"]) {
  assert.equal(
    minutesStopped({ status: "transcribed", error, retry_at_ms: 5_000 }),
    false,
  );
}

// Tried many times and stopped (#140): the cause is kept and nothing waits
// for another try, the state the queue writes (app/queue.rs).
for (const error of [
  "summary_model",
  "summary_model_refused",
  "summary_limit",
]) {
  assert.equal(
    minutesStopped({ status: "transcribed", error, retry_at_ms: 0 }),
    true,
  );
}
assert.equal(
  minutesStopped({ status: "transcribed", error: "summary_model" }),
  true,
);
assert.equal(
  minutesStopped({ status: "done", error: "summary_model", retry_at_ms: 0 }),
  false,
);
assert.equal(
  minutesStopped({ status: "failed", error: "cannot_decode", retry_at_ms: 0 }),
  false,
);

// Why, in words: a limit that is still waited out says it lifts; one that
// stopped (a paid key's) does not promise to write them on its own.
assert.equal(
  troubleWord({
    status: "transcribed",
    error: "summary_limit",
    retry_at_ms: 5_000,
  }),
  "summary_limit",
);
assert.equal(
  troubleWord({
    status: "transcribed",
    error: "summary_limit",
    retry_at_ms: 0,
  }),
  "summary_limit_stopped",
);
assert.equal(
  troubleWord({
    status: "transcribed",
    error: "summary_model_refused",
    retry_at_ms: 0,
  }),
  "summary_model_refused",
);
assert.equal(
  troubleWord({ status: "transcribed", error: "", retry_at_ms: 0 }),
  "",
);

console.log("waiting: ok");
