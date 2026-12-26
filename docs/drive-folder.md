# The shared Drive folder

The phone and the computer share one folder in the user's Google Drive. Both
reach it with the `drive.file` scope only, so each sees just what a Seogi app
made (issue #67).

## Finding it

The folder is found by its marker, never by its name: `appProperties`
`seogi=recordings-root`, a folder, not in the trash; the oldest one when there
are several. Its name is `서기`. A folder still named `서기 폰 녹음` (its name
while only the phone wrote to it) is renamed to `서기` by the computer; a name the user chose is
left alone.

Both devices follow this rule, and neither trusts a folder it saved (issue
#123):

- The phone asks Drive for the oldest marked folder every time it looks at
  the meetings (each time the app is opened) and once in each upload run. It
  uses the folder it saved only when Drive cannot answer (offline).
- When the phone finds more than one marked folder, it moves the phone
  recordings and their JSON lying loose in a newer one into the oldest:
  every file carrying `seogi_rec` (so a second phone's too, which the
  computer would otherwise never see) and the older uploads it knows by id. The files are
  the same Drive files (same id), moved, never copied; nothing is deleted.
  A file the oldest folder already holds (same name, same recording) stays
  where it is, so nothing is doubled. Recordings not uploaded yet go to the
  oldest. The newer folder, and the meeting folders in it, are left in place,
  neither deleted nor trashed.
- A recording whose JSON was left in a marked folder that went to the trash
  starts its upload over in the oldest folder, so the computer gets both
  the recording and its JSON.
- When the computer finds more than one marked folder, it writes one line in
  its log, once a run. It shows no dialog.

## When a computer last looked

Each time a computer's Seogi has looked at the folder (every five minutes
while it runs and Google is connected), it writes when on the folder
itself, at most once every 15 minutes: the `appProperties` entry
`seogi_computer_seen`, the time in milliseconds since 1970 as decimal
digits (`"1795741200000"`). Beside it, `seogi_computer_awake_since` in the
same form says since when that computer has been looking without a gap of
more than half an hour (asleep or off in between starts it again). The 15
minutes are counted by the wall clock, so a computer woken after a night
writes at its first look. Nothing else is written for it: no file, and
the folder's marker, name and contents stay as they are. With more than one
computer, the latest look stands.

The phone reads it from the shared folder each time it looks at the
meetings, and keeps the last value it read. A recording uploaded but without
minutes yet says "컴퓨터 기다림", and the phone says whether a computer
looked in the last 30 minutes (on), longer ago (off or asleep), or, with no
`seogi_computer_seen` and no meeting from a computer in the folder, that no
computer's Seogi is connected to this account yet, with a guide (issue #232).
A recording the computer kept looking past for more than a day after the
first look the phone read since its upload (the computer marks the start of
a look, which takes the recording in), and for more than a day since it
last woke, without writing minutes, no longer waits: "회의록은 컴퓨터
서기에서 확인해 주세요". The phone still reads the meetings again while it is
open, so minutes that come after all show up. When the phone's own last
read failed, an old mark says only when the computer last looked, not that
it sleeps. Signing in to another account forgets what was read of the last
one's computer. A computer from before this has no entry; its
meetings still tell the phone that one is connected.

## What is in it

```
서기/
  2026-11-26 1842 주간 회의.m4a     a phone recording not brought in yet
  2026-11-26 1842 주간 회의.json    its JSON (written by the phone)
  2026-11-27 1000 견적 회의/        one folder per meeting with minutes
    녹음.wav                        the original recording, as it is
    전사.txt                        the transcript, as transcribed
    회의록.md                        the minutes document
    회의.json                       what the apps read (below)
```

- A phone recording's JSON may have `silences_ms`, a list of `[start, end]`
  in milliseconds into the recording: where Android silenced the microphone (a
  call, another app, or switched off), so the file holds silence there. Left out when there
  are none; the computer does not use it yet and ignores it.
- A meeting's folder is named like the meeting's folder on the computer and
  carries the marker `appProperties` `seogi_meeting=<meeting id>`. It is
  renamed when the computer's folder is.
- For a meeting recorded on the phone, the phone's recording and its JSON are
  moved (the same Drive files, not copies) into the meeting's folder once its
  minutes are ready. No recording is uploaded for it.
- For a meeting recorded on the computer, the original recording is uploaded
  as it is when "녹음 파일도 올리기" is on and the account has at least 1 GB
  left beside it; otherwise the text goes up without it and the recording
  follows when there is room.
- Only the computer writes `전사.txt`, `회의록.md` and `회의.json`. Changes made
  on either side go to `고친것-컴퓨터.json` and `고친것-폰.json`, one file per
  device, each written only by its own device (below).
- "드라이브에서 빼기" moves a meeting's folder to Drive's trash. Nothing is
  deleted for good.
- Deleting a meeting (decision 5 of #67) moves its folder to Drive's trash,
  with everything in it, and keeps the computer's copy. On the computer the
  meeting itself goes to the system's trash as before, and bringing it back
  puts it in Drive again. On the phone the folder goes to Drive's trash (and
  the phone's own recording of it is deleted); the computer finds the folder
  in the trash (one search for all meetings, or when it next goes to update
  it) and takes the meeting out of Drive as "드라이브에서 빼기" does, so it is
  not put back. "드라이브에 다시 올리기" (or undoing the delete on the computer)
  takes the same folder out of Drive's trash, with the recording still in it,
  so nothing goes up twice; a folder deleted for good is made again.

## How the phone reads it

The phone lists the folders in `서기` that carry `seogi_meeting`, then the
files in them (one search for many folders). A folder without `회의.json` is
not ready yet and is left out. Each `회의.json` is read when it is new or its
Drive `version` changed, and kept on the phone, so the minutes open without a
network. A meeting whose folder went to the trash leaves the phone's list.

- The recording is the file `audio.file` names (else the only file that is
  not `.json`, `.txt` or `.md`). It is downloaded only when the user presses
  play, into the app's cache; a download cut off goes on from where it
  stopped. The file in Drive is only read.
- A meeting recorded on the phone is matched with the phone's own recording
  by `appProperties seogi_rec` on the moved files (by the file name for files
  uploaded before that was written), and shows as one line; it plays the
  phone's own copy, nothing is downloaded.

## Changes made on either side

A task ticked, a line fixed or a speaker named can be changed on the computer
and on the phone. Each device keeps its latest change of each thing, with the
time it was made, in its own file in the meeting's folder:

```json
{
  "format": 1,
  "device": "phone",
  "meeting": "20261127-100000-1a2b",
  "edits": [
    { "key": "done:3f9a0c12b7de", "value": true, "at_ms": 1795741800000 },
    {
      "key": "line:61000",
      "value": "견적서는 금요일까지",
      "at_ms": 1795741900000
    },
    { "key": "speaker:1", "value": "가", "at_ms": 1795742000000 }
  ]
}
```

- Keys: `done:<task id>` (`true`/`false`), `line:<start_ms>` (the line as the
  user reads it), `speaker:<id>` (the speaker's name).
- For each key changed on either side, the later change stands; at the very
  same `at_ms`, the computer's. Both sides decide it the same way.
- When a meeting is transcribed or its minutes written again, the changes so
  far were for what was replaced: the computer sets them aside and writes the
  moment in `회의.json` as `edits_since`; both sides leave changes made before
  it alone.
- A folder may hold more than one `고친것-폰.json` (two phones, or a reply
  lost while one was made): the computer reads them as one, the latest change
  of each key, and the phone writes to the one there before making one.
- The change that did not stand, when it says something else, is shown on
  both sides as a faint line under "다르게 고친 것"; pressing it takes that
  change instead, as made now. Nothing is dropped without a trace.
- The computer reads every `고친것-폰.json` with one search, when its Drive
  `version` changed, makes the phone's standing changes to the meeting (a line
  keeps the words heard beside the user's; the recording is never touched)
  and puts `회의.json` and `회의록.md` up again. The phone reads
  `고친것-컴퓨터.json` with the meeting's other files and shows the minutes
  with every standing change, also before `회의.json` has them.

## `회의.json`

Written last, so a phone may take the meeting as ready once it is there.
Fields are only ever added; `format` changes only if one changes meaning.

```json
{
  "format": 1,
  "app": "seogi-desktop",
  "app_version": "0.1.18",
  "id": "20261127-100000-1a2b",
  "title": "견적 회의",
  "started_at": "2026-11-27T10:00:00+09:00",
  "started_at_ms": 1795741200000,
  "duration_ms": 3540000,
  "origin": "recorded",
  "audio": { "file": "녹음.wav", "sha256": "…", "in_folder": true },
  "kind": "회의",
  "summary": "한 줄 요약",
  "tasks": [
    {
      "id": "3f9a0c12b7de",
      "text": "견적서 보내기",
      "owner": "가",
      "due": "금요일",
      "done": false,
      "needs_check": false,
      "added": false,
      "sources": [{ "ms": 61000, "quote": "견적서는 금요일까지" }]
    }
  ],
  "story": [{ "title": "…", "text": "…", "sources": [] }],
  "sections": [
    { "key": "actions", "title": "할 일", "kind": "tasks", "entries": [] }
  ],
  "marks_ms": [120000],
  "edits_since": 0,
  "speakers": [{ "id": 1, "name": "화자 1" }],
  "lines": [{ "start_ms": 0, "end_ms": 4200, "speaker": 1, "text": "…" }]
}
```

- `origin`: `recorded`, `imported`, `watched` or `phone`.
- `audio.in_folder`: whether the recording is in the meeting's folder.
- `tasks`: every entry of the task sections, in order; `sections` holds every
  section (`kind`: `tasks`, `items`, `quotes`) with its entries.
- Every entry's `id` stays the same for as long as the entry lives, whatever
  is changed in it. Meetings written before ids existed get them when first
  uploaded.
- `needs_check`: the checks doubt the entry and nobody has settled it. It is
  settled on the computer only ("맞아요" or "고치기" under "확인 필요"), which
  puts `회의.json` up again with `false`. Like a task's words changed there, it
  is not one of the changes kept by key in `고친것-컴퓨터.json`, so nothing made
  on the phone can conflict with it.
- Times (`ms`, `start_ms`, `marks_ms`) are milliseconds into the recording.
- `lines` are the transcript as the user reads it (with their fixes). A line
  may also have `polished`: its words tidied for reading (spacing,
  punctuation, fillers), when the user turned "받아쓴 글 다듬기" on. `text`
  stays the words as said; a line the user fixed has no `polished`. Older
  files have none, and an app that does not know it reads `text`.
