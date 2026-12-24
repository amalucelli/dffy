# Review comments

A thread is a comment on some lines of a diff, with its replies, open until you resolve it. dffy keeps your threads in a JSON file. `dffy comments` reads the file and `dffy comments apply` writes it.

```sh
dffy comments                     # this branch's threads
dffy comments --all-branches      # every branch's
dffy comments --markdown          # as Markdown, to paste or hand on
dffy comments --json              # the whole file, for scripts
dffy comments --session           # the review session the viewer has open
dffy --comments pr.json comments  # another file
dffy comments rm --resolved       # remove this branch's resolved threads
dffy comments prompt 9f3c2a71b04e5d18  # one thread as a prompt for a coding agent
```

The file format and the operations are experimental and may change.

Only dffy writes the file: the viewer, and `dffy comments apply` for every other program, under a lock. A running viewer reloads the file when another program writes it.

dffy never talks to the network. Posting to a code host and pulling comments back is a [review plugin](plugins.md#review-plugins)'s job.

## Reading: `dffy comments`

`dffy comments` lists the current branch's threads:

```
src/lib.rs:12-14
  9f3c2a71b04e5d18 you, 2026-11-17T10:42:00Z
    This can overflow.
  1b7e94c0d25a6f03 octocat, 2026-11-17T11:03:12Z, posted
    Fixed, thanks.
```

Each comment shows its `id`, its author (`you` when empty), its time, and `posted`, `pending` or `not posted:` with the reason. A suggestion comes under its comment's text, as `suggestion:`, or `suggestion, applied:` once it's applied. A filter judges a thread by its first comment:

| Flag | Lists |
|---|---|
| (none) | The [current branch](#branches)'s threads and those on no branch. |
| `--branch <name>` | That branch's threads and those on no branch. |
| `--all-branches` | Every branch's threads. |
| `--open`, `--resolved` | Only open threads, or only resolved ones. |
| `--path <path>` | Only threads on that file, by its path from the repository root, or its old path. |

The other forms:

- `--json` prints the whole file in [its format](#the-file-version-1), every branch included, and takes no filters. Scripts should read the file this way, not open it: a version dffy doesn't know exits with status 128.
- `--session` reads the file the [session pointer](#the-session-pointer) names, and can't be combined with `--comments`.
- `rm --resolved` removes the listed resolved threads, posted ones included.

A revision named `comments` needs the explicit form, `dffy diff comments`. Agents can also read threads through MCP's [`list_comments`](mcp.md#list_comments).

### As a prompt: `dffy comments prompt`

`dffy comments prompt <id>` prints the thread holding comment `<id>` as one prompt for a coding agent. The viewer's `copy_prompt` and MCP's [`thread_prompt`](mcp.md#thread_prompt) give the same prompt.

The prompt has:

- The thread's place, language and enclosing definitions.
- Each comment under its author.
- The commented lines, with up to 5 lines around them. When they changed since, it says so, and shows them as they were and what's there now.
- The file's nearby changes.
- An ask to answer the last comment and end with any change in a `suggestion` block, or, when the lines changed since, to check first whether the thread still holds.

The same thread and diff always give the same prompt. An `id` no comment has exits with status 128.

A prompt is at most 32 KiB. Over that, dffy cuts context and the replies between the first comment and the last two, and marks each cut. The place, those three comments, the suggestions and the ask are never cut.

`dffy comments prompt --open` prints every open thread of yours on the current branch as one prompt, with one ask: change what each last comment asks, and reply in each.

It leaves out threads whose first comment has the `purpose` `note` or `question`. Up to four threads get 32 KiB each, eight get 16 KiB each.

With `--json` it prints:

```json
{"threads":["9f3c2a71b04e5d18"],"elsewhere":1,"prompt":"…","trimmed":false}
```

`elsewhere` counts your open threads left out on other branches, and `trimmed` says whether anything was cut.

### Who `you` is

Only comments with no author are `you`. An author whose name starts with a word that reads as `you` shows as `someone named …`. Comment text is indented, and control characters show by name, so no comment can pass for a line of yours.

## Listening: `dffy comments listen`

When you send threads from the viewer, a coding agent's session that runs this gets them as they come ([viewer.md](viewer.md#sending-to-a-running-session)):

```sh
dffy comments listen --as claude --key $PPID
```

`--as` is the agent's name, which viewers show, with the same rules as for `apply`. `--key` is the session's own name, such as its process id.

It prints one line per hand-over, such as `Address dffy review thread <id>:`, followed by the commands that read the threads, never their text. For a file other than the local review's, the commands name it with `--comments <file>`, and the reply goes there too.

With `--takes walkthrough` it also prints a line when you ask the session to [explain its change](walkthrough.md#from-the-session-that-made-the-change). Without it, the viewer says the session can't be asked.

It ends when it's killed, when its stdout's reader goes, when the process that started it exits (macOS and Linux 5.3 or later), or on `dffy daemon stop --all`, with status 0 ([watch.md](watch.md#dffyd)). It waits out everything else, and starts dffyd when none runs.

Be careful: run it directly or with `exec`. A shell between it and the agent may outlive the agent.

`dffy comments listening --key <key>` tells dffy that session was just prompted, or with `--edited` that it edited a file. An agent's hooks run it. It prints nothing and always exits 0.

## Writing: `dffy comments apply`

`dffy comments apply` reads a JSON list of [operations](#operations) on stdin and applies them in one write. For example, to comment on a file:

```sh
echo '[{"op":"add","comment":{"path":"README.md","text":"Typo in the title."}}]' | dffy comments apply
```

It locks `<file>.lock` with `flock`, applies the operations in order to the file as it is now, and renames a new file over it. If one operation fails, nothing is written, so put everything one change needs in one call.

`--as <name>` sets the author of every `add` without one: up to 64 characters, not empty, no control characters, and not read as `you`. A coding agent passes its own name.

Be careful: without `--as`, the comments are yours, and in a review session they're [drafts](#drafts) that post under your name.

While a review is being posted, it holds `<file>.post` and a `set` of `text` or `suggestion` is refused.

### Operations

| Operation | Does |
|---|---|
| `{"op":"add","comment":{…}}` | Adds a comment. dffy assigns its `id`. |
| `{"op":"set","id":"…","fields":{…}}` | Changes fields of a comment, by `id` or `"ref":"…"`. |
| `{"op":"upsert","comment":{…}}` | Updates the comment with the given `ref`, or adds it. For imports. |
| `{"op":"rm","id":"…"}` | Removes a comment, by `id` or `ref`, and its replies when it starts a thread. |
| `{"op":"gone","refs":["…"]}` | The host deleted these comments. For imports. |
| `{"op":"notice","notice":"…"}` | Sets the file's `notice`. `null` removes it. |
| `{"op":"summary","summary":"…"}` | Sets the file's `summary`. `null` removes it. |

### `add`

`add` takes [the file's](#the-file-version-1) fields without `id`. `created` defaults to now, `author` to you, `resolved` to false, `side` to `new`.

| Comment | Needs |
|---|---|
| A line comment | `path`, `text`, `start`, `end` and an `anchor` |
| A file comment | `path` and `text` |
| A [general comment](#general-comments) | `ref` and `text` |
| A reply | `text`, and `in_reply_to` or `in_reply_to_ref` |

A reply takes its thread's place and `branch`. On the local review's file, a new thread with no `branch` goes on the current branch, and `"branch":null` puts it on none.

### `set`

`set` takes `text`, `suggestion`, `author`, `resolved`, `ref`, `anchor`, `start`, `end`, `start_side`, `applied`, `replaced`, `branch`, `pending` and `post_error`. `null` removes a field.

- `text`, `suggestion` and `author` are refused on a comment with a `ref`.
- `author` takes only `""`, which makes the comment yours.
- `start` and `end` go together.
- `branch` moves the whole thread.

### `upsert`

`upsert` needs a `ref` and no `id`. Given fields replace the comment's own, and the rest stay. Its `resolved` is ignored while `host_resolved` differs, so an import doesn't undo an unsent resolve.

### `gone`

`gone` removes threads whose comments are all gone, and replies alone. A first comment with replies left, such as your drafts, stays but loses its `ref` and host fields. If it's yours, its `post_error` becomes `deleted on the host`. A ref no comment has is ignored.

### Output

On success, dffy prints the `id` each operation touched, or `null` for `gone`, `notice` and `summary`:

```json
{"ids":["e2a05d7c1f9b4836",null,"9f3c2a71b04e5d18"]}
```

On failure it exits with status 128, leaves the file unchanged, and names the operation, counting from 0: `error: operation 1 (set): comment 77c1e0a94b2d5f60 doesn't exist`.

## Importing: `dffy comments import`

`dffy comments import <file>` adds the comments of another comments file that this one doesn't have, drafts included. It's for comments kept outside dffy, such as those dffy-review-github kept before dffy did ([review-github.md](review-github.md#storage)):

```sh
dffy comments --session import ~/.local/share/dffy-review-github/github.com/acme/widgets/7/comments.json
```

A comment is already here when this file has its `ref`, or its `id` with the same `path` and `created`. A comment whose `id` is taken here gets a new one, with the old as `moved_from`. Importing again adds nothing, and `<file>` isn't changed.

## Where the file is

| Comments | File |
|---|---|
| Your own changes | `.git/dffy/comments.json`, shared by every worktree. |
| A code host's review | `.git/dffy/reviews/<plugin>/<id>.json`, such as `.git/dffy/reviews/github/7.json` for PR #7. |
| Any file | `--comments <file>`, for every subcommand. |

A missing file reads as no comments. Both files outlive the worktrees.

In a review's file name, every byte except lowercase ASCII letters, digits, `-`, `_` and a `.` that isn't first is written `%XX`, so ids that differ only in case stay two files on a case-insensitive file system.

A name longer than the file system allows is cut to its first 150 bytes, then `-` and 16 hex digits of the id's SHA-1.

On a code host's review, the viewer also shows your drafts from the local file. Posting moves them to the review's file.

### Moving from the worktree's file

The first time a linked worktree opens the local file, dffy moves its old `.git/worktrees/<name>/dffy/comments.json` to the shared place, if the shared file doesn't exist yet.

### Branches

One local file holds every branch's comments. A thread belongs to the branch you were on when you wrote it, whatever diff was on screen. While a rebase is stopped, the current branch is the one being rebased.

You see the current branch's threads and those on no branch. Threads from a detached HEAD are on no branch, and show everywhere. `--all-branches` lists the rest.

### The session pointer

`.git/dffy/session` names the review session the viewer last opened, so `--session` and agents can find its comments without asking the host:

```json
{"version":1,"comments":"/home/ada/src/widgets/.git/dffy/reviews/github/7.json","review":"7","branch":"feature/x","head":"e4f5a6b8c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f6"}
```

### Drafts

A draft is a comment of yours that `P` posts to the code host. Only a review session's file has drafts.

A private comment stays on your machine. These are private:

- Anyone else's comment without a `ref`, such as an agent's.
- Yours with `local_only`, such as an `@<name>` ask or a question to an agent.
- Your replies in a thread that starts private.

To make one yours and a draft, press `A` on its thread.

## The file, version 1

```json
{"version":1,"comments":[
{"id":"9f3c2a71b04e5d18","path":"src/lib.rs","side":"new","start":{"old":12,"new":12},"end":{"old":null,"new":14},"text":"This can overflow.","author":"","created":"2026-11-17T10:42:00Z","resolved":false,"anchor":{"before":["pub fn add(a: i32, b: i32) -> i32 {","    let x = a;"],"lines":["    let y = b;","    let sum = x + y;","    sum"],"after":["}",""]},"distance":0},
{"id":"1b7e94c0d25a6f03","path":"src/lib.rs","text":"Fixed, thanks.","author":"octocat","created":"2026-11-17T11:03:12Z","in_reply_to":"9f3c2a71b04e5d18","resolved":false,"ref":"github:PRRC_kwDOA"}
]}
```

The top level has `version` (`1`), `comments` in the order added, and optionally `notice`, a status-bar line an integration sets, and `summary`, the review summary you're writing. A comment has:

| Field | Meaning |
|---|---|
| `id` | Set by dffy, never changed or reused. |
| `path`, `old_path` | The file's path from the repository root, and its old path if renamed. |
| `side`, `start_side` | `old` or `new`: the side of the last and first lines. |
| `start`, `end` | `{"old": <n>, "new": <n>}`, 1-based, `null` on a side the line isn't on. |
| `text` | Markdown: CommonMark with GitHub's tables, strikethrough and task lists. |
| `suggestion` | Replacement for the commented lines, without a final newline. Empty deletes them. |
| `author` | Free string. Empty means you. |
| `created` | RFC 3339. |
| `in_reply_to` | For a reply, the `id` of its thread's first comment. |
| `resolved` | Read from the thread's first comment. |
| `ref` | The integration's id on the host. A comment with one is posted. |
| `anchor` | The lines and their context. See [Anchors](#anchors). |
| `distance` | Lines to the nearest change when written. |
| `url` | The comment on its host. |
| `outdated` | The host marks the thread outdated. |
| `kind` | A general comment's `description`, `review` or `comment`. |
| `label` | Words shown as given, such as `approved`. |
| `branch` | The [branch](#branches) a local thread belongs to. |
| `pending` | On the host but visible only to you. |
| `post_error` | Why the host refused it. |
| `local_only` | Yours, never posted. See [Drafts](#drafts). |
| `host_resolved` | Whether the host has the thread resolved. |
| `moved_from` | Its `id` in the file it came from. |
| `applied`, `replaced` | When a suggestion was applied, and the lines it replaced. |
| `purpose` | On a thread you started on [a decision](viewer.md#decisions-by-an-agent): `fix`, `note` or `question`. On your reply that asks for the fix, `fix`. |
| `finding` | On the first comment of a problem a reviewer found: its `check`, `harm` and `known`, and in `also` who else found it ([findings.md](findings.md)). |

`id`, `text`, `author`, `created` and `resolved` are always present. Other fields are left out when they don't apply, and `null` reads as left out.

### General comments

A general comment is on the review as a whole, such as a pull request's description. It has no `path`, side, lines or anchor, and always a `ref`.

### Anchors

`anchor` holds `lines`, the commented lines on `side`, and up to 2 lines `before` and `after`.

Line numbers go stale, so dffy places a comment by its text, within 1000 lines of `start`:

1. Where `lines` still are.
2. Else where the whole anchor appears exactly once.
3. Else between `before` and `after`, when both are still there in that order, in one place only. `lines` may be there too, with more beside them. If not, they changed: the comment is on what's between now, and says so. With nothing between, they were removed, and the comment is on the line above them, or below at the start of the file.
4. Else where `lines` appear beside the whole `before` or the whole `after`, when that's nowhere else.
5. Else where `lines` appear exactly once, when they have a letter or a digit and neither side's context is left in the file.
6. Otherwise at the end of its file. `--json` and MCP then report it `lost` ([json.md](json.md#annotations)).

Some limits keep a comment off code it isn't about:

- In 3 to 5, `before` and `after` count only with two different words, so a blank line, a brace or an `end` alone is no context.
- In 3, at most twice as many lines as there were, and 8 more, are taken for what they became.
- For lines that start at line 1, the start of the file stands for `before`. The end of the file never stands for `after`, as an anchor may leave that out.

A comment whose lines changed isn't [posted](plugins.md#review-plugins) on what's there now. Only 1 and 2 count for applying its suggestion.

### Versions

Readers ignore unknown fields, and dffy keeps them at the top level and in a comment. An integration prefixes its own fields with its name, such as `github_thread`. New fields keep the version, and changing or removing one bumps it. dffy refuses a file of a version it doesn't know.
