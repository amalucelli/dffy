# Control API

The control API lets another program drive the viewer you have open: show a line, focus a thread, add a comment, or read the lines you selected. `dffy ctl` is its command-line client.

For example, from another terminal in the same working tree:

```sh
dffy ctl open src/lib.rs:42        # show line 42 of src/lib.rs
dffy ctl selection                 # the lines selected with v, and their text
dffy ctl comment src/lib.rs:42 why does this clamp?
```

Editors, scripts and coding agents use it through `dffy ctl`, [`dffy comments listen`](comments.md#listening-dffy-comments-listen), the [MCP server's viewer tools](mcp.md#viewer-tools), or the protocol below. It's Unix only.

## `dffy ctl`

| Command | What it does |
|---|---|
| `dffy ctl views` | Lists the running viewers: id, pid, what each compares, and its working tree. |
| `dffy ctl open <path>[:<line>[:old]]` | Shows a file at a line of its new side, or its old side with `:old`. A file the diff doesn't change opens whole, as from the [picker](viewer.md#opening-files). |
| `dffy ctl focus <id>` | Shows and focuses the thread holding comment `<id>`. |
| `dffy ctl selection` | Prints where the lines selected with `v` are (`src/lib.rs:12-14 new`), then their text. |
| `dffy ctl state` | Prints the file shown, the line at the top of the screen, and what the viewer compares. |
| `dffy ctl comment <path>:<line>[:old] <text>…` | Adds a comment on that line and shows it. |
| `dffy ctl apply-suggestion <id>` | Applies the suggestion of comment `<id>`'s thread, as `s` does, and prints which lines it replaced. |
| `dffy ctl schema` | Prints the protocol's JSON Schema. Needs no viewer. |

| Option | Effect |
|---|---|
| `-C <path>` | Use the viewer in this working tree instead of the current directory's. |
| `--view <id>` | Use this viewer. Without it, the command goes to the one viewer in this working tree, and fails when there are none or several. |
| `--json` | Print the protocol's result object instead of text. |

- Paths are relative to the current directory and must be inside the viewer's working tree.
- A command fails after 5 seconds without an answer. If an editor opened with `e` is running, the viewer can't answer.
- Errors exit with status 128.

`dffy --goto <path>[:<line>[:old]]` and `dffy --thread <id>` start a viewer where `open` and `focus` would take one.

## How it works

dffyd, the [watch broker](watch.md#dffyd), serves the API on `control-v1.sock` in its private directory, `$XDG_RUNTIME_DIR/dffy`, else `$TMPDIR/dffy-<uid>`.

Every viewer of a working tree registers with it and runs requests between frames, as it would a key press. A piped diff and files compared outside git don't register.

Viewers and `dffy comments listen` start dffyd if needed. Other clients never do: with no dffyd, no viewer is running.

### Files outside the diff

`view/open` and `comments/add` can open any file of the repository, not only the diff's. Such a file opens whole at the requested side, and the answer has `"listed":false`.

### Comments and suggestions

A comment a client adds is written through the viewer, to the comments file it shows. Its author is the client's hello name, or `dffy ctl`. It's never yours: in a review session it stays [private](comments.md#drafts) until you press `A` on its thread. A comment starting with `@<name>` never asks an agent.

`comments/applySuggestion` applies the suggestion of comment `id`, or of the last comment in its thread with one, wherever `s` would. It never takes back an applied suggestion, and refuses while the viewer is asking an agent.

`comments/listen` waits for any view of the working tree, including ones that register later, to hand threads over ([viewer.md](viewer.md#sending-to-a-running-session)), or with `"takes":["walkthrough"]`, to ask for [a walkthrough](walkthrough.md#from-the-session-that-made-the-change) too. The first view to answer wins. A connection waits with one request at a time, and asks again after each answer.

## Protocol

Each message is one line of JSON, at most 1MB.

| Message | Shape |
|---|---|
| Hello | `{"version":1,"client":"my-editor 0.3"}`. The client name, up to 64 characters, is the author of its comments. |
| Hello answer | `{"version":1,"server":"dffyd","build":…,"capabilities":{"methods":[…],"events":[…]}}`. Another version gets `unsupported_version` with `"versions":[1]`, and dffyd hangs up. |
| Request | `{"id":…,"method":…,"params":{…}}`. The id is a number or a string. |
| Answer | `{"id":…,"result":{…}}` or `{"id":…,"error":{"code":…,"message":…}}` |
| Notification | `{"method":…,"params":{…}}`, without an id. |

Either side ignores unknown fields. A connection may send many requests, and answers can come in any order.

### Requests

Lines are 1-based. Times are seconds since 1970. A request on a view names it with `view`, and its result echoes `view`.

| Method | Params | Result |
|---|---|---|
| `views/list` | | `{"views":[{"view","pid","worktree","repository","diff"}]}`. `repository` is the shared git directory. |
| `view/state` | `view` | `{"view","path","old_path","top":{"old","new"},"files","listing","layout","diff","revisions"}`, below. |
| `view/selection` | `view` | `{"view","selection":{"path","side","start","end","text"}}`, or `null`. Only lines selected in code. |
| `view/open` | `view`, `path`, `line`?, `side`? (`new`) | `{"view","path","line","side","listed"?}`, once the file shows. |
| `view/focusThread` | `view`, `id` | `{"view","thread","path","focused"}`. `thread` is the first comment. `focused` is false until its place has loaded. |
| `comments/add` | `view`, `path`, `line`, `side`? (`new`), `text` | `{"view","id","path","line","side","listed"?}`. |
| `comments/applySuggestion` | `view`, `id` | `{"view","thread","comment","path","start","end","lines"}`, once written. `start` and `end` are the replaced lines, `lines` how many replaced them. |
| `comments/listen` | `worktree`, `key`?, `pid`?, `takes`? | `{"view","prompt"}`, once a viewer of `worktree` (its canonical root) hands threads over or asks for what's in `takes`. |
| `comments/listening` | `key`, `edited` | `{"listeners"}`, how many listen with that key. `edited` is true for an edit, false for a prompt. |
| `walkthrough/asked` | `key`, `worktree` | `{"edited"}`, whether the session asked for a walkthrough with this key edited files there. A key is good once. False for one that isn't known. |
| `listeners/list` | | `{"listeners":[{"client","pid","worktree"}]}`. |
| `listeners/stop` | | `{"listeners":[…]}`, those stopped. Each one's `comments/listen` is answered `stopped`. |
| `subscribe` | `view`, `events` | `{"view","events"}`. Events go to this connection until it closes. |

In `view/state`'s result:

- `top` is the first code row on screen.
- `listing` is whether files are still being listed.
- `layout` is `split` or `unified`.

### Events

A subscriber gets each event once with the current state, then whenever it changes, 50ms after the view settles.

| Notification | Params |
|---|---|
| `selection/changed` | `{"view","selection"}`, as `view/selection` answers. |
| `view/changed` | `view/state`'s result, when the file or the top row moved. |
| `view/closed` | `{"view"}`. The viewer exited. |

### Errors

| Code | When |
|---|---|
| `parse_error`, `invalid_request` | The line isn't JSON or a message, or a second `comments/listen` is sent before the first is answered. |
| `unsupported_version` | The hello names a version dffyd doesn't serve. |
| `unknown_method` | No such method. |
| `invalid_params` | A param is missing or has the wrong type. |
| `no_view` | No view has that id. |
| `viewer_gone` | The viewer exited before it answered. |
| `not_found` | No file at that path and side, no such line, or no such comment in the view. |
| `failed` | It couldn't be done. The message says why. |
| `stopped` | `listeners/stop` ended this listener. Stop rather than ask again. |

### The viewer's side

A viewer sends `views/register` with `pid`, `worktree`, `repository` and `diff`, and gets `{"view":<id>}`. dffyd then sends it the requests on its view, with the hello's name as `client`, and:

| Message | When |
|---|---|
| `comments/listen` | For each listener in its working tree, with `takes`, `listener`, `started`, `edited` and `prompted`. The viewer answers `{"prompt":"…"}` on a hand-over, and `{"prompt":"…","asked":"<key>"}` to ask for a walkthrough. dffyd keeps the key for `walkthrough/asked`. |
| `listener/changed` | `{"id","started","edited","prompted"}`, when a held listener's session edited or was prompted. |
| `$/cancelRequest` | `{"id":…}`, for a request to drop. |
| `subscriptions` | `{"events":[…]}`, when the subscribed events change. |

## Security

- The runtime directory must be yours, mode `0700`, and the socket is `0600`.
- On Linux and macOS, dffyd also checks each connection's user and hangs up on any other. Elsewhere the file modes are the only check.
- A client can do what you can in the viewer:
  - move the view;
  - open any file of the repository;
  - read what it shows and what's selected;
  - add comments under its own name;
  - apply a suggestion already in a thread;
  - wait for the threads you hand over.
- A client can't run programs, write other files, post a review, or get its comments posted before you make them yours.
- Any program of yours can register a view, so a listening session should act on a hand-over only as far as its own permissions allow ([agents.md](agents.md#claude-code)).
- Nothing is exposed over the network.
