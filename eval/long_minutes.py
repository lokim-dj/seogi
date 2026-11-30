#!/usr/bin/env python3
"""Times and scores the minutes of a long made-up meeting, request by request (#227).

    python3 eval/long_minutes.py                      # 170 minutes, fake codex
    python3 eval/long_minutes.py --minutes 120 --scale 0.1 --label after
    python3 eval/long_minutes.py --llm claude:sonnet  # a real model instead

The practice scripts (eval/synthetic/scripts) are said over and over, each
time about another room and with other numbers, until the meeting is as
long as asked; the transcript is as if every word was heard. Its minutes
are written with `seogi --seogi-minutes-from`, by default through
eval/fake_codex.py standing in for the `codex` command: answers by rule and
times modelled on a real log, so what is measured is how many requests the
minutes make, of which kind, how many at once, and when the draft and the
final minutes were ready. Real times come from a run with the real tool on
the maintainer's computer.

Each round of the meeting is a practice script whose tasks are known
(eval/synthetic/minutes/consult_3spk.txt and internal_4spk.txt), so the
minutes are scored by where in the meeting they are: for the first, the
middle and the last third, how many of the tasks said there were caught,
and how many entries state a number not said in their round (made up, or
taken from another round). Scored twice: the items as read, before the
finishing request (the last draft), and the minutes. The minutes keep at
most ten tasks, so on a meeting this repetitive their count is low by
design; the read items show what was missed where.

Results go to eval/results/, which is ignored.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from compare import likeness  # noqa: E402
from minutes import SCENES, STARTED_AT_MS, parse_scene  # noqa: E402
from run import find_binary  # noqa: E402

SCRIPTS = HERE / "synthetic" / "scripts"
ROOMS = ["거실", "주방", "안방", "욕실", "현관", "베란다", "작은방", "서재", "드레스룸", "다용도실",
         "아이방", "복도", "창고", "세탁실", "발코니", "손님방", "계단실", "옥상", "지하실", "공용부"]


def script_lines(name: str) -> list[tuple[str, str]]:
    lines = []
    for raw in (SCRIPTS / name).read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        speaker, _, text = line.partition(":")
        lines.append((speaker.strip(), text.strip()))
    return lines


def vary(text: str, round_no: int) -> str:
    """The same talk about another room, with other numbers."""
    shifted = re.sub(r"\d+", lambda m: str(int(m.group()) + round_no), text)
    return f"{ROOMS[round_no % len(ROOMS)]} 건은, {shifted}" if round_no else shifted


def expected_tasks(name: str) -> list[str]:
    """The tasks a practice script's scene says the minutes should list."""
    return [task["text"] for task in parse_scene(SCENES / name)["tasks"]]


# A line that gives a task or settles something, as eval/fake_codex.py
# reads them: left out of the rounds that are only talk.
PROMISE = re.compile(r"(하겠습니다|할게요|드릴게요|드리겠습니다|보내|까지|확인해|알아보|챙기|준비하"
                     r"|하기로|정했|결정|확정|그렇게 하죠|그걸로 하)")


def long_meeting(minutes: int, every: int = 4) -> tuple[dict, list[dict]]:
    """The meeting, and its rounds: where each starts and ends, its words
    and the tasks said in it. Only every `every`th round gives its tasks;
    in the others the lines that give one are left out, so the meeting has
    the few tasks an hour a real one has, not a consultation's worth every
    five minutes (which no read of an hour could list)."""
    scripts = [script_lines("consult_3spk.txt"), script_lines("internal_4spk.txt")]
    tasks = [expected_tasks("consult_3spk.txt"), expected_tasks("internal_4spk.txt")]
    segments = []
    rounds = []
    ids: dict[str, int] = {}
    at = 1_000
    round_no = 0
    while at < minutes * 60_000:
        start = at
        words = []
        tasked = round_no % every == 0
        for speaker, text in scripts[round_no % 2]:
            if not tasked and PROMISE.search(text):
                continue
            said = vary(text, round_no)
            ids.setdefault(speaker, len(ids) + 1)
            length = max(2_000, len(said) * 180)
            segments.append({"start_ms": at, "end_ms": at + length, "speaker": ids[speaker],
                             "text": said, "confidence": 0.9, "unsure": False, "overlap": False})
            words.append(said)
            at += length + 600
        rounds.append({"start_ms": start, "end_ms": at, "words": " ".join(words),
                       "tasks": tasks[round_no % 2] if tasked else []})
        round_no += 1
    transcript = {"language": "ko", "model": "script", "segments": segments,
                  "speakers": [{"id": i, "name": f"화자 {i}"} for i in ids.values()], "corrections": []}
    return {
        "id": "eval-long", "title": "", "title_is_auto": True, "started_at_ms": STARTED_AT_MS,
        "time_source": "recorder", "duration_ms": at, "origin": "imported", "audio_file": "long.wav",
        "status": "transcribed", "template_id": "", "people": [], "customer": "", "place": "",
        "transcript": transcript,
    }, rounds


def score_by_place(minutes: dict, rounds: list[dict], duration_ms: int) -> dict:
    """For the first, middle and last third of the meeting: the tasks said
    there, how many some entry caught (an entry resting on that round,
    worded alike), and the entries that state a number their round does
    not have."""
    entries = [e for s in minutes.get("sections", []) for e in s.get("entries", [])]
    thirds = {name: {"tasks": 0, "caught": 0, "entries": 0, "invented": 0}
              for name in ("first", "middle", "last")}

    def third(ms: int) -> str:
        return ("first", "middle", "last")[min(2, ms * 3 // max(1, duration_ms))]

    def round_of(ms: int) -> dict | None:
        return next((r for r in rounds if r["start_ms"] <= ms < r["end_ms"]), None)

    # An entry the minutes merged from several tellings rests on each of
    # them: it may catch one task in each round it rests on.
    used: set[tuple[int, int]] = set()
    for at_round, r in enumerate(rounds):
        place = thirds[third(r["start_ms"])]
        here = [at for at, e in enumerate(entries)
                if any(round_of(s["ms"]) is r for s in e.get("sources") or [])]
        for wanted in r["tasks"]:
            place["tasks"] += 1
            free = [at for at in here if (at, at_round) not in used]
            best = max(free, key=lambda at: likeness(wanted, entries[at]["text"]), default=None)
            if best is not None and likeness(wanted, entries[best]["text"]) >= 0.3:
                used.add((best, at_round))
                place["caught"] += 1
    for entry in entries:
        sources = entry.get("sources") or []
        if not sources:
            continue
        place = thirds[third(sources[0]["ms"])]
        place["entries"] += 1
        # Said in some round it rests on, numbers and all.
        numbers = re.findall(r"\d+", entry["text"].replace(",", ""))
        rests = [round_of(s["ms"]) for s in sources]
        said = any(r is not None and all(n in r["words"].replace(",", "") for n in numbers)
                   for r in rests)
        if not said:
            place["invented"] += 1
    for place in thirds.values():
        place["caught_share"] = round(place["caught"] / place["tasks"], 2) if place["tasks"] else None
    return thirds


def fake_codex_dir(work: Path) -> Path:
    bin_dir = work / "bin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    wrapper = bin_dir / "codex"
    wrapper.write_text(f'#!/bin/sh\nexec "{sys.executable}" "{HERE / "fake_codex.py"}" "$@"\n')
    wrapper.chmod(0o755)
    return bin_dir


def report(work: Path, stderr: str, wall: float, rounds: list[dict], duration_ms: int) -> dict:
    records = []
    log = work / "calls.jsonl"
    if log.exists():
        records = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines() if line]
    # A call logs as it starts (and, unless it was stopped, as it ends);
    # older fakes logged only the end.
    starts = [r for r in records if r.get("phase", "start") == "start"]
    ends = [r for r in records if r.get("phase", "end") == "end"]
    kinds: dict[str, int] = {}
    for call in starts:
        kinds[call["kind"]] = kinds.get(call["kind"], 0) + 1
    draft = re.findall(r"draft in ([\d.]+)s", stderr)
    final = re.findall(r"minutes in ([\d.]+)s", stderr)
    extracted = re.findall(r"(?:Extracted|Read) (\d+) items from (\d+) (?:windows|parts)", stderr)
    sent = re.findall(r"(\d+) sent \((\d+) characters out, (\d+) back", stderr)
    cut = len(re.findall(r"took far longer than usual", stderr))
    secs = [call["secs"] for call in ends]
    minutes, read = {}, {}
    if (work / "out" / "minutes.json").exists():
        minutes = json.loads((work / "out" / "minutes.json").read_text(encoding="utf-8"))["minutes"]
    if (work / "out" / "draft.json").exists():
        read = json.loads((work / "out" / "draft.json").read_text(encoding="utf-8"))["minutes"]
    entries = [e for s in minutes.get("sections", []) for e in s.get("entries", [])]
    return {
        "calls": int(sent[-1][0]) if sent else len(starts),
        "by_kind": kinds,
        "chars_sent": int(sent[-1][1]) if sent else sum(c["chars"] for c in starts),
        "chars_back": int(sent[-1][2]) if sent else None,
        "most_at_once": max((c["together"] for c in starts), default=0),
        "median_s": round(statistics.median(secs), 1) if secs else 0,
        "slowest_s": round(max(secs), 1) if secs else 0,
        "stalled": sum(1 for c in starts if c.get("stalled")),
        "cut_and_resent": cut,
        "parts_or_windows": int(extracted[-1][1]) if extracted else 0,
        "candidates": int(extracted[-1][0]) if extracted else 0,
        "draft_s": float(draft[0]) if draft else None,
        "final_s": float(final[-1]) if final else None,
        "wall_s": round(wall, 1),
        "entries": len(entries),
        "to_check": sum(1 for e in entries if e.get("reasons")),
        "unread_parts": sum(1 for p in minutes.get("parts", []) if p.get("state") == "unread"),
        "by_place_read": score_by_place(read, rounds, duration_ms) if read else None,
        "by_place_minutes": score_by_place(minutes, rounds, duration_ms) if minutes else None,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--minutes", type=int, default=170, help="length of the meeting")
    parser.add_argument("--llm", default="codex", help="codex (the fake) or a real provider spec")
    parser.add_argument("--scale", type=float, default=1.0,
                        help="multiplies the fake's sleeps (0 for none; times then mean nothing)")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--label", default="")
    parser.add_argument("--every", type=int, default=4,
                        help="tasks are given in every so many rounds (1: in every round)")
    args = parser.parse_args()

    stamp = time.strftime("%Y%m%d-%H%M%S")
    work = HERE / "results" / f"long-{stamp}{'-' + args.label if args.label else ''}"
    (work / "out").mkdir(parents=True, exist_ok=True)
    meeting, rounds = long_meeting(args.minutes, args.every)
    source = work / "meeting.json"
    source.write_text(json.dumps(meeting, ensure_ascii=False), encoding="utf-8")
    chars = sum(len(s["text"]) for s in meeting["transcript"]["segments"])
    print(f"meeting: {meeting['duration_ms'] / 60_000:.0f} min, "
          f"{len(meeting['transcript']['segments'])} lines, {chars} characters")

    env = {**os.environ, "SEOGI_DATA_DIR": str(work / "data"), "RUST_LOG": "info"}
    if args.llm == "codex":
        env["PATH"] = f"{fake_codex_dir(work)}{os.pathsep}{env.get('PATH', '')}"
        env["FAKE_CODEX_LOG"] = str(work / "calls.jsonl")
        env["FAKE_CODEX_STATE"] = str(work / "running")
        env["FAKE_CODEX_SCALE"] = str(args.scale)
    binary = args.binary or find_binary()
    started = time.time()
    done = subprocess.run([str(binary), "--seogi-minutes-from", str(source), "--seogi-out", str(work / "out"),
                           "--seogi-llm", args.llm], capture_output=True, text=True, env=env)
    wall = time.time() - started
    (work / "stderr.log").write_text(done.stderr, encoding="utf-8")
    if done.returncode != 0:
        print((done.stderr.strip().splitlines() or ["failed"])[-1])
    result = report(work, done.stderr, wall, rounds, meeting["duration_ms"])
    (work / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(result, ensure_ascii=False, indent=2))
    print(f"saved {work.relative_to(HERE.parent)}")


if __name__ == "__main__":
    main()
