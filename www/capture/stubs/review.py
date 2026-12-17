"""A review plugin, installed as dffy-review-github, that serves one canned
pull request of the fixture repository: limiter's PR #42, its threads and
how its CI went. It never reaches a network, so `dffy pr 42` draws the same
screens on every run.

It speaks dffy's review protocol (docs/plugin-protocols.md), answering only what
opening, reading and drafting on a review asks.
"""

import json
import subprocess
import sys
import threading
from datetime import UTC, datetime, timedelta
from pathlib import Path

FEATURE = Path(__file__).resolve().parent.parent / "fixture" / "feature"
PR = "42"
URL = "https://github.com/acme/limiter/pull/42"
CONTEXT = 2

DESCRIPTION = {
    "protocol": 1,
    "command": "pr",
    "noun": "pull request",
    "nouns": "pull requests",
    "short": "PR",
    "id_prefix": "#",
    "events": [
        {
            "id": "pending",
            "key": "p",
            "label": "pending: on GitHub, for you only",
            "done": "review pending",
            "submits": False,
        },
        {"id": "comment", "key": "c", "label": "comment", "done": "commented"},
        {"id": "approve", "key": "a", "label": "approve", "done": "approved"},
        {"id": "request_changes", "key": "r", "label": "request changes", "done": "changes requested"},
    ],
    "outdated_reply_warning": "GitHub collapses this thread, so a reply there is easy to miss",
    "capabilities": {"watch": False, "checks": True},
}

# (path, the line's text, ago, [(author, text, ago)], resolved); the first
# comment is the thread's, the rest its replies.
THREADS = [
    (
        "report/report.go",
        '\tbody, _ := json.Marshal(map[string]any{"clients": counts})',
        timedelta(hours=3),
        [
            (
                "maya",
                "This sends every client's IP address to the metrics service. "
                "Those are personal data for our EU customers. "
                "Can we hash them before they leave?",
                timedelta(hours=3),
            ),
            (
                "ana",
                "Good catch. I'll hash them with a salt per deploy, here or in a follow-up, "
                "whichever you prefer.",
                timedelta(hours=2),
            ),
        ],
        False,
    ),
    (
        "limit/limiter.go",
        "\tleft := 1 - float64(t.Sub(start))/float64(l.Window)",
        timedelta(hours=1),
        [("devon", "`left` reads like a direction to me. `prevWeight`?", timedelta(hours=1))],
        True,
    ),
    (
        "client/src/client.ts",
        "      await sleep(wait * 1000);",
        timedelta(minutes=50),
        [
            (
                "maya",
                "With two retries by default, a caller can wait three windows before "
                "this throws. Should retries be opt-in?",
                timedelta(minutes=50),
            )
        ],
        False,
    ),
]

CHECKS = [
    {"name": "build", "state": "passed", "required": True, "url": URL + "/checks?check_run_id=1"},
    {
        "name": "test",
        "state": "failed",
        "required": True,
        "reason": "TestSlidingWindowCountsTheOneBefore failed",
        "url": URL + "/checks?check_run_id=2",
    },
    {"name": "lint", "state": "passed", "url": URL + "/checks?check_run_id=3"},
    {"name": "e2e", "state": "running", "url": URL + "/checks?check_run_id=4"},
]

out_lock = threading.Lock()


def send(message: dict[str, object]) -> None:
    with out_lock:
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        sys.stdout.flush()


def notify(method: str, params: dict[str, object]) -> None:
    send({"method": method, "params": params})


def stamp(ago: timedelta) -> str:
    return (datetime.now(UTC) - ago).strftime("%Y-%m-%dT%H:%M:%SZ")


def rev(name: str) -> str:
    return subprocess.run(
        ["git", "rev-parse", name], check=True, capture_output=True, text=True
    ).stdout.strip()


def ops() -> list[dict[str, object]]:
    found: list[dict[str, object]] = [
        {
            "op": "upsert",
            "comment": {
                "ref": "github:PR_kwDOtst42",
                "kind": "description",
                "author": "ana",
                "created": stamp(timedelta(hours=5)),
                "url": URL,
                "text": "Clients were able to send twice their limit across a window reset. "
                "This counts the overlapping part of the previous window too.\n\n"
                "It also reports each client's request count to the metrics service "
                "once a minute, for the usage dashboard.",
            },
        }
    ]
    for n, (path, text, _, comments, resolved) in enumerate(THREADS, start=1):
        lines = (FEATURE / path).read_text().split("\n")
        line = lines.index(text) + 1
        root = f"github:PRRC_kwDOtst{n}00"
        for i, (author, body, ago) in enumerate(comments):
            comment: dict[str, object] = {
                "ref": f"github:PRRC_kwDOtst{n}0{i}",
                "url": f"{URL}#discussion_r{n}0{i}",
                "text": body,
                "author": author,
                "created": stamp(ago),
            }
            if i == 0:
                comment.update(
                    path=path,
                    side="new",
                    start={"new": line},
                    end={"new": line},
                    anchor={
                        "before": lines[max(line - 1 - CONTEXT, 0) : line - 1],
                        "lines": [text],
                        "after": lines[line : line + CONTEXT],
                    },
                    github_thread=f"PRRT_kwDOtst{n}",
                    resolved=resolved,
                    host_resolved=resolved,
                )
            else:
                comment["in_reply_to_ref"] = root
            found.append({"op": "upsert", "comment": comment})
    return found


def prepare(request: int) -> None:
    session = {
        "id": PR,
        "title": "Count requests in a sliding window",
        "url": URL,
        "base": rev("main"),
        "head": rev("HEAD"),
        "last_reviewed_head": None,
        "state": "open",
        "checkout": "gh pr checkout 42",
        "yours": False,
    }
    notify("session", {"request": request, "session": session})
    notify("comments/apply", {"request": request, "ops": ops()})
    notify("progress", {"request": request, "progress": f"{len(THREADS)}/{len(THREADS)}"})
    send({"id": request, "result": {}})


def checks(review: object) -> None:
    if review != PR:
        return
    merge = {
        "can": False,
        "why": ["a required check failed", {"words": "it needs an approving review", "waits": "review"}],
    }
    notify("checks/changed", {"id": PR, "head": rev("HEAD"), "checks": CHECKS, "merge": merge})


def answer(message: dict[str, object]) -> None:
    method, request = message.get("method"), message.get("id")
    params = message.get("params")
    params = params if isinstance(params, dict) else {}
    if method == "initialize":
        send({"id": request, "result": DESCRIPTION})
    elif method == "list":
        review = {
            "id": PR,
            "title": "Count requests in a sliding window",
            "author": "ana",
            "url": URL,
            "head_ref": "sliding-window",
            "reason": "review_requested",
        }
        send({"id": request, "result": {"reviews": [review]}})
    elif method == "detect":
        send({"id": request, "result": {"review": None}})
    elif method in ("prepare", "pull") and isinstance(request, int):
        prepare(request)
    elif method == "dryRun":
        drafts = params.get("drafts")
        plans = [
            {"id": d["id"], "path": d.get("path"), "plan": "line", "line": d["end"]["new"], "side": "new"}
            if isinstance(d.get("end"), dict) and d["end"].get("new")
            else {"id": d["id"], "path": d.get("path"), "plan": "file"}
            for d in (drafts if isinstance(drafts, list) else [])
        ]
        send({"id": request, "result": {"drafts": plans}})
    elif method == "checks/watch":
        checks(params.get("id"))
    elif method == "doctor":
        send({"id": request, "result": {"checks": [{"name": "gh", "ok": True, "detail": "stub", "brief": "stub"}]}})
    elif method == "shutdown":
        send({"id": request, "result": None})
    elif method == "exit":
        sys.exit(0)
    elif request is not None:
        send({"id": request, "error": {"code": -32601, "message": f"no {method}"}})


for raw in sys.stdin:
    answer(json.loads(raw))
