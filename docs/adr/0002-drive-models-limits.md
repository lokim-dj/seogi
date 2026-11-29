# Drive, local models, limits and names

Decided by: maintainer · 2026-11-29

Five decisions taken together, each "as written". They are kept in one file because the maintainer gave them together and they share their follow-up work. Each says what holds; the "Turned down" lines and the "지금 코드" lines are the agent's (checked against the code on that day), not the maintainer's words.

## 1. The upload record is kept per Google account

What was put in Drive (`drive-uploads.json`) is known per Google account. Signing in with another account does not take its Drive for one that already holds those meetings, and coming back to the first account does not send them again: each account's Drive is a different place, and a record shared between them either skips meetings the new account never got or loses what the old one has.

Turned down: clearing the record when the account changes. Going back to the first account would then send everything again into folders that are already there.

지금 코드: not yet. `Saved` in `src-tauri/src/seogi/upload.rs:139` is one record for whatever account is connected, so after a change of account `in_drive` (`upload.rs:467`) still says a meeting is in Drive and "지난 회의 올리기" (`backlog_of`, `upload.rs:1253`) skips it. The account's address is already known (`google.rs:120`) and can key the record. The phone's ledger needs nothing: it is keyed by the Drive file's id, which belongs to one account.

## 2. Only truly local models are listed under "내 컴퓨터"

"내 컴퓨터" means the text does not leave the computer. A model that answers from a server is not listed there, even when it is reached through a program or address on this computer (a local proxy, an Ollama model that runs in someone's cloud, an address that only looks local). The user picks "내 컴퓨터" because of that promise, and the fallbacks rest on it (a local choice is never left for another way).

지금 코드: not yet. `Provider::is_local` (`src-tauri/src/seogi/llm.rs:134`) looks for `localhost` or `127.0.0.1` anywhere in the address; `ollama_models` (`llm.rs:1124`) lists every model Ollama names, its cloud models too; the screen puts every Ollama provider under "내 컴퓨터" whatever its address (`modeOf` and the model list in `src/seogi/lib/summary.ts:7` and `:195`); dictation marks every Ollama model as free and local (`dictation.rs:1829`).

## 3. The phone connection uploads only the phone's meetings by default

With Google connected, a new install puts only the meetings recorded on the phone in Drive; "이 컴퓨터에서 녹음한 회의도 올리기" starts off. A user who already has Seogi keeps the value they have now, so nothing they relied on stops going up. Sending meetings recorded here to a cloud folder is the user's choice to make, not a default (principle 5).

지금 코드: not yet. `drive_upload_own` defaults to on (`src-tauri/src/seogi/config.rs:159`). Because missing keys take the default (`#[serde(default)]`, `config.rs:78`), changing it also needs a step that keeps it on for an existing `seogi.json` that has no such key, which is the value such a user has today.

## 4. A limit never moves the job to another company's model

When a plan or key hits a limit (usage limit, quota, rate limit), the minutes are written with the model on this computer if it is ready, otherwise they wait and are tried again later. They are not handed to another company's model: the user chose which company sees the text, and running out of a plan is not consent to send it elsewhere.

The same company's other way is not a way out either (maintainer, 2026-11-29, answering the question this ADR first left open): a subscription that hits its limit does not move to a paid key, not even the user's own key from the same company. The order on a limit is:

1. the way the user chose;
2. otherwise the model on this computer, if it is installed and running;
3. otherwise wait for the limit to reset and write again, with one notice: "구독 한도가 차서 ○시에 다시 써요".

지금 코드: not yet. `cannot_use` counts a limit as a reason to move on (`src-tauri/src/seogi/llm.rs:228`), and `Ways::to_try` (`llm.rs:340`) puts the other signed-in plan and other saved keys before the local model, so `write_minutes` (`src-tauri/src/seogi/app/queue.rs:568`) goes from a Claude plan to ChatGPT and so on. The waiting and trying again already exist (`queue.rs:253`).

## 5. Attendee names still go to the summary model, and the screen says so

The names typed as attendees are still given to the model that writes the minutes, because they put the right name on a task and in the story. The text under the attendee field says plainly that, when the chosen summary service is not on this computer, the names are sent to it.

Turned down: keeping names back from a model off the computer. The minutes would lose who does what, which is what they lead with.

지금 코드: the names are sent (`src-tauri/src/seogi/minutes/extract.rs:195` and `:358`); the text is not true yet. Under the fields while recording (`recording.contextHint`, `src/seogi/i18n/ko.ts:651`) and above them on the minutes (`context.lead`, `ko.ts:46`) it says only that they are used for transcription and minutes, not that they leave the computer with a non-local service; `en.ts` likewise.

## Left to do

1. Key `drive-uploads.json` by account (decision 1).
2. Decide "local" by where the answer comes from, not by the address's text, and keep cloud models out of "내 컴퓨터" in minutes and dictation (decision 2).
3. `drive_upload_own` off for new installs, on for an existing settings file without the key (decision 3).
4. On a limit, do not move to another way that is not on this computer (another company's model, or a paid key from the same company): the local model if ready, otherwise wait with one notice; other reasons to move on stay as they are (decision 4).
5. Rewrite the text under the attendee field, in `ko.ts` and `en.ts`, depending on whether the chosen service is local (decision 5).
