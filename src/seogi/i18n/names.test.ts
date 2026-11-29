// bun src/seogi/i18n/names.test.ts
//
// Attendee names go to the AI chosen to write the minutes (ADR 0002,
// decision 5). The text near the name fields must say so, and no text may
// promise that names stay on this computer.

import assert from "node:assert/strict";
import en from "./en";
import ko from "./ko";

const KO =
  "이름은 회의록을 쓸 때 고른 AI에 같이 보내요. ‘내 컴퓨터’를 고르면 밖으로 나가지 않아요.";
const EN =
  "Names are sent along to the AI you chose for the minutes. Choose 'This computer' and they never leave it.";

// The text under every attendee-name field (People.tsx, used by the
// recording screen and the minutes) says where the names go.
assert.ok(ko.people.typeHint.includes(KO), ko.people.typeHint);
assert.ok(en.people.typeHint.includes(EN), en.people.typeHint);

const all = (value: unknown): string[] =>
  typeof value === "string"
    ? [value]
    : value && typeof value === "object"
      ? Object.values(value).flatMap(all)
      : [];

for (const text of all(ko)) {
  assert.ok(
    !/이름은 이 컴퓨터에만/.test(text),
    `ko promises names stay on this computer: ${text}`,
  );
}
for (const text of all(en)) {
  assert.ok(
    !/Names stay on this computer/i.test(text),
    `en promises names stay on this computer: ${text}`,
  );
}

console.log("names text: ok");
