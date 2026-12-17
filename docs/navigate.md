# The navigator helper

Go to definition keeps an index of every definition in a version of the diff. That index lives in a helper process, `dffy __navigate`, so its memory goes back to the system when the process exits.

The viewer and `dffy mcp`, called hosts here, each start a helper for their repository and talk to it over stdin and stdout. The helper finds definitions and uses, and the viewer reads and highlights the files itself.

The command is hidden because only dffy runs it. This page is its contract. `crates/dffy/tests/fixtures/navigate-protocol/messages.json` holds a request and its answer for each method, a push, and the errors, and the tests on both sides are held to it.

## Lifetime

A host starts the helper in the working tree, in a session and process group of its own. It runs through `nice -n 10` when `nice` is in one of `PATH`'s absolute folders. Each host has its own helper. `dffy __navigate --build` prints which build it is and exits.

The helper exits:

- when its stdin closes;
- on `exit`;
- after 10 minutes with no request and no request or index build running.

The host starts another on its next ask, at most 3 within a minute. After that, and when a helper can't start, it reports `definitions unavailable: the helper keeps exiting: …`.

If a helper exits during a lookup or a search step, the viewer asks a new one once before saying the request failed. `dffy mcp` answers the call with the error.

Ids start from 0 in every helper, so a host never sends one helper's id to another.

Definitions go to an unlinked store file in the cache's `symbols` folder. When that file can't be made, written or read back, they're kept in memory and `note` says why. A store file left behind by a killed process is removed by a store made an hour or more later.

## Messages

Messages are JSON-RPC 2.0, one a line. Requests are answered as they finish, not in order. Unknown fields are ignored. Paths are UTF-8 strings, with invalid bytes replaced.

To cancel, send `$/cancelRequest` with `{"id"}`. A lookup then answers -32800. A step answers at the next file with what it found, and leaves the rest for the next step.

| Method | Params | Result |
|---|---|---|
| `initialize` | `{"protocol":1,"client":{"name","version"},"threads","cache":{"dir","bytes"},"idle_ms"?}` | `{"protocol":1,"capabilities":{"methods":[…]}}` |
| `open` | `{"snapshots":[S,S],"side":"old"\|"new","whitespace":"exact"\|"ignore_all"\|"ignore_change"}` | `{"navigator","fit","fingerprint","languages","progress"}` |
| `lookup` | `{"navigator","name","origin":{"path","language"},"at"?}` | `{"candidates":[C…],"total","progress"}` |
| `progress` | `{"navigator"}` | `{"progress","building","error","skipped","note"}` |
| `search/start` | `{"navigator","kind":"references"\|"text","name","origin","cap"?,"calls_only"?,"in_diff"?}` | `{"search"}` |
| `search/step` | `{"search","budget_ms","until"?,"past_cap"?}` | `{"hits":[…],"files","searched","done","indexed"}` |
| `search/close` | `{"search"}`, a notification | none |
| `shutdown`, then `exit` | `{}` | `null`; `exit` is a notification |

The helper pushes one notification, `progress`, with `{"navigator","progress","building","error","skipped","note"}`. It sends it when a navigator's build starts, at most 4 times a second while the build runs, and once when the build ends or stops for another's, with `building` false.

### `initialize`

- Another `protocol` is refused with -32000. The repository is the one the helper runs in.
- `threads`: threads per index build, 1 for the viewer, 2 for the MCP server.
- `cache`: the disk cache the index is kept in. With the cache off, no helper starts.
- `idle_ms`: replaces the 10 minutes.

### `open`

- A snapshot `S` is `{"kind":"tree","id"}`, `{"kind":"index"}` or `{"kind":"worktree"}`, as in `--json`'s header. A host opens again whenever it reads its diff's file list again.
- `fit`: `same`, `changes` (took the diff's changes again) or `new` (a new `navigator` id).
- `fingerprint`: what it answers from, in hex. Hosts key cached answers on it.
- `progress`: `{"done","total"}` in files.

The helper keeps 2 navigators, least recently used dropped first, and builds only the index of the one used last.

### `lookup`

- `origin`: the asking file and its language (`c`, `rust`).
- `at`: `{"line","column"}`, 0-based, where the name is used. `column` is a byte, or null for the name's first use in code on the line. With `at`, what the use names comes first (a local, a parameter, the import), and a renamed import is followed.

A candidate `C` is `{"path","file","kind","start","end","container","rank","changed","in_hunk"}`:

- Lines are 0-based.
- `file`: `{"kind":"blob","id","mode"}`, `{"kind":"worktree","mode","id"}` (`id` null when unhashed) or `{"kind":"path","mode","root"}` (outside git).
- `kind`: a definition kind, or null for a line using the name. `local`, `parameter` and `import` only come with `at`.
- `rank`: `same_file`, `imported`, `near` or `elsewhere`.
- `in_hunk`: null where not worked out.

### `progress`

- `progress`: how far the index is built.
- `building`: whether its build runs. An incomplete index with none running waits for another's.
- `error`: why a language has no definitions, which is a tags query that doesn't compile, else null.
- `skipped`: `{"too_large","timed_out","unreadable"}`, files left without definitions so far.
- `note`: why the index is in memory, not the store file, else null.

### `search/start`

- `kind`: `references` finds the uses of a name. `text` finds whole-word matches, at most `cap` lines (50 by default).
- `calls_only`: for `references`, keeps lines calling the name (followed by its arguments, past a Rust macro's `!` or type arguments).
- `in_diff`: for `references`, keeps lines in files the diff changes.

A file counts when it has a line kept. The helper keeps 8 searches, and drops those of a dropped navigator.

### `search/step`

Searches for about `budget_ms`, at least one file, stopping early once it has `until` lines. `references` lists lines from its first 200 files with a use and counts the rest, or stops there with `past_cap` false.

- A `references` hit is a candidate with `text` (the trimmed line, at most 200 bytes) and `more` (on a file's last listed line, its lines past 1000). A `text` hit is a candidate.
- `files`: files with a use so far (0 for `text`). `searched`: files searched so far.
- `done`: nothing more comes.
- `indexed`: the index was whole when the step started, so definitions' own lines were left out.

### Errors

The message is the reason.

| Code | When |
|---|---|
| -32700 | A line that isn't a JSON object (null id) |
| -32600 | An id but no method |
| -32601 | An unknown method |
| -32602 | Params it can't read |
| -32002 | A request before `initialize` |
| -32001 | A navigator or search it no longer holds (open or start it again) |
| -32800 | Cancelled |
| -32000 | Anything else, failures inside the helper included |
