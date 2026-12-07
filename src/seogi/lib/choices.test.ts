// bun src/seogi/lib/choices.test.ts

import assert from "node:assert/strict";
import { choiceOf } from "./choices";

assert.deepEqual(choiceOf("객실 — 정함: 3번"), {
  area: "객실",
  decided: true,
  status: "정함: 3번",
});
assert.deepEqual(
  choiceOf(
    "1층 로비 — 미정: 상담 쪽이 예산을 보고 고르기로 함, 고객은 1번 선호",
  ),
  {
    area: "1층 로비",
    decided: false,
    status: "미정: 상담 쪽이 예산을 보고 고르기로 함, 고객은 1번 선호",
  },
);
// A row that does not read the usual way is never taken for decided.
assert.deepEqual(choiceOf("욕실은 2번이 좋겠다"), {
  area: "욕실은 2번이 좋겠다",
  decided: false,
  status: "",
});

console.log("choices: ok");
