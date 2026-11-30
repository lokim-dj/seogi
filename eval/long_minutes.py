#!/usr/bin/env python3
"""Times the minutes of a long made-up meeting, request by request (#227).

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
from minutes import STARTED_AT_MS  # noqa: E402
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


def long_meeting(minutes: int) -> dict:
    turns: list[tuple[str, str]] = []
    scripts = [script_lines("consult_3spk.txt"), script_lines("internal_4spk.txt")]
    segments = []
    ids: dict[str, int] = {}
    at = 1_000
    round_no = 0
    while at < minutes * 60_000:
        for speaker, text in scripts[round_no % 2]:
            said = vary(text, round_no)
            ids.setdefault(speaker, len(ids) + 1)
            length = max(2_000, len(said) * 180)
            segments.append({"start_ms": at, "end_ms": at + length, "speaker": ids[speaker],
                             "text": said, "confidence": 0.9, "unsure": False, "overlap": False})
            turns.append((speaker, said))
            at += length + 600
        round_no += 1
    transcript = {"language": "ko", "model": "script", "segments": segments,
                  "speakers": [{"id": i, "name": f"화자 {i}"} for i in ids.values()], "corrections": []}
    return {
        "id": "eval-long", "title": "", "title_is_auto": True, "started_at_ms": STARTED_AT_MS,
        "time_source": "recorder", "duration_ms": at, "origin": "imported", "audio_file": "long.wav",
        "status": "transcribed", "template_id": "", "people": [], "customer": "", "place": "",
        "transcript": transcript,
    }


def fake_codex_dir(work: Path) -> Path:
    bin_dir = work / "bin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    wrapper = bin_dir / "codex"
    wrapper.write_text(f'#!/bin/sh\nexec "{sys.executable}" "{HERE / "fake_codex.py"}" "$@"\n')
    wrapper.chmod(0o755)
    return bin_dir


def report(work: Path, stderr: str, wall: float) -> dict:
    calls = []
    log = work / "calls.jsonl"
    if log.exists():
        calls = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines() if line]
    kinds: dict[str, int] = {}
    for call in calls:
        kinds[call["kind"]] = kinds.get(call["kind"], 0) + 1
    draft = re.findall(r"draft in ([\d.]+)s", stderr)
    final = re.findall(r"minutes in ([\d.]+)s", stderr)
    extracted = re.findall(r"Extracted (\d+) items from (\d+) windows", stderr)
    cut = len(re.findall(r"took far longer than usual", stderr))
    secs = [call["secs"] for call in calls]
    minutes = {}
    if (work / "out" / "minutes.json").exists():
        minutes = json.loads((work / "out" / "minutes.json").read_text(encoding="utf-8"))["minutes"]
    entries = [e for s in minutes.get("sections", []) for e in s.get("entries", [])]
    return {
        "calls": len(calls),
        "by_kind": kinds,
        "most_at_once": max((c["together"] for c in calls), default=0),
        "median_s": round(statistics.median(secs), 1) if secs else 0,
        "slowest_s": round(max(secs), 1) if secs else 0,
        "cut_and_resent": cut,
        "windows": int(extracted[-1][1]) if extracted else 0,
        "candidates": int(extracted[-1][0]) if extracted else 0,
        "draft_s": float(draft[-1]) if draft else None,
        "final_s": float(final[-1]) if final else None,
        "wall_s": round(wall, 1),
        "entries": len(entries),
        "to_check": sum(1 for e in entries if e.get("reasons")),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--minutes", type=int, default=170, help="length of the meeting")
    parser.add_argument("--llm", default="codex", help="codex (the fake) or a real provider spec")
    parser.add_argument("--scale", type=float, default=1.0,
                        help="multiplies the fake's sleeps (0 for none; times then mean nothing)")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--label", default="")
    args = parser.parse_args()

    stamp = time.strftime("%Y%m%d-%H%M%S")
    work = HERE / "results" / f"long-{stamp}{'-' + args.label if args.label else ''}"
    (work / "out").mkdir(parents=True, exist_ok=True)
    meeting = long_meeting(args.minutes)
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
    result = report(work, done.stderr, wall)
    (work / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(result, ensure_ascii=False, indent=2))
    print(f"saved {work.relative_to(HERE.parent)}")


if __name__ == "__main__":
    main()
