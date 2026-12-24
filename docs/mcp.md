# MCP server

`dffy mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server for coding agents such as Claude Code, Cursor and Zed's agent.

With it, an agent can:

- list what a diff changes and read it a page at a time, as numbered lines of text;
- read and answer review comments ([comments.md](comments.md));
- explain a change to you ([walkthrough.md](walkthrough.md));
- show you what a review found ([findings.md](findings.md));
- drive the viewer you have open.

If your agent has a shell, the CLI and the skill `dffy agents setup` installs work better ([agents.md](agents.md)). Use the server for an agent without one, or in a sandbox that keeps `.git` read-only or blocks Unix sockets (Codex's `workspace-write` mode may), where `dffy comments apply`, `dffy walkthrough apply`, `dffy findings apply` and `dffy ctl` fail. The server runs outside the sandbox.

It speaks over stdio, and serves the repository it starts in, or the one `-C <path>` names, with the comments file `--comments <file>` names, or the repository's.

## Registering it

For example, to add it to Claude Code, run this from the repository:

```sh
claude mcp add dffy -- dffy mcp
```

Cursor reads `.cursor/mcp.json` at the project root, or `~/.cursor/mcp.json` for every project:

```json
{
  "mcpServers": {
    "dffy": {"command": "dffy", "args": ["mcp"]}
  }
}
```

Zed reads its settings file:

```json
{
  "context_servers": {
    "dffy": {"command": "dffy", "args": ["mcp"]}
  }
}
```

If your client starts servers outside the repository, add `-C`: `"args": ["-C", "/path/to/repo", "mcp"]`.

Agents still reach for `git diff` in a shell, mostly when a request mentions commits, and Claude Code can defer MCP tools until the agent searches for them. The skill handles this for an agent with a shell. Otherwise, put this line in the project's `CLAUDE.md`, `AGENTS.md` or equivalent:

```
To see what changed in the current git repository, use dffy tools instead of git diff, git show or git log -p.
```

## Tools

Start with `changed_files`, which stays cheap for thousands of files, or `outline` for a large change. Then read the files that matter with `file_diff`, or a small change whole with `diff`.

`list_comments`, `thread_prompt` and `reply_to_thread` work with review threads. `walkthrough` and `write_walkthrough` read and write the explanation of a change. `add_findings` adds what a review found. `definitions` finds where a name is defined, and the [viewer tools](#viewer-tools) drive your open viewer.

These inputs mean the same in every tool that takes them:

| Input | Meaning |
|---|---|
| `range` | Revisions, as `git diff` takes them: `"main..HEAD"`, `"main...HEAD"`, `"HEAD~3"`, `"v1.0 v2.0"`. One string split at spaces, or an array. |
| `since_checkpoint` | `"latest"` or a number: compares that [checkpoint](git.md#checkpoints) with the working tree, instead of `range`. |
| `path`, `paths` | Relative to the repository root. `paths`, default all, matches whole components (`src` matches `src/lib.rs`, not `srcs/`), without globs. |
| `syntax` | Default `false`. With `true`, the syntax diff classifies files and marks lines, below. |
| `cursor` | The previous page's `next_cursor` ([Paging](#paging)). |

Without `range`, a tool reads the uncommitted changes: `HEAD` against the working tree, untracked files included, or the unstaged changes with `default-diff = unstaged`.

`since_checkpoint` shows what an agent changed since you handed over a review. `changed_files`, `outline`, `file_diff` and `definitions` take it. It's a tool error with `range`, or when the checkpoint doesn't exist.

With `syntax: true`, a file whose changes are only formatting or only moved code says `[formatting_only]` or `[moved_only]`, and its reformatted and moved lines are marked ([Results](#results)).

The config's `renames`, `ignore-all-space`, `ignore-space-change` and `default-diff` apply as for `--json`. When whitespace is ignored, the result says so above the files. `context` and `syntax` come from the inputs, not the config. The disk cache is shared with every other dffy process.

### `changed_files`

Takes `range`, `since_checkpoint`, `paths`, `syntax` (diffs every file of the page by syntax) and `cursor`, plus:

| Input | Default | Meaning |
|---|---|---|
| `counts` | `true` | Count added and removed lines. `false` reads no file content. |
| `limit` | 200 | Files per page, 1 to 5000. |

```
412 files changed in main...HEAD, showing 1-200
R docs/user/guide.md (from docs/guide.md, 100%) +0 -0 (markdown)
M scripts/run.sh +2 -1 (bash) (mode 100644 -> 100755)
M src/lib.rs +15 -22 (rust)
…
More files: next_cursor 9b1f… (pass it as cursor, with the same arguments)
```

The first line counts the whole diff. Each file has its status as `git diff --name-status` writes it (`?` for untracked), its path, its old path and similarity when renamed, its lines added and removed, and its language when dffy knows it. Then come its mode when that changed, `binary` or `too large`, its classification, and what kept the syntax diff from finishing. With `counts: false`, a file has no counts, `binary` and `too large` aren't said, and the language comes from the name alone.

### `outline`

Takes `range`, `since_checkpoint`, `paths` and `cursor`, plus:

| Input | Default | Meaning |
|---|---|---|
| `groups` | all | Any of `code`, `tests`, `docs` and `other`, by the outline's `group` ([json.md](json.md#outlines)). One string split at spaces, or an array. |
| `uses` | `false` | Say who [uses](#uses) each item. |
| `limit` | 50 | Files per page, 1 to 200. |

```
11 files (code) changed in main...HEAD; in other groups: tests 8, docs 8, other 1
M src/cli.rs +15 -22 (rust)
  struct:Global 187-212
    declaration_changed field:Global:review 208
  removed function:review_name old 215-217
  outside, new lines: 12, 889
M src/notes.txt +4 -0
  unlisted: unsupported_language
```

The first line counts the files in the groups asked for, on every page, then those of the groups left out.

Under each file's line, as in `changed_files`, are:

- a line per item, members indented under their type: its mark, `id` and lines ([json.md](json.md#outlines)), with `old` before a removed item's and `(test)` after a test's. A type listed only for its members has no mark;
- the changed lines in no item, the old side's first;
- `parse errors`, naming the sides whose code didn't parse whole;
- `unlisted`, with why there are no items, or `no definition changed`.

A file with more lines than the page has room for ends with how many are left. The next page starts with that file again.

#### Uses

With `uses: true`, an item's line goes on with who uses it, which `--json` never says:

```
  new function:pick_one 5-7; used in src/b.rs function:run; by name in tests/t.rs function:it_picks
  removed function:trim_end old 9-12; moved to src/c.rs 1-4
```

| Text | Meaning |
|---|---|
| `used in` | Changed code that uses the item by the language's rules: a path, then the enclosing item's `id`, or the path alone. |
| `used by name in`, `by name in` | Changed code where only the name matches. At most 20 users are listed in all, other files first. |
| `and more` | More use it than listed. |
| `its name is too common to say who uses it` | Nothing is listed, and more may use it. |
| `or another of its name is` | Other items in the diff have its name and may be meant, and how many. |
| `still used` | The item is removed and changed code still uses it, not counting uses that seem to mean a same-named item that isn't removed. |
| `moved to`, `moved from` | For a `new` or `removed` item, where its other half is, with the same text, kind and container. |

The changed code is the lines the diff adds, plus, for a removed item or one whose declaration changed, the calls on kept lines of the functions the diff changes. Where the language's rules say which item a use means (visibility, an import, a path, `self.`), they decide. Otherwise names are matched, as `definitions` matches them.

An item with no users listed may still have some. Uses that say too little, and uses in code the diff leaves alone, aren't listed. `definitions` with `references: true` searches the whole repository.

Every code file of the diff is read, tests included, whatever `paths` and `groups` say. The result is kept for calls on the same diff, and dropped after 10 minutes without one. A diff that changes over 3000 code files is a tool error.

### `file_diff`

Takes `range`, `since_checkpoint`, `syntax` and `cursor`, plus:

| Input | Default | Meaning |
|---|---|---|
| `path` | required | The file. A renamed file's old path works too. |
| `context` | 3 | Unchanged lines around each change, 0 to 10000. |
| `max_lines` | 400 | Lines per result, across hunks, 1 to 20000. |
| `comments` | `false` | Add the file's review threads, those `list_comments` lists without arguments, after its hunks. All go in a file's first part. |
| `session` | `false` | With `comments`, the threads of the viewer's open review session. |

```
M src/lib.rs +1 -1 (rust)
@@ -11,3 +11,3 @@ impl Counter
11       let step = 1;
12 -     self.count + step
12 +     self.count.saturating_add(step)
13   }
comments:
  9f3c2a71b04e5d18 on new line 12, resolved:
    9f3c2a71b04e5d18 ada, 2026-11-17T10:42:00Z
      This can overflow.
      suggestion, applied:
        self.count.saturating_add(step)
```

Each line starts with its number: in the new version, or for a removed line in the old one. Then come `-`, `+` or a space, a column for the syntax diff's marks (`>` moved, `~` reformatted), and the line's text.

A thread says where it is in this diff: `on new line 12`, with `which changed since then` or `its own lines removed since then` when those aren't the lines it was written on, or `lines not found`. One on the whole file is `on the file`, before the others. One on old lines also says what the diff numbers those that didn't change (`on old line 886, its unchanged lines numbered 887 here`), or `not shown here` when the result has none of them. A thread says `resolved` when it is. Its comments are as [`list_comments`](#list_comments) shows them. Threads with no room in the result are only named, after `no room for`: read each with [`thread_prompt`](#thread_prompt).

A file cut short ends with how many lines are left and the cursor for them:

```
[truncated: 30 more lines; next_cursor 4c0e… (pass it as cursor, with the same arguments)]
```

A directory, or a file the diff doesn't change, is a tool error.

### `diff`

Takes `range`, `paths`, `syntax`, `cursor`, and `context`, `comments` and `session` as `file_diff` does, plus:

| Input | Default | Meaning |
|---|---|---|
| `max_files` | 20 | Files per page, 1 to 200. |
| `max_lines_per_file` | 100 | Lines per file, across its hunks, 1 to 20000. |

A line counts the files and says which are on this page, then each file is as `file_diff` shows it, with an empty line after it. One cut short ends with a cursor for `file_diff`:

```
[truncated: 840 more lines; continue with file_diff, path "big.c", cursor 77aa…]
```

To read the rest, pass both to `file_diff` with the same `range`, `syntax`, `context`, `comments` and `session`.

### `list_comments`

Reads the comments file on every call and never writes it. To write, use [`reply_to_thread`](#reply_to_thread) or `dffy comments apply` ([comments.md](comments.md#writing-dffy-comments-apply)).

| Input | Default | Meaning |
|---|---|---|
| `range` | | The diff to place threads on. |
| `placed` | `false` | Place threads on the uncommitted changes when `range` is left out. |
| `path` | all | Only this file's comments. A renamed file's old path works too. |
| `open`, `resolved` | all | `true` for only open or only resolved threads, `false` for the other. Given both, they must agree. |
| `branch` | current branch | This branch's threads and those on no branch ([comments.md](comments.md#branches)). |
| `all_branches` | `false` | Every branch's threads. Not with `branch`. |
| `session` | `false` | The viewer's open review session, from the file the [session pointer](comments.md#the-session-pointer) names, as the review plugin last wrote it. An error when no session was opened. |
| `limit` | 100 | Comments per page, 1 to 1000. |

- Filters judge a thread by its first comment, so a thread is in or out whole.
- The current branch is read on every call.
- Outside a repository, it's an error without `--comments`. With it, every branch's threads are listed.
- A missing comments file has no comments.
- In a linked worktree whose file hasn't [moved to the shared place](comments.md#moving-from-the-worktrees-file), it reads the worktree's file and never moves it.

```
14 comments, showing 1-2
notice: comments as of 10:42

src/lib.rs:12-14, now :15-17
  9f3c2a71b04e5d18 you, 2026-11-17T10:42:00Z
    This can overflow.
  1b7e94c0d25a6f03 octocat, 2026-11-17T11:03:12Z, posted
    Fixed, thanks.
More comments: next_cursor 5e21… (pass it as cursor, with the same arguments)
```

The first line counts the comments the filters select, on every page. `notice` is the file's, such as that the comments are stale. The rest is the listing of `dffy comments` ([comments.md](comments.md#reading-dffy-comments)). With `session`, a comment also says `draft` (yours, sent on posting) or `private` (kept here) when it isn't posted ([comments.md](comments.md#drafts)).

[General comments](comments.md#general-comments) come first (left out with `path`), then threads by path and first line, file comments first. A thread is its first comment, then replies in order. A page may end mid-thread. The next one then heads the rest with the thread's id.

With `range` or `placed: true`, a thread's heading says where its lines are now in the diff:

- `now :15-17`;
- with `changed since then` or `removed since then`, when those aren't the lines it was written on ([json.md](json.md#annotations));
- `lines not found`.

File comments, and threads on files the diff doesn't change, aren't placed. Placing costs a diff per file on the page with line threads. Without either input, nothing is diffed. Nothing is placed outside a repository, or with `placed: true` when the uncommitted changes can't be diffed. A `range` that can't be diffed is an error.

### `thread_prompt`

Returns one thread as `dffy comments prompt` prints it ([comments.md](comments.md#as-a-prompt-dffy-comments-prompt)), placed on the uncommitted changes. It's read-only.

| Input | Default | Meaning |
|---|---|---|
| `id` | required | Any comment's id in the thread. |
| `session` | `false` | The thread is in the viewer's open review session. |

The prompt is at most 32 KiB unless the thread's own text is longer, and marks each place something was cut. An unknown id is a tool error.

### `reply_to_thread`

Writes a reply, as `dffy comments apply` does. An agent started by the viewer's Fix with agent ([viewer.md](viewer.md#fixing-with-an-agent)) uses it to say what it changed.

| Input | Default | Meaning |
|---|---|---|
| `id` | required | Any comment's id in the thread. |
| `text` | required | The reply, as Markdown. |
| `suggestion` | | Lines to replace the thread's lines, without a final newline. Empty deletes them. |
| `session` | `false` | The thread is in the viewer's open review session. |

```json
{
  "id": "e2a0…",
  "thread": "9f3c…",
  "author": "claude-code"
}
```

- The author is `clientInfo`'s name from `initialize`, without control characters, up to 64 characters. It's `dffy mcp` when there's none, as for every 2026-07-28 client, or when the name reads as `you` ([comments.md](comments.md#who-you-is)).
- The reply is never yours. On a code host's review it shows `private`, and `P` skips it until `A` on its thread makes it yours ([comments.md](comments.md#drafts)).
- A reply starting with `@claude` asks no agent.
- An unknown id is a tool error, and nothing is written.

### `walkthrough`

Reads the [walkthrough](walkthrough.md) of a change. Takes `range`.

```json
{
  "walkthrough": {"what": "…", "pages": […]},
  "author": "claude",
  "gone": null,
  "not_covered": {
    "files": [
      {
        "path": "src/b.rs",
        "kind": "code",
        "lines": 12,
        "rest": ["function:run"]
      }
    ],
    "total_files": 1,
    "also": "imports in 3 files"
  }
}
```

| Field | Meaning |
|---|---|
| `walkthrough` | As `dffy walkthrough show --json` prints it, with lines where they are now. Null when there's none, and then every other field is too. |
| `author` | Whose words they are. |
| `gone` | What it named that isn't there any more and is left out, in words. Null when all of it is. |
| `not_covered` | What no page names. `files` has at most 30 of `total_files`, the code first. `kind` is `code`, `tests`, `docs` or `other`. `rest` is what's left of a file that a page names in part. `also` is what else is left with nothing in it to read. |

The text is the same JSON and, in words, what isn't covered.

### `write_walkthrough`

Writes one as `dffy walkthrough apply` does, in place of the one there is. The viewer you have open shows it.

| Input | Default | Meaning |
|---|---|---|
| `range` | | The change it's of. |
| `what`, `pages` | required | The walkthrough ([walkthrough.md](walkthrough.md#writing-one)). |
| `asked` | | What you were asked for, if you made the change. |

```json
{
  "author": "claude-code",
  "pages": 4,
  "not_covered": {"files": [], "total_files": 0, "also": null}
}
```

- The author is the client's name, as for [`reply_to_thread`](#reply_to_thread). No input sets it.
- It's never said that the author wrote the change. Only the session dffy [asked for one](walkthrough.md#from-the-session-that-made-the-change) can show that, with `dffy walkthrough apply`.
- When a page names something that isn't in the diff, or a text is too long, it's a tool error that lists every problem, and nothing is written.

### `add_findings`

Adds the problems a review found, each a thread on its lines, as `dffy findings apply` does. The viewer you have open shows them.

| Input | Default | Meaning |
|---|---|---|
| `range` | | The change they're in. |
| `findings` | required | A list of them, as in [findings.md](findings.md#the-json), or an empty one. |
| `checked` | | What was checked, as `--checked` says it ([findings.md](findings.md#what-was-checked)). |
| `paths` | | With `checked`, the files and folders that was of, when it wasn't all of the change. |
| `session` | `false` | Adds them to the review session open in the viewer. |

```json
{"author": "claude-code", "added": 2, "there_already": 1, "resolved_before": 0}
```

The author is the client's name, as for [`reply_to_thread`](#reply_to_thread). With anything wrong in any finding, it's a tool error that lists every problem, and nothing is written.

### `definitions`

Finds where a name is defined, as the viewer's [go to definition](viewer.md#go-to-definition) does, in the languages it reads. It needs no viewer and is read-only. Names are matched, then resolved where the asking file's imports say what they mean. A name with several definitions has several candidates, nearest first.

Takes `range` and `since_checkpoint` (without them, `new` is the working tree and `old` is `HEAD`) and `cursor`, plus:

| Input | Default | Meaning |
|---|---|---|
| `name` | required | Letters, digits and `_`. |
| `path` | | The asking file, which ranks the candidates, below. |
| `line`, `column` | | Where the name is used in `path`, 1-based. Needs `path`. |
| `side` | `new` | `new` or `old`. |
| `references` | `false` | Add the lines using the name. |
| `calls_only` | `false` | With `references`, only lines calling it (followed by its arguments, past a Rust macro's `!` or type arguments). |
| `in_diff` | `false` | With `references`, only lines in files the diff changes. |
| `limit` | 100 | Lines using the name per page, 1 to 1000. |

With `path`, its definitions rank first, then what it includes or imports, then its folder or crate. Without it, every definition counts, by path, the first 200. A `path` in another language is a tool error, and so is a version with no file in those languages.

With `line`, what the use names comes first (a local, a parameter, the import), and a renamed import finds what it names. `column` is a byte. Without it, the name's first use in code on the line counts.

```
2 definitions of open in the new version:
src/door.rs:4-9 method in Door, changed in this diff: fn open(&self) -> bool {
src/file.rs:31-40 function, its file changed in this diff: pub fn open(path: &Path) -> File {
3 lines use it in 2 files so far:
src/main.rs:12: door.open();
src/main.rs:20: open(path)
More references: next_cursor 63bd… (pass it as cursor, with the same arguments)
```

The first line counts the definitions found, of which at most 200 are listed, best first. It also says:

- `the index is partial`, and how far it's built. A definition may be missing. Ask again for the full answer;
- `No definition of … found`, and then up to 50 lines using the name follow as `text match`, closest files first. `from the files searched in the time a call has` means asking again could list more.

A `Note:` under it says why the index is kept in memory, when it isn't in the disk cache.

Each definition has:

- its file and lines, 1-based;
- its kind: `function`, `method`, `macro`, `type`, `struct`, `union`, `enum`, `enumerator`, `trait`, `constant`, `static`, `variable` or `module`, and with `line` also `local`, `parameter` or `import`;
- `in` and the type a method or impl item is on;
- `changed in this diff` when the diff changes lines inside it, or `its file changed in this diff`. Past the first few, only the file is looked at;
- its first line.

With `references`, the lines using the name come next, closest files first, from the first 200 files with a use and the first 1000 lines of each. A file's last line listed says how many more it has.

The line above them counts what was found, `so far` until every file was searched with the index whole. Past 200 files it stays `so far`, and the count of files is a lower bound.

In go to definition's languages, uses in comments and strings don't count, nor the line in each definition that names it once its file is indexed.

A text search or a `references` page searches for about 2 seconds per call, and the next call with the same arguments (or its cursor) goes on with the same search.

The first call starts the [navigator helper](navigate.md), which builds the index in the background and keeps it in the disk cache. A helper that can't start or keeps exiting is a tool error, `definitions unavailable: …`.

After 10 minutes without a `definitions` call, the server closes the helper when the next call of any tool starts, and the next `definitions` starts another.

Two paths compared outside git, and a disk cache turned off (`cache = false`, `--no-cache`), are tool errors.

### Viewer tools

These drive the dffy viewer open in the repository's working tree, through the [control API](control.md). They never start one. With no viewer there, each returns a tool error (`No dffy viewer is running in /path/to/repo: ask the user to open dffy there; …`). With several, the error lists them.

| Tool | Input | Result |
|---|---|---|
| `open_in_viewer` | `path` (required), `line` (1-based), `side` (`new` or `old`, default `new`) | `{"view","path","line","side","listed"?}` once the file shows, below. |
| `focus_thread` | `id`, any comment's id | `{"view","thread","path","focused"}`. `thread` is the first comment's id. `focused` is false until the thread's place has loaded. |
| `viewer_selection` | none | `{"view","selection"}`, with `selection` `{"path","side","start","end","text"}` or null. |
| `apply_suggestion` | `id`, a comment with a suggestion or any in its thread | `{"view","thread","comment","path","start","end","lines"}` once written, as `comments/applySuggestion` answers. |

The text result says what happened, such as `The viewer shows src/lib.rs at line 42.`, and adds `It isn't in the diff, so it shows whole at the new side.` for a file outside the diff. For `viewer_selection`, it gives the place and the lines.

#### `open_in_viewer`

A file outside the viewer's diff opens whole at `side`, with `"listed":false` ([control.md](control.md#files-outside-the-diff)).

It's a tool error when:

- there's no file at that path and side;
- the file doesn't have that line;
- the viewer is still listing files (ask again).

#### `apply_suggestion`

Replaces a thread's lines in the working tree with a suggestion, as `s` does in the viewer ([viewer.md](viewer.md#applying-a-suggestion)). It uses the suggestion of the comment `id` names, or else the thread's last one. The result is an unstaged change you see at once and can discard.

It's a tool error, and nothing is written, when:

- the lines changed since the suggestion was written;
- the viewer's diff is neither the working tree's nor a review's;
- the file's diff isn't loaded yet (call `open_in_viewer` first);
- the thread is on the old version's lines;
- the review is someone else's and isn't checked out;
- the suggestion is already applied (`this suggestion is applied already`). Unlike `s`, it never takes one back;
- the viewer is asking an agent, which may have this server and is meant to only read.

## Results

Every call answers with text in `content`.

`changed_files`, `outline`, `file_diff`, `diff`, `list_comments`, `thread_prompt` and `definitions` answer with nothing else, and have no `outputSchema`. For the same changes as JSON, run `dffy --json` ([json.md](json.md)).

The other tools also return the object shown above as `structuredContent`, as their `outputSchema` says.

With `syntax: true`, the text of `file_diff` and `diff` explains the marks above the files:

```
marks after the sign: > moved, ~ reformatted (the code wasn't edited)
M spacing.c +1 -1 (c) [formatting_only]
@@ -1,3 +1,3 @@
1   int x = 1;
2 -~int y = 2;
2 +~int  y=2;
3   int z = 3;
```

## Paging

Long results come in pages. A page with more after it ends with a `next_cursor`. Pass that back as `cursor`, with the same arguments, until there's none. Every page holds at least one line or file, so you always reach the end.

- `changed_files`, `outline` and `diff` list files in printed output's order (git's path order, renames paired).
- `file_diff` and `diff` cut a long file at a hunk, or a large hunk at a line. A cut hunk's `@@` line describes the lines it holds. Read in order, a file's parts hold each line once.
- `limit`, `max_files` and the line limits may change between pages. Other arguments may not.

A cursor stops working when the diff changes. It's refused with a tool error when:

- the arguments differ;
- a revision names another commit;
- a file joins or leaves the list;
- for `file_diff` and an `outline` page inside a file, what it says of that file changes;
- for `list_comments`, a comment is added or removed.

Call again without `cursor` to start over.

## Limits

| Limit | Value | Over it |
|---|---|---|
| Hunks per file in a result | 40KB of text past the first line | The file is cut there, as for `max_lines`. A single longer line comes whole. |
| A file's hunks and threads together | 46KB of text | The threads with no room are named, the first 50 of them. |
| Files per `diff` result | 40KB of text past the first file | The remaining files move to the next page. |
| Files per `changed_files` result | 40KB of text | The rest moves to the next page. |
| Lines using a name per `definitions` result | 40KB of text, with the definitions | The rest moves to the next page. |
| Comments per `list_comments` result | 40KB of text past the first comment | The rest moves to the next page. A single longer comment comes whole. |
| Items per `outline` result | 32KB of their JSON | The rest moves to the next page. |
| Code files for `outline` with `uses` | 3000 | A tool error. |
| Files per page | `limit` (at most 5000, or 200 for `outline`), `max_files` (at most 200) | `next_cursor`. |

The [limits of `--json`](json.md#limits) apply too.

## Protocol

| Topic | Behavior |
|---|---|
| Versions | Revision 2026-07-28, where every request carries its version in `_meta`, and the `initialize` handshake of 2025-11-25 and 2025-06-18. After `initialize`, requests are served as the agreed revision. |
| Unsupported version | Error -32022, listing the versions served. |
| Methods | `server/discover`, `initialize`, `ping` (handshake revisions only), `tools/list`, `tools/call`. |
| Tool errors | Bad arguments, unknown revisions and stale cursors return `isError: true` with a message the model can act on. |
| Unknown tool | Protocol error -32602. |
| Ordering | One request at a time, in order. |
| Cancelling | A request `notifications/cancelled` names before it's answered gets no answer. An `outline` reading `uses` stops. Anything else runs to its end. |
| Shutdown | Exits when stdin closes. |
| Logging | Only protocol messages go to stdout. |
