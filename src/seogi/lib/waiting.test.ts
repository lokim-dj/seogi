// bun src/seogi/lib/waiting.test.ts

import assert from "node:assert/strict";
import { minutesStopped } from "./waiting";

// Minutes still being tried again: the meeting waits for them.
assert.equal(minutesStopped({ status: "transcribed", error: "" }), false);
assert.equal(
  minutesStopped({ status: "transcribed", error: "summary_model" }),
  false,
);
assert.equal(
  minutesStopped({ status: "transcribed", error: "summary_limit" }),
  false,
);
assert.equal(
  minutesStopped({ status: "transcribed", error: "summary_unavailable" }),
  false,
);

// Tried many times and stopped (#140): nothing happens until the user asks.
assert.equal(
  minutesStopped({ status: "transcribed", error: "summary_stopped" }),
  true,
);
assert.equal(
  minutesStopped({ status: "done", error: "summary_stopped" }),
  false,
);

console.log("waiting: ok");
