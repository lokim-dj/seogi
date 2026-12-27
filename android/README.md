# Seogi for Android

The phone app: it records a meeting and uploads the recording to the user's own
Google Drive, into a folder `서기` (once `서기 폰 녹음`) that the app makes. The
computer's Seogi watches that folder, writes the minutes and puts each meeting
back in it, its own recordings' too; the phone lists them and opens the
minutes, tasks first, and downloads a recording only when it is played
([`docs/drive-folder.md`](../docs/drive-folder.md)). It also types by voice
into other apps (말로 입력, a floating microphone key; see below). Design:
[`docs/specs/2026-11-24-galaxy-app-design.md`](../docs/specs/2026-11-24-galaxy-app-design.md).

The phone writes no transcript and no minutes: without Seogi running on a
computer, a recording stays "컴퓨터 기다림". The first run says so before
anything is asked; the recording screen, the screen right after stopping and
the meeting lists say it in one quiet line whenever a recording here has no
minutes yet, and the line opens a guide (why a computer, getting Seogi for
it, keeping it on). Under it the phone says whether the computer's Seogi is
on (it looked at the folder in the last 30 minutes), looks off or asleep, or
was never connected to this account (issue #232).

Kotlin and Jetpack Compose, minimum Android 13 (API 33), target API 35.

## Build

JDK 17 and the Android SDK (platform 35, build-tools 35.0.0), NDK
29.0.14206865 and CMake 3.31.6 (Gradle installs the last two when they are
missing; `sdkmanager "ndk;29.0.14206865" "cmake;3.31.6"` does it ahead). The
native build downloads the transcribe.cpp 0.4.2 source tarball from GitHub and
checks its SHA-256; to build offline, point `seogi.transcribeTarball` in
`local.properties` (or `SEOGI_TRANSCRIBE_TARBALL`) at a local copy of the same
file.

```bash
cd android
./gradlew testDebugUnitTest      # unit tests
./gradlew assembleDebug          # app/build/outputs/apk/debug/app-debug.apk
./gradlew bundleRelease          # app/build/outputs/bundle/release/app-release.aab
                                 # and wear/build/outputs/bundle/release/wear-release.aab
```

## Values that stay off the repository

Put them in `android/local.properties` (gitignored) or the matching
environment variables. Without them the debug build still works; Drive
sign-in needs the OAuth client below.

| Key                          | Environment variable          | What it is                                                                               |
| ---------------------------- | ----------------------------- | ---------------------------------------------------------------------------------------- |
| `seogi.signing.storeFile`    | `SEOGI_SIGNING_STORE_FILE`    | The upload keystore (kept outside the repository)                                        |
| `seogi.signing.passwordFile` | `SEOGI_SIGNING_PASSWORD_FILE` | A file holding its password (or `seogi.signing.storePassword`)                           |
| `seogi.signing.keyAlias`     | `SEOGI_SIGNING_KEY_ALIAS`     | The key's alias (default `upload`)                                                       |
| `seogi.googleWebClientId`    | `SEOGI_GOOGLE_WEB_CLIENT_ID`  | Optional: a Web OAuth client ID, to show Google's account picker before asking for Drive |

Google sign-in for Drive needs an **Android OAuth client** in the Google Cloud
project, with the package name `io.github.lokimdj.seogi` and the SHA-1 of each
certificate that signs the app: the debug keystore for local builds, the upload
key, and the Play app signing key for builds installed from the Play Store. The
app asks for one scope, `drive.file` (only the files the app made); no client
secret is in the app.

## How recording stays safe

- A microphone foreground service records AAC (mono, 48 kHz, 64 kbps) as an
  ADTS stream in the app's own storage, so a crash or a kill keeps everything
  up to the last frame. The next start finishes such a recording and marks it
  "되살림".
- When a call or another app takes the microphone, or the user switches it off
  in the quick settings, Android gives Seogi silence without an error and does
  not say which it was, so neither do we. Seogi hears about it from its own recorder's
  `AudioRecordingCallback` (`isClientSilenced`), keeps recording, says so on
  the screen and in the notification at once, nudges once, and clears it when
  the sound returns. Where there was no sound is kept with the recording
  (`silences_ms` in its JSON), and its line in the lists says how long.
- On stop, the same AAC frames are moved, not re-encoded, straight into an
  `.m4a` in `Recordings/서기/` (MediaStore). A recording starts only with
  200 MB free and stops (saving what it has) when room runs short. If that fails, the ADTS stream itself is
  kept as `.aac`. The app never changes or deletes that file afterwards.
- Uploads run in one WorkManager queue with Drive's resumable upload, 8 MB at a
  time; an interrupted upload continues from the last piece. One that did not
  reach Google waits longer each time, but goes at once when Seogi is opened
  or the network changes while it is open. One whose file could not be opened
  ("폰에 없음") is looked for again when Seogi is opened. A small JSON with
  the start time, length, important marks, calendar title, phone and SHA-256
  goes next to each recording.

## The watch (Wear OS)

`wear/` is a small watch app (issue #270): a red key on its screen and on a
tile starts and stops a recording made with the watch's own microphone. The
phone cannot be the recorder here: Android does not let an app in the
background (a phone in a pocket) start its microphone because a watch asked.

- The watch records AAC (mono, 16 kHz, 32 kbps, about 14 MB an hour) as an
  ADTS stream in its own storage, in a microphone foreground service with an
  ongoing-activity mark on the watch face. The tile opens the screen and the
  recording starts there, since a microphone may only start with the app in
  front.
- When Android silences the microphone the same way, the watch goes on
  recording, says so in red, and buzzes once; after stopping, its screen says
  how long there was no sound. The phone is not told: the channel's path has
  no room for it.
- When it stops, the watch opens a Data Layer channel to the phone that
  declares the `seogi_phone` capability and writes the whole stream. The phone
  (`app/.../watch/`) writes it beside its recording folder, moves it in only
  when every byte arrived, and saves it like one of its own: same file,
  calendar title of that time, upload. It then answers, and only then does the
  watch delete its copy, and the phone notes it as received, so one the user
  deleted does not come back if the watch sends it again. A transfer
  is given up only when nothing moved for two minutes. A run that starts (or
  is still going) while the watch app is on the screen becomes a foreground
  service of the kind `connectedDevice`, since a long meeting takes longer over
  Bluetooth than the ten minutes a job gets, and it goes on until everything
  waiting is sent; one started in the background is an ordinary job and sends
  one recording. When Android ends such a job for taking too
  long, that recording is left out of background runs, which would only begin
  it from nothing again; the watch's screen says "앱을 열어 두면 폰으로 보내요",
  one quiet notification says so once (`LeftNotice.kt`), and once more after
  the watch restarted, and opening the app starts a run that takes it. A recording that did not get
  through goes behind the others, which are sent without a pause; only when all
  of them failed, or the phone is out of reach, is there one, a minute longer
  each time up to an hour (`SendRun.kt`). The phone coming back in reach or the
  watch's screen opening starts afresh. The Play listing has to declare the foreground service
  kind.
- The phone offers the watch app (`WatchInstall.kt`, issue #278): when it is
  opened at rest on the home and a connected watch does not declare
  `seogi_watch`, it asks once for that watch, and a tap opens Seogi's Play page
  on the watch, where the user presses install. Settings keeps a line for it
  while such a watch is connected. Watch builds before 100002 do not declare
  the capability, so they are offered the update the same way.
- The two apps share the application id and must be signed with the same key,
  or Google Play services will not connect them: a debug watch build talks
  only to a debug phone build, and the Play builds to each other. The watch's
  version code is its own (100001 and up) in the same Play listing.

## Deleting

- Only the user deletes, and only after a question: "버리기" while recording
  (nothing is saved), or a long press on a recording in the lists.
- A confirmed delete waits eight seconds for "되돌리기" (undo); until then
  nothing happens to the file, the list or Drive. Leaving the app ends the
  wait; turning the phone or the screen going off does not.
- With "드라이브에 올린 것도 휴지통으로" (on by default) the recording and its
  JSON go to the Drive trash with `files.update trashed=true`, never a permanent
  delete. An upload still under way is stopped, and either trashed (if it had
  just finished) or given up. Every file in the folder that belongs to the
  recording goes, found by name and by the recording id each upload carries
  (`appProperties seogi_rec`), so a copy the list lost track of is not left
  behind. A file uploaded with another account is left alone and the user is
  told.
- A sidecar JSON is made once: a retry first looks for the one an earlier try
  made (its answer lost, or the list forgot its id) and updates it.

## Sending a meeting's summary

"보내기" on a meeting with minutes (issue #240) opens Android's share sheet
with one of two things:

- **한 장 요약 그림**: the computer's 4:5 chat picture (1080×1350), drawn on
  the phone (`data/Card.kt` takes what the computer's `src/seogi/lib/card.ts`
  takes; `ui/CardPicture.kt` draws it). It is drawn from the minutes as they
  stand with every change made on either side, so it is never older than
  them; a picture drawn before a change is not sent, and while it is drawn
  again (or when it cannot be) only the text can be chosen. The computer's
  `한 장 요약.png` is not taken from Drive. The picture goes through the app's
  FileProvider from `cache/share/`, never as a `file://` address.
- **요약 글**: the title, the day, the one-line summary, the tasks by group,
  the decisions and what is still open, without times or quotes
  (`data/Summary.kt`). It needs no network.

## 말로 입력 (dictation)

A round microphone key floats over other apps. Hold it and speak, or tap to
start and tap to stop; the words go into the field that has the cursor.

- Turned on in 설정 › 말로 입력, one step a screen: microphone and
  notifications, "다른 앱 위에 표시", the accessibility service, the model.
- Speech becomes text on the phone: Qwen3-ASR 0.6B Q8_0 (~850 MB, Apache 2.0)
  through transcribe.cpp 0.4.2 on the CPU (arm64 with dot product and int8
  matrix instructions; the app checks the CPU first). The model is never in
  the APK: it is downloaded after the user asks, continuing where it stopped,
  and named only after its SHA-256 matches the desktop catalog's. Loaded on
  the first use, let go after three minutes without speaking.
- The sound stays in memory, is never written or sent, and is dropped once it
  has become text. Long speech is cut into pieces of at most 25 s at quiet
  moments; listening stops on its own after two minutes.
- Spoken numbers before a unit are written as digits by the computer's rules
  ("세 시 반" → "3시 반", "이십 프로 할인" → "20% 할인"; "세 번째" and
  "아이폰 십오 프로" stay). `dictation/Numbers.kt` is a port of the desktop's
  `src-tauri/src/seogi/numbers.rs`, and both are tested against the same
  sentences in `src-tauri/src/seogi/numbers.cases.json`, so a rule changed on
  one side fails the other side's test. Punctuation is kept; nothing else
  tidies the text.
- Text goes in through an accessibility service (`InsertService`), which only
  looks for the focused field when there is text to put in. Without it, or
  when no field has the cursor, the text is copied and a toast says
  "복사했어요, 붙여 넣으세요". Google Play asks apps that use an accessibility
  service for something other than helping people with disabilities for a
  declaration; the in-app screen is the disclosure and consent it requires.
- The key and the accessibility service run in their own process
  (`:dictation`), so a crash or a kill there never stops a meeting being
  recorded. The speech engine (native, about 1.4 GB) runs in a third process
  (`:engine`, `EngineService`), so its crash or a kill for memory leaves the
  accessibility service connected: Android stops restarting the services of a
  process that crashes twice within two minutes, and an accessibility service
  stopped that way stays "not working" until the user switches it off and on
  (issue #98). While a meeting is recorded the key does not listen.
- When accessibility is on in the settings but Android has it unbound for 30 s,
  or it was on and is gone from the settings (stopping the app by force does
  that), the key's notification, a notification of its own when the key is not
  running, and the top of the app say "접근성이 끊겼어요"; one tap opens
  Seogi's accessibility switch. Switching it off is told at once; a check every
  15 minutes (and once more 30 s later) covers the key's whole process being
  gone. After a force stop Android runs none of Seogi's checks until Seogi is
  opened, so the notice shows then, at the top of the app. The dictation screen lists the last drops (time,
  what was seen, Android's reason for a process that ended; nothing said or
  written).
- No notification while the key waits, when accessibility is on: the
  accessibility service holds the key's service bound (Android keeps an
  accessibility service running) and shows the key as its own overlay
  (`TYPE_ACCESSIBILITY_OVERLAY`; that sits above the keyboard and the lock
  screen, so the key keeps above the keyboard's top edge and never shows on
  the lock screen). Only while the microphone is open is it a
  microphone foreground service, started from the key the user is touching:
  Android lets an app with a window on screen start one from behind another
  app. That notification has no buttons, so Android holds it back for ten
  seconds and a short sentence shows only the microphone dot. Without
  accessibility nothing else keeps the key, so it stays a foreground service
  with its notification (Android raises a lowest-importance channel to low for
  a foreground service, so hiding it that way does not work).
