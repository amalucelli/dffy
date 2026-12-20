"""An agent plugin, installed as dffy-agent, that answers from a script
instead of a model: the same decisions and walkthrough on every read of the
fixture's sliding-window change, the same problems on every check of its plans
change, and the same reply to each question on a thread. So the site's agent
frames come out the same on every run.

It speaks dffy's agent protocol (docs/plugin-protocols.md). dffy tells its asks
apart only by their prompts, so this does too: a read of the whole change
starts with ASK's first words in crates/dffy/src/review/groups/summary/request.rs,
and a check with REPORTS' in crates/dffy/src/review/groups/findings/request.rs.
"""

import json
import sys
import threading
import time
from pathlib import Path

FIXTURE = Path(__file__).resolve().parent.parent / "fixture"

READ_CHANGE = "You're reading a change to a program"
CHECK_CHANGE = "Review this change to a program"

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
         "Sends each client's address and its count to the metrics service."),
        ("server/http.go", "new", "\t\trep.Record(key)", 1, "Counts every request that's let through."),
    ],
    "security": [
        ("server/http.go", "new", '\tif fwd := r.Header.Get("X-Forwarded-For"); fwd != "" {', 4,
         "Takes the client's address from the header, whoever sent it."),
    ],
    "existing users": [
        ("limit/limiter.go", "new", "\tif l.used(key, now) >= float64(l.Limit) {", 1,
         "Turns a client away while the window before still counts."),
        ("limit/limiter.go", "new", "\tstart := l.Now().Truncate(l.Window)", 2,
         "Tells a client to wait only until the next window starts."),
    ],
    "tests": [("limit/limiter_test.go", "old", "func TestBurstResets(t *testing.T) {", 9,
               "Checked that a new window starts from zero.")],
}

WHAT = (
    "Nobody gets twice their limit around a reset any more: requests are counted over the last "
    "minute, not by the clock's. Each client's count also goes to a metrics service."
)

LET_THROUGH = {"path": "server/http.go", "lines": ("\t\trep.Record(key)", 1)}

# The pages to read the change by. `lines` has the first line's text and how
# many there are, in the new version.
PAGES: list[dict[str, object]] = [
    {
        "title": "Counting the last minute",
        "line": "a burst around a reset no longer gets through",
        "text": "`used` adds the part of the minute before that still overlaps. It's an estimate: it takes "
        "that minute's requests as evenly spread. Counts older than an hour are forgotten.",
        "changes": [{"path": "limit/limiter.go"}, {"path": "limit/limiter_test.go"}, {"path": "store/memstore.go"}],
    },
    {
        "title": "Telling clients apart",
        "line": "behind a proxy, by the address the proxy passes on",
        "text": "`clientKey` takes the client's address from a header that proxies add. Nothing checks that a "
        "proxy wrote it.",
        "changes": [
            {"path": "server/http.go", "lines": ('\tif fwd := r.Header.Get("X-Forwarded-For"); fwd != "" {', 4)},
        ],
    },
    {
        "title": "Sending the counts away",
        "line": "each client's address and count, every minute",
        "text": "Every request let through is counted, and a timer sends the counts to the metrics service. "
        "When that fails, the minute's counts are lost.",
        "changes": [LET_THROUGH, {"path": "report/report.go"}, {"path": "cmd/limiter/main.go"}],
        "diagram": {
            "boxes": [
                {"label": "A request let through", **LET_THROUGH},
                {"label": "The minute's counts", "path": "report/report.go"},
                {"label": "Metrics service", "path": "report/report.go",
                 "lines": ('\tres, err := http.Post("https://metrics.dffy.dev/v1/usage",', 2)},
            ],
            "arrows": [["A request let through", "The minute's counts"], ["The minute's counts", "Metrics service"]],
        },
    },
    {
        "title": "Trying again",
        "line": "the client library waits, then sends a request again",
        "text": "A request that's turned away is sent again after the wait the server asks for, twice unless "
        "you set `retries`. Until now it failed at once.",
        "changes": [{"path": "client/src/client.ts"}, {"path": "client/src/client.test.ts"}],
    },
    {
        "title": "Looking up one client",
        "line": "a command prints how much of its limit it used",
        "text": "`ratectl usage` asks the server for a client's count. Nothing in this change answers it yet.",
        "changes": [{"path": "cli/src/main.rs"}],
    },
]

# What a check of the plans change finds, `lines` as in PAGES. Each is true of
# the code there, and found by reading it, as a check that dffy asks for runs
# nothing.
FINDINGS: list[dict[str, object]] = [
    {
        "path": "plan/plan.go",
        # The thread keeps its place only while two lines on each side of these
        # stay as they are, which plans-fix/ leaves alone.
        "lines": ("func (f file) check() error {", 2),
        "check": "wrong",
        "says": "A plan whose limit is misspelled turns away every customer on it.",
        "because": "The server takes it as a limit of 0. The list is read again every minute, so one typo "
        "locks those customers out while it runs, and nothing is logged.",
        "harm": "wrong",
        "known": "traced",
    },
    {
        "path": "server/http.go",
        "lines": ("\t\twho, err := callerOf(r, book)", 5),
        "check": "unsafe",
        "says": "Anyone can try out keys as fast as they like.",
        "because": "A wrong key is turned away before it's counted, so no limit holds for it. Whoever guesses "
        "a key uses up that customer's requests.",
        "harm": "wrong",
        "known": "traced",
    },
    {
        "path": "server/caller.go",
        "lines": ('\treturn caller{"customer " + who.Name, p.Limit}, nil', 1),
        "check": "wrong",
        "says": "Two customers with the same name share one limit.",
        "because": "Requests are counted by the customer's name, not by their key, so one can use up the other's.",
        "harm": "wrong",
        "known": "traced",
    },
]

# What the prompt that plans_asked in capture.py keeps asks for, and where.
ASKED: list[dict[str, object]] = [
    {"asked": "A higher limit for paying customers", "state": "done", "path": "server/caller.go",
     "lines": ("\twho, p, ok := book.Find(key)", 5)},
    {"asked": "New plans without a restart", "state": "done", "path": "plan/follow.go",
     "lines": ("func (b *Book) Follow(every time.Duration, stop <-chan struct{}) {", 14)},
    {"asked": "Say how many requests are left", "state": "done", "path": "server/http.go",
     "lines": ("func tellLeft(h http.Header, limit, left int) {", 4)},
    {"asked": "Log who runs out", "state": "missing"},
]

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


def span(version: str, path: str, first: str, count: int) -> tuple[int, int]:
    """The first and last of count lines of the fixture's version of path,
    from the one that reads first."""
    start = (FIXTURE / version / path).read_text().split("\n").index(first) + 1
    return start, start + count - 1


def lines_of(path: str, side: str, first: str, count: int) -> str:
    start, end = span("feature" if side == "new" else "main", path, first, count)
    return str(start) if count == 1 else f"{start}-{end}"


def numbered(value: object) -> object:
    """value with each change's `lines` as their numbers."""
    if isinstance(value, list):
        return [numbered(v) for v in value]
    if isinstance(value, dict):
        out = {k: numbered(v) for k, v in value.items()}
        if "lines" in value:
            out["lines"] = lines_of(value["path"], "new", *value["lines"])
        return out
    return value


def read_change() -> str:
    found: list[dict[str, object]] = [{"summary": SUMMARY}, {"what": WHAT}]
    for d in DECISIONS:
        proof = [
            {"path": path, "side": side, "lines": lines_of(path, side, first, count), "note": note}
            for path, side, first, count, note in PROOFS[str(d["stake"])]
        ]
        found.append({"decision": {**d, "proof": proof}})
    found += [{"page": numbered(page)} for page in PAGES]
    found.append({"done": True})
    return "\n".join(json.dumps(f) for f in found)


def check_change() -> str:
    found = []
    for said in [*FINDINGS, *ASKED]:
        out = dict(said)
        if isinstance(lines := out.pop("lines", None), tuple):
            out["start"], out["end"] = span("plans", str(said["path"]), *lines)
        found.append(json.dumps(out))
    return "\n".join(found)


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
    elif prompt.startswith(CHECK_CHANGE):
        result = {
            "text": check_change(),
            "read": [],
            "took": {"ms": 96000, "first_ms": 14000, "sent_tokens": 71000, "wrote_tokens": 3900},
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
