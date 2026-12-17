"""An agent plugin, installed as dffy-agent, that answers from a script
instead of a model: the same decisions on every read of the fixture's
sliding-window change, and the same reply to each question on a thread.
So the site's agent frames come out the same on every run.

It speaks dffy's agent protocol (docs/plugin-protocols.md). dffy tells its asks
apart only by their prompts, so this does too: a read of the whole change
starts with ASK's first words in crates/dffy/src/review/groups/summary/request.rs.
"""

import json
import sys
import threading
import time
from pathlib import Path

FIXTURE = Path(__file__).resolve().parent.parent / "fixture"

READ_CHANGE = "You're reading a change to a program"

SUMMARY = (
    "Requests are counted over a sliding window instead of a fixed one, and each "
    "client's request count is sent to a metrics service every minute."
)

DECISIONS: list[dict[str, object]] = [
    {
        "stake": "customer data",
        "says": "Every client's IP address and request count goes to metrics.dffy.dev each minute.",
        "wrong": "Personal data of EU customers leaves your network for a third party, "
        "and what's sent can't be called back.",
        "undo": False,
        "harm": 4,
        "needs": "you",
        "question": "Should the usage report send client addresses as they are, or hashed?",
    },
    {
        "stake": "security",
        "says": "A client picks its own limit key by sending an X-Forwarded-For header.",
        "wrong": "Anyone who sends a new address on each request is never limited, "
        "and can use up another client's limit by sending theirs.",
        "undo": True,
        "harm": 4,
        "needs": "fix",
        "question": "Is the limiter always behind a proxy that overwrites X-Forwarded-For?",
    },
    {
        "stake": "existing users",
        "says": "Retry-After still points at the fixed window's reset, which no longer frees a client.",
        "wrong": "A client that waits as told is turned away again, and the client library's "
        "retries send twice the requests.",
        "undo": True,
        "harm": 2,
        "needs": "fix",
        "question": "Should RetryAfter say when the estimate drops under the limit?",
    },
    {
        "stake": "tests",
        "says": "The test that a new window starts from zero is gone, and nothing checks the reset now.",
        "harm": 2,
        "needs": "you",
        "question": "Was TestBurstResets removed on purpose, now that a window no longer resets at once?",
    },
]

Proof = tuple[str, str, str, int, str]

# Each decision's proofs, by its stake, as (path, side, the first line's
# text, how many lines, note).
PROOFS: dict[str, list[Proof]] = {
    "customer data": [
        ("report/report.go", "new", '\tbody, _ := json.Marshal(map[string]any{"clients": counts})', 2,
         "Sent by client address"),
        ("server/http.go", "new", "\t\trep.Record(key)", 1, "Every request let through counts"),
    ],
    "security": [
        ("server/http.go", "new", '\tif fwd := r.Header.Get("X-Forwarded-For"); fwd != "" {', 4,
         "Trusts the header from anyone"),
    ],
    "existing users": [
        ("limit/limiter.go", "new", "\tif l.used(key, now) >= float64(l.Limit) {", 1,
         "The window before still counts"),
        ("limit/limiter.go", "new", "\tstart := l.Now().Truncate(l.Window)", 2, "Waits only for the reset"),
    ],
    "tests": [("limit/limiter_test.go", "old", "func TestBurstResets(t *testing.T) {", 9, "Removed")],
}

# A question on a thread is answered by the first of these whose words are
# in its prompt, as (words, text, suggestion).
ANSWERS = [
    (
        "get around the limit",
        "Yes. Any client can send this header, and nothing checks that the request came "
        "through your proxy. One that sends a new address on each request gets a new key "
        "each time, and is never limited.\n\n"
        "Trust the header only from the proxy, and take the address it added, the last one:",
        '\tif fwd := r.Header.Get("X-Forwarded-For"); fwd != "" && fromProxy(r) {\n'
        '\t\taddrs := strings.Split(fwd, ",")\n'
        "\t\treturn strings.TrimSpace(addrs[len(addrs)-1])\n"
        "\t}",
    ),
]

out_lock = threading.Lock()


def send(message: dict[str, object]) -> None:
    with out_lock:
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        sys.stdout.flush()


def lines_of(path: str, side: str, first: str, count: int) -> str:
    version = "feature" if side == "new" else "main"
    text = (FIXTURE / version / path).read_text().split("\n")
    start = text.index(first) + 1
    return str(start) if count == 1 else f"{start}-{start + count - 1}"


def read_change() -> str:
    found: list[dict[str, object]] = [{"summary": SUMMARY}]
    for d in DECISIONS:
        proof = [
            {"path": path, "side": side, "lines": lines_of(path, side, first, count), "note": note}
            for path, side, first, count, note in PROOFS[str(d["stake"])]
        ]
        found.append({"decision": {**d, "proof": proof}})
    found.append({"done": True})
    return "\n".join(json.dumps(f) for f in found)


def ask(request: object, params: dict[str, object]) -> None:
    prompt = str(params.get("prompt", ""))
    for step in ("starting…", "thinking…", "reading…", "writing…"):
        send({"method": "progress", "params": {"request": request, "progress": step}})
        time.sleep(0.2)
    if prompt.startswith(READ_CHANGE):
        result: dict[str, object] = {
            "text": read_change(),
            "read": [],
            "took": {"ms": 128000, "first_ms": 21000, "sent_tokens": 184000, "wrote_tokens": 6100},
        }
    else:
        result = {"text": "I read the thread and the code around it, and I see nothing wrong.", "read": []}
        for words, text, suggestion in ANSWERS:
            if words in prompt:
                result = {"text": text, "suggestion": suggestion, "read": ["server/http.go"]}
                break
        result["took"] = {"ms": 41000, "first_ms": 6000}
    send({"id": request, "result": result})


def initialize(request: object, params: dict[str, object]) -> None:
    default = params.get("agent") if params.get("agent") in ("claude", "codex") else "claude"
    agents = [
        {"name": "claude", "default": default == "claude", "mark": None, "still": "runs your own hooks",
         "turns": True},
        {"name": "codex", "default": default == "codex", "mark": "read-only sandbox",
         "still": "can read your other files"},
    ]
    capabilities = {"beside": True, "untrusted": True}
    send({"id": request, "result": {"protocol": 1, "version": "0.8.0", "agents": agents,
                                    "capabilities": capabilities}})


for raw in sys.stdin:
    message = json.loads(raw)
    method, request = message.get("method"), message.get("id")
    params = message.get("params") or {}
    if method == "initialize":
        initialize(request, params)
    elif method == "ask":
        threading.Thread(target=ask, args=(request, params), daemon=True).start()
    elif method == "doctor":
        send({"id": request, "result": {"checks": [{"name": "codex", "ok": True, "detail": "stub"}]}})
    elif method == "shutdown":
        send({"id": request, "result": None})
    elif method == "exit":
        sys.exit(0)
    elif request is not None:
        send({"id": request, "error": {"code": -32601, "message": f"no {method}"}})
