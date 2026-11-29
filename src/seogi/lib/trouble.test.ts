// bun src/seogi/lib/trouble.test.ts

import assert from "node:assert/strict";
import ko from "../i18n/ko";
import { TROUBLE_CODES, troubleOf, troubleText } from "./trouble";

// The code the backend puts in its error, wherever it sits.
assert.deepEqual(troubleOf("[seogi:no_way] nothing could answer"), {
  code: "no_way",
});
assert.deepEqual(troubleOf("[seogi:busy] it is being worked on right now"), {
  code: "busy",
});
assert.deepEqual(
  troubleOf("could not save: [seogi:changed] who said what has changed"),
  { code: "changed" },
);

// A code the screen does not know is not shown as one.
assert.deepEqual(troubleOf("[seogi:something_new] words"), { code: null });

// Words in Korean are kept; English is not shown.
assert.deepEqual(troubleOf("폴더를 열 수 없어요"), {
  code: null,
  korean: "폴더를 열 수 없어요",
});
assert.deepEqual(troubleOf("Ollama is not running at http://localhost:11434"), {
  code: null,
});
assert.deepEqual(troubleOf(""), { code: null });

// English that only carries a Korean name (a meeting folder under 서기) is
// still English: it is not shown.
const store =
  "could not write /Users/a/Documents/서기/2026-11-29 주간 회의/meeting.json: Permission denied (os error 13)";
assert.deepEqual(troubleOf(store), { code: null });
assert.deepEqual(troubleText(store), { key: "refused.unknown", values: {} });
assert.deepEqual(troubleOf("주간 회의: not found"), { code: null });

// The busy code and Ollama's English each get their own sentence.
assert.deepEqual(
  troubleText("[seogi:busy] 서기/주간 회의 is being worked on"),
  {
    key: "refused.busy",
    values: {},
  },
);
assert.deepEqual(
  troubleText("Ollama is not running at http://localhost:11434"),
  { key: "refused.unknown", values: {} },
);

// Every code has its sentence, and English becomes the plain one.
for (const code of TROUBLE_CODES) assert.ok(ko.refused[code], code);
assert.deepEqual(troubleText("[seogi:no_way] x"), {
  key: "refused.no_way",
  values: {},
});
assert.deepEqual(troubleText("Claude Code is not installed"), {
  key: "refused.unknown",
  values: {},
});
assert.deepEqual(troubleText("폴더가 없습니다"), {
  key: "refused.korean",
  values: { reason: "폴더가 없습니다" },
});

console.log("trouble: ok");
