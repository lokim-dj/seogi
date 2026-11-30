#!/usr/bin/env python3
"""A stand-in for OpenAI's `codex` command, to count and time the minutes'
requests without a sign-in.

    python3 eval/long_minutes.py            # puts this on PATH as `codex`

Seogi runs `codex exec … --output-schema S --output-last-message A -` with
the prompt on stdin. This answers by rule, never by understanding:

- a read (`items` with `lines`): every numbered line that sounds like a
  promise or a settled matter gives one item, naming the line, at most 30;
- the finishing request (`verdicts`): every item is supported, nothing is
  grouped, nothing found missing;
- a window of the old way (`lines`): the same rule, quoting the line;
- a check (`results` with `verdict`): every numbered claim is supported;
- anything else: the smallest answer the schema allows.

It sleeps like a busy service does: about 20 s plus a little per thousand
characters, and now and then much longer, more often when several requests
are running at once (what the maintainer's log showed, #227). The times
are a model of that log, not a measurement; real times come from a run with
the real tool. `FAKE_CODEX_SCALE` multiplies every sleep (0 for none).

With `--json` it prints events as Codex does, every few seconds while it
works; a request that stalls prints nothing after it started, as the
stalls in the log did, until its time is up.

Each call is added to `FAKE_CODEX_LOG` as JSON lines, one as it starts and
one as it ends (none for a call that was stopped): when it started, how
long it took, its kind, the prompt's size, how many ran at once, whether
it stalled.
"""

from __future__ import annotations

import fcntl
import json
import os
import random
import re
import sys
import time
from pathlib import Path

PROMISE = re.compile(r"(하겠습니다|할게요|드릴게요|드리겠습니다|보내|까지|확인해|알아보|챙기|준비하)")
SETTLED = re.compile(r"(하기로|정했|결정|확정|그렇게 하죠|그걸로 하)")


def arg(flag: str) -> str:
    args = sys.argv[1:]
    return args[args.index(flag) + 1] if flag in args else ""


def in_flight(state: Path) -> int:
    """Requests running now, this one included: one file per running
    request, named by its process, so a request that was killed (cut for
    being slow) stops counting."""
    state.mkdir(parents=True, exist_ok=True)
    (state / str(os.getpid())).touch()
    running = 0
    for mark in state.iterdir():
        try:
            os.kill(int(mark.name), 0)
            running += 1
        except (OSError, ValueError):
            mark.unlink(missing_ok=True)
    return running


def filler(schema: dict):
    kind = schema.get("type")
    if "enum" in schema:
        return schema["enum"][0]
    if kind == "object":
        return {key: filler(sub) for key, sub in schema.get("properties", {}).items()}
    if kind == "array":
        return []
    if kind == "string":
        return ""
    if kind in ("integer", "number"):
        return 0
    if kind == "boolean":
        return True
    return None


def sections(prompt: str) -> tuple[str, str]:
    """The task section's key and a decisions section's key, from the list
    the prompt gives ("- key (title), 할 일 갈래: …")."""
    task = decision = ""
    for key, rest in re.findall(r"^- (\w+) \([^)]*\)([^\n]*)", prompt, re.M):
        if "할 일 갈래" in rest and not task:
            task = key
        elif key in ("decisions", "decided") and not decision:
            decision = key
    return task, decision


def items_for(text: str, task: str, decision: str) -> list[tuple[str, dict]]:
    found = []
    for match in re.finditer(r"^(?:(\d+)\. )?\[(\d\d:\d\d:\d\d)\] [^:]+: (.+)$", text, re.M):
        number, clock, said = match.group(1), match.group(2), match.group(3).strip()
        section = task if PROMISE.search(said) else decision if SETTLED.search(said) else ""
        if not section:
            continue
        quote = said[:36]
        item = {"section": section, "text": said[:60], "owner": "", "due": "", "quote": quote}
        found.append((number or clock, item))
    return found


def answer(prompt: str, schema: dict) -> tuple[str, dict]:
    props = schema.get("properties", {})
    task, decision = sections(prompt)
    if "items" in props and "lines" in json.dumps(props["items"]):
        items = []
        for number, item in items_for(prompt, task, decision):
            if not number.isdigit():
                continue
            items.append({key: item[key] for key in ("section", "text", "owner", "due")}
                         | {"lines": [int(number)]})
        value = filler(schema)
        value.update({"summary": "이 부분의 내용을 정리했다.", "items": items[:30]})
        if "template" in props:
            value["template"] = "consult" if "consult" in props["template"].get("enum", []) else \
                props["template"]["enum"][0]
        return "read", value
    if "verdicts" in props:
        ids = [int(n) for n in re.findall(r"^### (\d+)", prompt, re.M)]
        value = filler(schema)
        value["verdicts"] = [{"id": n, "verdict": "supported", "owner_stated": True,
                              "due_stated": True, "doubt": "none"} for n in ids]
        value["summary"] = "회의 내용을 정리했다."
        return "finish", value
    if "lines" in props:
        by_line: dict[str, list] = {}
        for number, item in items_for(prompt, task, decision):
            by_line.setdefault(number, []).append(item)
        numbers = re.findall(r"^(\d+)\. \[", prompt, re.M)
        return "extract", {"lines": [{"line": int(n), "items": by_line.get(n, [])} for n in numbers]}
    if "results" in props and "verdict" in json.dumps(props["results"]):
        ids = [int(n) for n in re.findall(r"^### (\d+)", prompt, re.M)]
        item = props["results"]["items"]["properties"]
        rows = []
        for n in ids:
            row = filler({"type": "object", "properties": item})
            row["id"] = n
            row["verdict"] = "supported"
            rows.append(row)
        return "check", {"results": rows}
    return "other", filler(schema)


def main() -> None:
    if sys.argv[1:2] != ["exec"]:
        print("fake codex: only `exec` is known", file=sys.stderr)
        sys.exit(1)
    prompt = sys.stdin.read()
    schema = json.loads(Path(arg("--output-schema")).read_text(encoding="utf-8"))
    kind, value = answer(prompt, schema)

    scale = float(os.environ.get("FAKE_CODEX_SCALE", "1"))
    state = Path(os.environ.get("FAKE_CODEX_STATE", "/tmp/fake-codex-running"))
    log = os.environ.get("FAKE_CODEX_LOG", "")
    together = in_flight(state)
    started = time.time()
    # The same prompt gets the same luck, so a run can be repeated; a
    # request sent again after being cut gets fresh luck.
    luck = random.Random(f"{len(prompt)}:{prompt[-200:]}:{os.environ.get('FAKE_CODEX_SEED', '')}"
                         f":{os.getpid() % 7}")
    usual = 20 + len(prompt) / 1000 * 0.6 + len(json.dumps(value, ensure_ascii=False)) / 1000 * 2.5
    slow_chance = {1: 0.03, 2: 0.08}.get(together, 0.3)
    took = usual * luck.uniform(0.8, 1.3)
    stalled = luck.random() < slow_chance
    if stalled:
        took = luck.uniform(260, 600)
    events = "--json" in sys.argv

    def event(kind: str, **more) -> None:
        if events:
            print(json.dumps({"type": kind, **more}), flush=True)

    def write_log(record: dict) -> None:
        if log:
            with open(log, "a", encoding="utf-8") as file:
                fcntl.flock(file, fcntl.LOCK_EX)
                file.write(json.dumps(record) + "\n")

    # Logged as it starts too: a request Seogi stops is killed, and its
    # end is never written.
    write_log({"start": round(started, 2), "phase": "start", "kind": kind, "chars": len(prompt),
               "together": together, "stalled": stalled})
    try:
        event("thread.started", thread_id="fake")
        event("turn.started")
        if stalled:
            # Silent until its time is up, then answered as if reconnected.
            time.sleep(took * scale)
            event("error", message="Reconnecting... 1/5 (stream disconnected before completion)")
        else:
            left = took * scale
            while left > 0:
                step = min(left, 8 * max(scale, 0.01))
                time.sleep(step)
                left -= step
                event("item.completed", item={"type": "reasoning", "text": ""})
        Path(arg("--output-last-message")).write_text(json.dumps(value, ensure_ascii=False),
                                                     encoding="utf-8")
        event("item.completed", item={"type": "agent_message", "text": ""})
        event("turn.completed", usage={"input_tokens": len(prompt) // 2, "cached_input_tokens": 0,
                                       "output_tokens": len(json.dumps(value, ensure_ascii=False)) // 3})
    finally:
        (state / str(os.getpid())).unlink(missing_ok=True)
        write_log({"start": round(started, 2), "phase": "end", "secs": round(time.time() - started, 2),
                   "kind": kind, "chars": len(prompt), "together": together, "stalled": stalled})


if __name__ == "__main__":
    main()
