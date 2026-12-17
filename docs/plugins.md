# Plugins

Plugins are programs that dffy starts and talks to over stdin and stdout. This page covers finding them, choosing which ones dffy uses, and the three protocols, for users and for plugin authors.

| Kind | Program | Does |
|---|---|---|
| [Renderer](#renderer-plugins) | `dffy-render-<name>` | Draws a file in its rendered form. |
| [Review](#review-plugins) | `dffy-review-<name>` | Keeps review comments in step with a code host. |
| [Agent](#agent-plugins) | `dffy-agent` | Asks a coding agent about a review thread. |

Plugins are experimental, and their protocols and settings may change.

## Where dffy finds plugins

The plugins built in this repository come with dffy: `dffy-render-markdown`, `dffy-render-mermaid`, `dffy-review-github` and `dffy-agent`. Each is a program of its own that speaks the same protocol as any other plugin. A release puts them in the `dffy-plugins` folder beside the `dffy` binary, and every way to [install](install.md) dffy from a release installs them.

dffy looks for a plugin in two places, in order:

1. The `dffy-plugins` folder beside its own executable. When `dffy` is a link, as Homebrew's is, the folder is beside the file the link leads to.
2. Each absolute directory of `PATH`. Empty and relative entries are skipped, so the repository being viewed can't supply a plugin.

The first copy found is the one that runs. A plugin that came with dffy is always the version released with it, even with an older copy on `PATH`. Plugins of your own go on `PATH`.

`dffy doctor` lists every plugin found, where it is, each other copy that isn't used, and which ones are off.

### Choosing plugins

Every plugin found is used. The `plugins` setting lists the only ones dffy uses, by name:

```
plugins = markdown mermaid
```

A plugin's name is what follows its kind's prefix: `markdown` for `dffy-render-markdown`, `github` for `dffy-review-github`, as the `render` and `review` settings name them, and `agent` for `dffy-agent`. The list covers your own plugins too.

dffy acts as if a plugin left out weren't installed. A renderer it leaves out renders nothing. A review plugin it leaves out adds no command, such as `dffy pr`, and plain `dffy` doesn't ask it for the branch's review, even when `review` or `--review` names it. Nothing offers to ask an agent without the agent plugin, and a key that asks one says `dffy-agent is off in plugins`. `dffy doctor` shows the plugins left out as off, and warns about a name that no plugin found has.

## Renderer plugins

A renderer draws a file in its rendered form, such as Markdown with its headings, lists and tables, or CSV as rows of cells. dffy sends it both sides of a changed file and gets back each side as blocks of styled lines. dffy diffs those blocks, and the viewer then works as on any diff:

- Changed blocks are tinted, and an edited paragraph shows the words that changed.
- A moved block is marked moved (`»`).
- `n`/`N` go between changed blocks, `/` searches the rendered text, and `x`/`X` reveal unchanged blocks.

### Enabling a renderer

1. Pick a renderer. Two come with dffy:

   | Plugin | Draws |
   |---|---|
   | `dffy-render-markdown` | Markdown files, with ```` ```mermaid ```` fences drawn as diagrams. |
   | `dffy-render-mermaid` | Mermaid files (`.mmd`, `.mermaid`): [flowcharts and sequence diagrams](#the-mermaid-plugin) drawn in text. |

   A renderer of your own goes on `PATH` ([Writing your own](#writing-your-own)).

2. Map file types to it by extension in the config file:

   ```
   render = md:markdown
   ```

   Each pair is `extension:name`, and the name picks the program `dffy-render-<name>`, found as [above](#where-dffy-finds-plugins). Separate pairs with spaces. `render = md:markdown markdown:markdown` also covers `.markdown` files, and `render = md:markdown mmd:mermaid mermaid:mermaid` adds Mermaid files.

3. Press `r` on a file of that type in the viewer, and `r` again to go back to the lines. The status bar says `rendered` while it's on.

   dffy remembers the choice (`rendered` in the state file). It applies to every file whose type has a renderer. Other files keep their lines.

`dffy doctor` lists each configured renderer and whether its program is found, with `!` when it isn't.

In the rendered view:

- Lines wrap between words whatever the `wrap` setting says, since renderers leave a paragraph on one line. A word wider than the pane breaks after a hyphen or slash, or wherever it must.
- The gutter numbers each block with the source line it starts on. Hunk headers (`@@ -a,b +c,d @@`) and `⋯ N unchanged lines` count source lines too, including the blank lines between blocks.
- A copy (`v`, `y`, or a mouse drag) holds the source of every selected block, not the rendered text.
- `e` opens the editor at the source line of the block at the top.

When a file can't be rendered, its lines show and the status bar says why:

- No renderer handles its type.
- The program isn't found.
- The renderer failed.
- The file is binary, too large, or not UTF-8 text. dffy never sends such a file.

A diff piped to dffy has only its hunks, so there's nothing to render.

### The Mermaid plugin

`dffy-render-mermaid` draws a Mermaid file's diagram with box characters, so its diff reads as a diagram. A file holds one diagram. The Markdown plugin draws ```` ```mermaid ```` fences the same way.

- **Flowcharts** (`graph`, `flowchart`; `TD`/`TB`, `BT`, `LR`, `RL`):
  - Nodes with their labels, in shapes for `[rect]`, `(round)`, `([stadium])`, `((circle))`, `[[subroutine]]`, `[(cylinder)]`, `{diamond}`, `{{hexagon}}`, `>flag]` and `[/lean/]`. Any other shape is a box.
  - Edges `-->`, `---`, `-.->`, `==>`, `--o`, `--x`, `<-->` and `~~~` (spacing only). Labels with `-->|text|` or `-- text -->`. Chains (`A --> B --> C`) and groups with `&`.
  - An edge from a node to itself shows as `↻` in the node.
  - `subgraph … end` is a titled frame. A frame that would overlap another frame or a node outside it is left out, and a line under the drawing lists its nodes instead.
  - `classDef`, `class`, `style`, `linkStyle` and `click` are skipped. An edge to a subgraph goes to a node with the subgraph's name.
- **Sequence diagrams** (`sequenceDiagram`):
  - A lifeline per `participant` or `actor`, with `as` aliases. An actor's box has round corners.
  - Messages `->`, `-->`, `->>`, `-->>`, `-x`, `--x`, `-)`, `--)`, `<<->>` and `<<-->>`. A message to oneself is a loop. `autonumber` works.
  - Notes `left of`, `right of` and `over` one or two participants.
  - `loop`, `alt`/`else`, `opt`, `par`/`and`, `critical`/`option` and `break` as titled frames.
  - `activate`, `deactivate`, `box` groups and `rect` highlights are skipped.
- **Anything else** shows as its source lines, a block per line, so its diff is a line diff. So does a diagram that doesn't parse, and one past the size limits:

  | Diagram | Limit |
  |---|---|
  | Flowchart | 300 nodes, 600 edges, 100 subgraphs, or 3000 nodes and edge bends |
  | Sequence diagram | 60 participants or 2000 statements |
  | Any | a drawing over a million characters |

  Node ids are letters, digits and `_`. An id with `-` or `.` doesn't parse.

How a changed diagram shows:

- A flowchart is one block. When it changes, the old and new drawings show side by side, with changed words emphasized. An edge label edited within the room it had changes only its own line. An edit that needs more room, such as a longer node label, moves what's beside or after it, and those lines show as changed too.
- A sequence diagram is a block per statement: the participants, each message, each note, and each frame's top, divider and bottom. An added or edited message shows alone. A message long enough to widen a column also changes every arrow that crosses that column.

The plugin fits diagrams to the pane's width by wrapping labels and messages. A diagram that's still wider keeps its width, and dffy wraps its lines.

### The renderer protocol, version 1

A renderer is an executable named `dffy-render-<name>`. dffy runs it with no arguments, writes one JSON request to its stdin and closes it, then reads one JSON answer from its stdout.

#### The request

```json
{
  "version": 1,
  "path": "docs/README.md",
  "old": "# Title\n\nOld text.\n",
  "new": "# Title\n\nNew text.\n",
  "width": 72,
  "background": "dark"
}
```

| Field | Meaning |
|---|---|
| `version` | The protocol version, `1`. |
| `path` | The file's path in the repository. |
| `old`, `new` | The two sides' whole text, or `null` for a side that doesn't exist (an added or deleted file). |
| `width` | Roughly the columns a pane has for text. Wrap tables and other wide blocks to it. |
| `background` | `dark` or `light`, the terminal's background, for renderers that pick colors. |

#### The answer

```json
{
  "version": 1,
  "old": [
    {"kind": "heading", "source": [0, 1], "lines": [[{"text": "Title", "style": ["heading"], "level": 1}]]},
    {"kind": "paragraph", "source": [2, 3], "lines": [["Old text."]]}
  ],
  "new": [
    {"kind": "heading", "source": [0, 1], "lines": [[{"text": "Title", "style": ["heading"], "level": 1}]]},
    {"kind": "paragraph", "source": [2, 3], "lines": [["New ", {"text": "text", "style": ["bold"]}, "."]]}
  ]
}
```

`old` and `new` are each a list of blocks, or `null` when the request's side was `null`. A block is a piece of the document that only changes whole: a heading, a paragraph, a list item, a table row.

| Block field | Meaning |
|---|---|
| `kind` | A word for what it is (`heading`, `paragraph`, `list-item`, `code`, `table-row`...). Any word works. It's part of the block's identity. |
| `source` | `[start, end]`, the 0-based lines of that side's text the block comes from, `end` excluded. It must lie within the side's lines. An empty range (`[n, n]`) is a block drawn from no source line, such as the blank line between two blocks. It gets no line number and is never marked moved. Make that blank line a block of its own, not the last line of the block before it. Otherwise adding a block after that one changes it too. |
| `lines` | The block's lines on screen, each a list of spans. A span is a string, or an object with `text`, a `style` list and, for a link, its `url`. No span may hold a line break. |
| `language` | Optional, for a code block: the language of its text (`rust`, `py`, `sh`). dffy highlights it with its own highlighter when it knows the language. |

Span styles are names:

| Style | Drawn as |
|---|---|
| `bold`, `italic`, `underline`, `dim` | That attribute. |
| `code` | The theme's string color. |
| `link` | Underlined, in the theme's function color. Give the target in the span's `url`. |
| `heading` | Bold. With the span's `level` 1 also underlined, and levels 1 and 2 in the theme's keyword color. |
| `syntax-<role>` | A theme's syntax color: `syntax-keyword`, `syntax-string`, `syntax-comment`, `syntax-function`, `syntax-type`, `syntax-number`, `syntax-constant`, and the other roles in [themes.md](themes.md). |

- Unknown names and fields are ignored.
- Escape sequences aren't interpreted. Text is drawn as text, with control characters shown escaped.
- To fail, answer `{"version": 1, "error": "what went wrong"}`. dffy shows the message whatever the exit status. Any other answer counts only from a renderer that exits with status 0.

#### How dffy diffs blocks

- **Identity:** a block's `kind`, its words with each one's style and link target, and its `source` lines, ignoring trailing whitespace.
- **Diff:** dffy diffs the two lists of identities with its line diff. A block is unchanged only when its source is. How the rendered text is spaced or wrapped doesn't count.
- **Changed blocks** are removed or added whole.
- **Pairing:** within each run of changed blocks, a removed block pairs with an added block of the same kind whose text is similar enough. The test is the one that pairs edited lines in a line diff.
- **Word emphasis:** in a pair, a word whose text, style or link target changed is emphasized.
- **Moved:** a changed block whose identity is also among the other side's changed blocks is marked moved.

#### Versions

- Both the request and the answer carry `version`.
- dffy refuses an answer in a version it doesn't speak, and shows the lines with a note. A renderer should answer a request in a version it doesn't speak with an error.
- Unlike the review protocol, this one isn't experimental. Renderers are written outside this repository, so it doesn't change in place ([design.md](design.md#protocols)). A change that would break existing renderers bumps the version. New optional fields and new style names don't.

### Writing your own

A renderer can be written in any language. It reads all of stdin, renders each side that isn't `null`, and prints the answer.

- Blocks are the unit of change. Make each one as small as one change a reader would notice: a paragraph, an item, a row. A whole table as one block shows a one-cell edit as the whole table replaced.
- Leave paragraphs on one line. dffy wraps them, and word emphasis works best on a paragraph diffed as one line. Wrap only what has its own layout, like tables, to `width`.
- Answer within 500ms ([Timeouts and failures](#timeouts-and-failures)).
- Point `source` at the right lines. Copies and `e` use it.

This renderer shows CSV files as rows of cells. Save it as `dffy-render-csv`, make it executable, put it on `PATH`, and add `render = csv:csv` to the config:

```python
#!/usr/bin/env python3
"""dffy renderer for CSV: each row a block, cells between bars, the
header row bold. Assumes one row per line (no quoted line breaks)."""
import csv, io, json, sys

def blocks(text):
    if text is None:
        return None
    out = []
    for n, row in enumerate(csv.reader(io.StringIO(text))):
        line = []
        for i, cell in enumerate(row):
            if i:
                line.append({"text": " │ ", "style": ["dim"]})
            line.append({"text": cell, "style": ["bold"]} if n == 0 else cell)
        out.append({"kind": "row", "source": [n, n + 1], "lines": [line]})
    return out

request = json.load(sys.stdin)
if request.get("version") != 1:
    print(json.dumps({"version": 1, "error": "this renderer speaks protocol 1"}))
    sys.exit(1)
print(json.dumps({"version": 1, "old": blocks(request["old"]), "new": blocks(request["new"])}))
```

`plugins/markdown` is a fuller example in Rust, on pulldown-cmark. It draws lists with bullets and numbers, quotes with a `│` bar, tables with box characters wrapped to the width, links underlined, images as `[image: alt]`, HTML dim, and Mermaid fences through the Mermaid plugin's library. `plugins/mermaid` lays out graphs itself, with no dependency beyond JSON and character widths.

### Performance and safety

#### When renderers run

- Without a `render` setting, nothing about renderers happens.
- With one, dffy looks for a renderer's program only when a file of its type is about to show rendered: when you press `r`, or when such a file comes up with the rendered view remembered as on.
- dffy keeps the answer for the session.

#### The viewer never waits

- A renderer runs in the background. The file's lines show until its rendering arrives.
- Moving to another file, pressing `r` again or quitting stops a running renderer and every process it started.

#### Timeouts and failures

- A renderer that takes longer than 500ms is killed with every process it started. The file keeps its lines, with a note.
- The same happens when a renderer crashes, prints something that isn't a valid answer, or answers in another protocol version.
- dffy doesn't retry a failed file until the file changes or `r` turns rendering on again.

#### Caching

dffy keeps answers in its disk cache (`cache`), so reopening a file doesn't run the renderer again. The key covers:

- the renderer's name, and its program's modification time and size, so replacing the program invalidates its answers
- both sides' contents
- the width and the background

#### What can run

- Only programs you installed run, and only `dffy-render-<name>` for a name your config lists.
- Names are lowercase letters, digits, `-` and `_`, so the setting can't point at another path.
- Relative or empty `PATH` entries are skipped, so the repository being viewed can't supply a renderer.
- stderr is discarded, since it would land on the viewer's screen.
- Answers over 64MB are refused.

## Review plugins

A review plugin connects the [review comments](comments.md) to a code host: GitHub, GitLab, Gerrit, or anything else that holds reviews. The plugin talks to the host, and dffy never touches the network.

dffy runs one plugin process in the background for as long as it shows the repository ([the protocol](#the-review-protocol-version-1)). dffy keeps the review's comments file. It sends each request what it needs of the comments and writes what the plugin sends back. The plugin never prompts or draws. dffy shows its progress and errors.

### Enabling one

1. `dffy-review-github` comes with dffy. It needs the GitHub CLI, [`gh`](https://cli.github.com), logged in with `gh auth login`. dffy doesn't install gh. Without it, `dffy pr` says so and how to install it (`brew install gh` with Homebrew).

2. Open a review with the plugin's command: `dffy pr <number>` for dffy-review-github, or `dffy pr` for the current branch's. [viewer.md](viewer.md#code-host-reviews) covers reviewing it.

With `review` unset, or `review = auto`, dffy uses the only `dffy-review-<name>` program it [finds](#where-dffy-finds-plugins). One you installed, on `PATH`, is used over dffy-review-github, which comes with dffy. A copy on `PATH` of a plugin that comes with dffy doesn't count as yours. With several of yours, or several that came with dffy and none of yours, it uses none, and `dffy doctor` lists them. `dffy doctor` says which plugin is used over which. `review = <name>` picks one, `review = none` turns review plugins off, and `--review <name|auto|none>` does either for one run. The flag wins over the config.

`dffy doctor` lists the review plugin in use, whether its program is found, the command it adds, and the plugin's own checks under it, with `!` for each that fails. For dffy-review-github the checks are whether `gh` is installed and logged in.

### The review command

The plugin names the command in its `initialize` answer: `dffy pr` for dffy-review-github, perhaps `mr` for a GitLab plugin. dffy adds the command only while there's a review plugin and it names one. Otherwise `dffy pr` reads `pr` as a revision, and plain `dffy` doesn't ask for the branch's review.

The plugin's words appear wherever dffy names what it reviews: the noun ("pull request", "pull requests") in the command's help, the command panel and the picker, the short form and id prefix in labels (`PR #7`), and its events in the post dialog. Everything else, from opening a review to posting it, is dffy's.

- dffy refuses a command that isn't lowercase letters, digits and `-` starting with a letter, or that's one of its own subcommands or their aliases (`diff`, `show`, `config`, `doctor`, `help`…). `dffy doctor` says why there's no command.
- When the arguments could name the command (help, or a first word that isn't a dffy subcommand and could be a command name), dffy starts the plugin for its `initialize` before reading them, and stops it once answered. Otherwise the viewer asks once its first frame is out, without waiting. Other runs ask only when they use the plugin.
- Under `auto`, dffy looks for the plugin at those same moments, and printed output never looks. The names it finds are cached on disk (`cache`), keyed by the directories it looks in and each one's modification time, so a later run costs a look at each directory. Adding, removing or renaming a program in one lists them again. `dffy doctor` always lists them again.
- The answer is cached on disk (`cache`), keyed by the plugin program's path, modification time and size. Replacing the program asks again, and every `initialize` dffy sends refreshes the entry.
- A failure, or no answer within 2 seconds, is cached too, as why there's no command. When the command's word is then read as a revision, the error names the plugin.
- `dffy doctor` always asks again, and caches what it's told.

### dffy-review-github

`dffy-review-github` reviews a GitHub pull request in dffy, through `gh` and git. [review-github.md](review-github.md) covers how it opens, imports, posts and watches a PR, and what it keeps.

### The review protocol, version 1

The protocol is experimental and may change. It knows nothing of any host. The plugin names its reviews, events, labels and groups, and dffy draws them.

**Designed for.** Each message is checked against these before it's added or changed:

- GitHub pull requests, through `gh`: a pending review that a submitting event sends, threads resolved by id, and whether you opened it as the session's `yours`.
- GitLab merge requests, through `glab`: draft notes that a submitting event publishes together, discussions resolved by id, an approval as an event, and its author against the user signed in as `yours`.
- Gerrit changes: a patch set as the session's head, and a newer one as `head/moved`. Drafts published with a reply. Comments ported from older patch sets, placed by their anchors. Votes on several labels, which a session names and a `post`'s answer repeats once it changed one. A thread resolved by a reply that says so, which the plugin sends from `resolves`. The change's owner as `yours`.
- A review with no host, kept in the repository: no `url`, no `watch`, no `checks`, its own `detect` and `list`, and `yours` left out or set as the plugin knows.

[design.md](design.md#designed-for) has how [the checks](#the-checks) map onto GitLab and Gerrit.

**Program.** An executable named `dffy-review-<name>`, found as renderers are ([Where dffy finds plugins](#where-dffy-finds-plugins)). Names are lowercase letters, digits, `-` and `_`.

**Framing.** [JSON-RPC 2.0](https://www.jsonrpc.org/specification) over the plugin's stdin and stdout, one message per line: a JSON object with its line breaks escaped as JSON escapes them in strings, then `\n`. Lines instead of `Content-Length` headers let any language read messages with its line reader, a shell script included. Requests carry an `id` (dffy's are numbers) and get one answer each, a `result` or an `error`. Notifications carry no `id` and get no answer. stderr isn't shown, except that its last line goes in dffy's message when the process exits.

**Lifecycle.**

- **One process per repository.** The viewer starts the plugin on first use, after its first frame: to look for the branch's review, to open one, or for "Open review…". `dffy pr` starts it before the viewer, which takes it over, so opening a review costs one process start.
- **No terminal.** dffy starts it in the root of the working tree, in a session of its own, so a passphrase or password prompt fails instead of reaching the screen. The session is also its process group, which dffy kills when it quits.
- **`initialize` first.** Requests made before its answer wait for it. A plugin that answers it with an error, or writes anything but a JSON object before answering, is refused. Its requests fail saying why, and it isn't started again.
- **Crashes.** When the process exits otherwise, its unanswered requests fail with how it exited. dffy restarts it after 1 second, then 2, 4, 8 and 16 for crashes in a row, so at most 5 times in a row. A process that ran a minute starts the count over. The new process is told again which review dffy shows, whether it shows the review's checks and whether you're idle. Requests the old one was running aren't resent: a `post` resumes at the next `P`.
- **Quitting.** dffy sends `shutdown` and `exit`, then kills the process group without waiting. While a `post` runs, the second quit or a signal cancels it, and dffy waits up to 30 seconds for it to end. The plugin stops between drafts, so what it posted gets its refs.
- **Short sessions.** dffy also starts the plugin just for `initialize`, when it needs the naming and the cache has none ([The review command](#the-review-command)), and for `dffy doctor`. These run wherever dffy runs, in a repository or not, and are killed once answered or after 2 seconds (`initialize`) or 3 (`doctor`). `dffy doctor` runs both side by side with the agent plugin's `doctor` and its own checks. One that runs out of time says it didn't answer.

**Environment.** dffy passes its environment on, with `DFFY` set to the path of the dffy that started the plugin.

**Messages.**

| Message | Kind | When |
|---|---|---|
| `initialize {protocol, client}` | request | First. `client` is `{"name":"dffy","version":"…"}`. |
| `list` | request | The review command without an id, and "Open review…" in the command panel. |
| `detect` | request | Plain `dffy` on a branch, without revisions or paths, once the plugin has initialized. The viewer doesn't wait for the answer. |
| `prepare {id, known}` | request | The review command with an id, and a review picked from the list. |
| `pull {id, known}` | request | `p`. |
| `dryRun {id, drafts, resolves}` | request | While there are drafts and no post runs: a moment after your drafts change, and after a `prepare`, `pull` or `post` ends. Also as the `P` dialog opens, when the last answer is older than the drafts. |
| `post {id, event, labels, summary, drafts, resolves}` | request | `enter` in that dialog. When they go, dffy first moves the local review's drafts shown on the review into the review's comments file. |
| `doctor` | request | `dffy doctor`. Never cached. |
| `shutdown` | request | On quit. The answer, `null`, comes once every running request is answered. |
| `exit` | notification | After `shutdown`. The plugin exits. |
| `$/cancelRequest {id}` | notification | Opening another review or updating cancels a running `prepare` or `pull`. The quit or signal that stops a `post` cancels it. dffy also cancels a request it ends before the plugin answers: one whose `session` it can't take, whose operations it can't write, or whose answer nothing waits for any more. |
| `watch {id}` | notification | To a plugin that watches: the review dffy shows, `null` for none. Sent again to a process started after a crash. |
| `checks/watch {id}` | notification | To a plugin that has [checks](#the-checks): the review whose checks dffy shows, `null` once it doesn't. Sent again to a process started after a crash. |
| `idle/changed {idle}` | notification | To a plugin that watches or has checks: `true` after 10 minutes without a key on a review, `false` at the next key. |
| `session {request, session}` | from the plugin | During `prepare` or `pull`: the review's [session](#the-session), as soon as its commits are in the clone. dffy opens it at once. |
| `progress {request, progress}` | from the plugin | How far a request got, done of all: `100/312`. The status bar shows it. |
| `comments/apply {request, ops}` | from the plugin | Operations for the review's comments file ([Comments](#comments)). Applied until the plugin answers `request`, even after dffy ended it, and ignored after. |
| `head/moved {id, head}` | from the plugin | The review's head on the host, when it isn't the session's, or no longer. dffy says there are new commits, `p` to update. |
| `comments/changed {id}` | from the plugin | The review changed on the host since its comments were imported. dffy says there are new comments, `p` to update. |
| `checks/changed {id, head, checks, merge, error}` | from the plugin | How the review's [checks](#the-checks) stand: once after each `checks/watch` that names it, then as they change. |
| `log {message}` | from the plugin | Words for the status bar, such as why watching failed. |

**Concurrency.**

- dffy drops a push about a review it doesn't show.
- Of `prepare`, `pull` and `post`, one runs at a time. `list`, `detect` and `dryRun` run beside them.
- A `prepare` or `pull` replaces the one running, cancelling it.
- Nothing starts while a `post` runs, and a `post` is refused while a `prepare` or `pull` runs, since both write the review's comments.
- dffy holds a lock on the review from reading a `post`'s drafts until the post ends, so a second viewer's `post` of the same review is refused before it reaches its plugin. A plugin should still refuse a `post` while another runs for the same review, as dffy-review-github does.
- A plugin should answer requests on threads of their own, so a `dryRun` answers while a `prepare` downloads. It should stop a cancelled request where it can, and answer it with error `-32800`.

**Answers.** The examples are dffy-review-github's.

`initialize` answers [the description](#the-description), at once and from nothing but the plugin itself.

`list`:

```json
{"reviews":[{"id":"7","title":"Spell out five","author":"octocat","url":"https://github.com/acme/widgets/pull/7","head_ref":"five","reason":"current_branch"}]}
```

- Each review has an `id` and an optional `label`, as a session does.
- `reason` is `current_branch`, `review_requested` or `mine`. dffy titles these and lists them first, in that order.
- A review listed for another reason may carry a `group`, the title it's listed under. Groups come in the order they first appear, and a review without one goes under `Other`.
- Each review should be listed once.
- dffy counts your drafts in each review's comments file itself.

`detect` answers `{"review":{…}}` with the session of the open review of what's checked out, or `{"review":null}`. That's the branch's review, or whichever the host ties to the commit, as Gerrit does by its Change-Id. It runs on every start of `dffy`, so it should answer from what the plugin keeps when it can. When it names a review, dffy prepares it and keeps showing what plain `dffy` shows, with the review's comments and status. The whole review (`--merge-base <base>` against the working tree) is a command away.

`prepare` sends a `session` notification, then `progress` for each page of threads written (threads so far, of all of them), and answers `{}` once the threads are in. When it answered the session from what it kept and the head turns out not to be the host's, it pushes `head/moved`. When the host says otherwise of what the session told, on the same head, such as whose it is (`yours`), it sends the session again, and dffy takes the last one. `pull` does the same after fetching the head, with a session on the new head.

`dryRun` answers `{"drafts":[…]}`, a [plan](#a-plan) for each draft in the order they came. It sends and writes nothing. dffy counts the plans, what's pending on the host and the resolves waiting itself.

`post` sends `progress` for each draft, then answers:

```
{"unposted":[…],"posted":9,"failed":3,"pending":4,"url":"https://github.com/acme/widgets/pull/7#pullrequestreview-2001","last_reviewed_head":"<commit>"}
```

`unposted` holds a plan for each draft not posted, all `skip`. The counts follow, and the review's `labels` when the post changed a vote ([The post request](#the-post-request) has every field). With no drafts and an event that `submits`, it submits what's pending on the host.

`doctor`:

```json
{"checks":[{"name":"gh","ok":true,"detail":"gh version 2.62.0","brief":"gh 2.62.0"},{"name":"auth","ok":false,"detail":"not logged in"}]}
```

| Check field | Meaning |
|---|---|
| `name` | A short name for what the plugin needs. |
| `ok` | Whether it's fine. |
| `detail` | A line saying what was found. |
| `info` | Optional. `true` on a check that's fine but only notes something. `dffy doctor` marks it `·` rather than `✓`. |
| `brief` | Optional. The few words `dffy doctor` folds into the plugin's one row, in place of `detail`: `review  github · gh 2.62.0 · logged in as octocat`. |

`dffy doctor --verbose` shows each check on its own line with its `detail`. The plugin should answer within 3 seconds. Otherwise dffy says it didn't answer and shows none of its checks.

**Errors.** A request that fails answers with JSON-RPC's `error`: `{"code":…,"message":"…","data":…}`. dffy shows the message.

| Code | Meaning |
|---|---|
| `-32601` | A method the plugin doesn't have. dffy says the plugin doesn't know the request and may be older than dffy. |
| `-32602` | A request the plugin can't take, such as an unknown event or an id that isn't one of its own. |
| `-32800` | Cancelled. |

- `data`, when there is one, says what was done before the failure, in the result's shape. A `post` stopped midway says what it posted.
- An error after a `session` notification leaves the session good, since the code is in the clone. It says what's missing, such as the threads, and the viewer stays open. Before a session, the review command exits with the error.

**Compatibility.**

- `initialize` names the protocol both ways. dffy refuses a plugin that speaks another, and dffy-review-github refuses a dffy that speaks another. Each says which it speaks.
- Both sides ignore fields and notifications they don't know. A request a plugin doesn't have answers `-32601`.
- A plugin that can't initialize adds no command and isn't asked for the branch's review, and `dffy doctor` says so. One without `doctor` shows no checks of its own.
- While the protocol is experimental, it changes in place, without a new version number. dffy and the plugins in this repository change with it.

#### Comments

dffy keeps each review's comments file ([comments.md](comments.md#where-the-file-is)). The plugin never reads or writes it. A request carries only what it needs of the file, as dffy read it when it sent the request.

**The plugin's fields.** A comment from a host may hold fields of the plugin's own beside dffy's, prefixed with the plugin's name, such as dffy-review-github's `github_thread`. dffy keeps them and hands them back wherever a request names that comment: in `known`, in a reply's `in_reply_to`, and in `resolves`.

**`known`**, in `prepare` and `pull`: an entry for each comment that has a `ref`, for the plugin to merge what it imports. It's empty while dffy has no file for the review.

```json
{"ref":"github:PRRC_kwDOA","anchored":true,"pending":true,"github_thread":"PRRT_kwDOA"}
```

| Field | Meaning |
|---|---|
| `ref` | The comment's. |
| `anchored` | `true` when it has its lines and anchor. An import that can't read its lines again can leave them as they are. |
| `pending` | `true` while it's marked `pending`. |
| others | The plugin's fields. |

An import sends each thread's `resolved` as the host has it, with `host_resolved`. dffy keeps a resolve or reopen made in dffy and not sent through it, even one made after the request went. Only `host_resolved` changes then.

**`drafts`**, in `dryRun` and `post`: your [drafts](comments.md#drafts), in the file's order. A dry run then adds those of the local review's file shown on the review, leaving out its threads on other branches. A comment by someone else, such as an agent, is never sent, because it would go out under your name.

```json
{"id":"9f3c2a71b04e5d18","path":"src/lib.rs","side":"new","start":{"old":12,"new":12},"end":{"old":null,"new":14},"text":"This can overflow.","anchor":{"before":["…"],"lines":["…"],"after":["…"]},"distance":0}
{"id":"1b7e94c0d25a6f03","path":"src/lib.rs","text":"Same here?","in_reply_to":{"ref":"github:PRRC_kwDOA","github_thread":"PRRT_kwDOA"}}
```

A draft has whichever of the comments file's `id`, `path`, `old_path`, `side`, `start_side`, `start`, `end`, `anchor`, `distance`, `text` and `suggestion` it holds, and:

| Field | Meaning |
|---|---|
| `resolved` | `true` on a thread's first comment resolved before it's posted. It's posted, then resolved. |
| `in_reply_to` | For a reply, its thread's first comment: `{"ref":…}` with the plugin's fields when that's posted, else `{"id":…}`, a draft earlier in the list. |

**`resolves`**, in `dryRun` and `post`: the posted threads resolved or reopened in dffy and not sent. Each holds its first comment's `ref`, the state to send, where the thread is (for words about it), and the plugin's fields:

```json
{"ref":"github:PRRC_kwDOA","resolved":true,"path":"src/lib.rs","side":"new","end":{"old":null,"new":14},"github_thread":"PRRT_kwDOA"}
```

**Out.** The plugin sends what it would change as `comments/apply`: a list of [`dffy comments apply`'s operations](comments.md#operations). dffy applies them to the review's file as they come, all or none, under its lock, and before it reads anything the request says after them.

- `upsert` by `ref` merges a host's comment field by field, the plugin's fields included. `set` and `rm` name a comment by `id` or `ref`.
- `host_resolved` on a thread's first comment says whether the host has the thread resolved, as the plugin last saw. An import sets it, and so does sending a resolve. It's how dffy knows what goes in `resolves`.
- `gone` names the refs of `known` the host no longer has, once the plugin has read every comment. dffy removes them by its rules, keeping a thread that holds your drafts.
- A `set` can't give a comment that has a `ref` another one. Clearing it first can.
- When dffy can't apply some operations, as when a `set` names a draft that's gone, it cancels the request, which ends saying why. What the plugin sends until it answers is still applied, so a post's refs aren't lost. The same holds for a request dffy ended for another reason, and for one cut short by the plugin exiting. What it sent before is in the file, and the next `post` doesn't send those drafts again.
- Operations for a request the plugin has answered are ignored.
- The viewer doesn't change the comments while a `post` runs, so what it sent is what the plugin writes back about.

**Posting.** A `post` sends each draft's `ref`, `url` and `pending` as soon as the host has it, so a second `post` never sends that draft again. A posted comment is marked `"pending":true` while it's in your pending review on the host. A draft the host refused gets the reason in its `post_error`, which goes once it's posted. When a `post` with an event that `submits` ends well, dffy clears every `pending` itself.

**Whole runs.** A message about a whole run that should outlast the status bar, such as why a post stopped, goes in the file's `notice` (`{"op":"notice","notice":"…"}`). dffy shows it when it reads the file.

#### The description

```json
{"protocol":1,"command":"pr","noun":"pull request","nouns":"pull requests","short":"PR","id_prefix":"#","events":[{"id":"pending","key":"p","label":"pending: on GitHub, for you only","done":"review pending","submits":false},{"id":"approve","key":"a","label":"approve","done":"approved"}],"outdated_reply_warning":"GitHub collapses this thread, so a reply there is easy to miss","capabilities":{"watch":true,"checks":true}}
```

| Field | Meaning |
|---|---|
| `protocol` | `1`, the protocol it speaks. dffy refuses another, and says which it speaks. |
| `command` | The subcommand dffy adds: lowercase letters, digits and `-`, starting with a letter. |
| `noun`, `nouns` | What it reviews, singular and plural, up to 40 printable characters each. |
| `short` | Optional. What goes before a review's id in labels, `PR` in `PR #7`, up to 40 printable characters. The noun when left out. |
| `id_prefix` | Optional. What goes right before the id, `#` in `PR #7`, up to 8 characters. Nothing when left out. |
| `events` | Optional. The post dialog's choices, in order, 1 to 9 (fields below). |
| `outdated_reply_warning` | Optional. What dffy says, once, before you reply to a thread the host marks outdated, up to 200 printable characters. Nothing when left out. |
| `capabilities` | Optional. `{"watch":true}` for a plugin that watches the review dffy names in `watch`, pushes `head/moved` and `comments/changed`, and pauses while you're idle. `{"checks":true}` for one that says how a review's [checks](#the-checks) went, and pauses then too. dffy sends `watch` and `checks/watch` only to a plugin that offers it, and `idle/changed` to one that offers either. It never asks about a review on a timer of its own. |

| Event field | Meaning |
|---|---|
| `id` | Sent as `post`'s `event`. Up to 40 lowercase letters, digits, `_` and `-`, starting with a letter. |
| `key` | One lowercase letter or digit that picks it. Not `j`, `k`, `l`, `s` or `v`, which the dialog takes. |
| `label` | Shown beside the key, up to 40 printable characters. |
| `done` | Shown in the status bar once it went (`approved`), up to 40 printable characters. |
| `submits` | `false` for an event that leaves the review open on the host, such as a pending review. `true` when left out. |

No ids or keys repeat. Without `events`, there's one: `{"id":"post","key":"p","label":"post","done":"posted"}`.

dffy refuses a description that breaks these, and `dffy doctor` says why.

#### The session

```json
{"id":"7","title":"Spell out five","url":"https://github.com/acme/widgets/pull/7","base":"<commit>","head":"<commit>","last_reviewed_head":null,"state":"open","checkout":"gh pr checkout 7","yours":false}
```

| Field | Meaning |
|---|---|
| `id` | The review, as the plugin's requests take it: a string, one printable line of up to 200 bytes, not starting with `-`. It names the review's comments file too. |
| `label` | Optional. What to show for the id when it isn't the id itself, such as a change number for a long change id. One printable line of up to 200 bytes. Labels read `<short> <id_prefix><label or id>`. |
| `title`, `url` | The review's. `null` when the host couldn't be reached and nothing was kept from before, or when there's no host to link to. |
| `base`, `head` | Commits in the clone, as full ids: 40 hex digits, or 64 in a SHA-256 repository. dffy shows `<base>...<head>`. |
| `last_reviewed_head` | The head of your last review, a full id, or `null`. The plugin keeps it, and says when a `post` changed it. "Since last review" shows `<last_reviewed_head>..<head>`. |
| `state` | Optional. `open`, `closed` or `merged`, as the host last said. |
| `checkout` | Optional. A command that checks the review out, one printable line of up to 200 bytes, such as `gh pr checkout 7`. dffy shows it where something needs HEAD on the review's head, as applying a suggestion does (`check out PR #7 first: gh pr checkout 7`). dffy never runs it. Without it, dffy says HEAD isn't the review's head. |
| `labels` | Optional. Up to 9 labels this review is voted on beside the event, for a host whose verdict is more than one choice, such as a Gerrit change's Code-Review and Verified. None when left out. |
| `yours` | Optional. `true` when the review is the user's own, as the host says of whoever the plugin asks as: a pull request or merge request they opened, a change they own. There's no other author to ask, so the overview treats its decisions as the user's own work's ([viewer.md](viewer.md#decisions-by-an-agent)). `false`, `null` or left out is someone else's, as for a review with no host. |

Labels belong to the review, so the session names them, not `initialize`: each review may have its own, and your votes on it. Each label looks like this:

```json
{"name":"Code-Review","values":[{"value":-1,"label":"I would prefer not"},{"value":0,"label":"No score"},{"value":1,"label":"Looks good to me"}],"vote":0}
```

| Label field | Meaning |
|---|---|
| `name` | Up to 40 printable characters. |
| `values` | 1 to 9, in the order offered. Each is a whole-number `value` with words in `label`, up to 60 printable characters. |
| `vote` | Your vote on the host now, one of the values. The neutral value when you haven't voted. |

No names or values repeat. The post dialog shows each label under the events, starting on your vote. j/k go to a label and ←/→ change it.

dffy refuses a session whose `base`, `head` or `last_reviewed_head` isn't a full commit id, whose `yours` isn't `true`, `false` or `null`, or whose labels break these.

#### The checks

How a review's checks went on its host, such as its CI's, and whether the host would merge it. dffy names the review in `checks/watch` while it shows them, and asks nothing otherwise. The plugin then says how they stand, as soon as it knows:

```json
{"id":"7","head":"<commit>","checks":[{"name":"build","state":"failed","required":true,"reason":"2 tests failed","url":"https://ci.example.com/1"},{"name":"preview","state":"running"}],"merge":{"can":false,"why":["it conflicts with main",{"words":"it needs an approving review","waits":"review"}]}}
```

| Field | Meaning |
|---|---|
| `id` | The review. |
| `head` | The commit the checks are of, a full id. When it isn't the one dffy shows, dffy says which it is, and doesn't count the results as the shown one's. |
| `checks` | Every check of that commit, in the order to show them, each once. Empty when there are none. |
| `merge` | Optional. Left out while the host doesn't say. `can` is whether it would merge the review. Otherwise `why` lists the reasons, each in the plugin's words: a string, or an object with them in `words` and, optionally, what the reason only waits for in `waits`. `"review"` is a review that the user can give. When that's all there is, dffy doesn't hold the change back from them, and says that it waits for their approval. |
| `error` | Optional. Why checks couldn't be read. Alone, none could, and dffy keeps what it was told before. Beside `checks`, those are some of them. |

| Check field | Meaning |
|---|---|
| `name` | Up to 200 printable characters. Two checks of one name should be told apart in it. |
| `state` | `passed`, `failed`, `running` for one that hasn't ended or started, `skipped` for one with nothing to say, or `cancelled`. A state of the host's that fits none is `failed`. |
| `required` | Optional. `true` when the host doesn't merge the review until it passes. Left out when it isn't required, or the host doesn't say. |
| `reason` | Optional. For a failed one: a few words on why, up to 200 printable characters. |
| `url` | Optional. A web link to it. |

- The plugin owns how often it asks its host, and stops while you're idle. It may ask more often while a check runs, but well within the host's rate limit.
- It sends `checks/changed` only when what it would say changed, and once after each `checks/watch`.
- A check that breaks these rules, or is in another state, may have failed. So dffy takes none of that message, and says why. It leaves out a `reason` or a `why` that isn't printable and a `url` that isn't a web link. Beside a `why` it left out, no other only waits for a review.
- With the working tree shown, the results are of a commit, so dffy says which.

`crates/dffy/tests/fixtures/review-protocol/checks.json` holds both messages. dffy's tests and dffy-review-github's check it.

#### A plan

```json
{"id":"9f3c2a71b04e5d18","path":"src/lib.rs","plan":"line","line":13,"side":"new"}
```

| Field | Meaning |
|---|---|
| `id` | The draft's `id` in the comments file. |
| `path` | Its file. |
| `plan` | `line`: on its lines, or a reply in its thread. `file`: a comment on the whole file. `skip`: not posted, so it stays a draft. |
| `line`, `side` | Where it goes at the review's head, when it has lines: the last line, on the `old` or `new` side. |
| `unsure` | `true` when the plugin chose `line` or `file` without the host's own diff of the file, so the host may disagree. A line comment may be refused, or a file comment may have fit on its lines. Left out otherwise. dffy doesn't read it yet. |
| `reason` | For `skip`: why, as the user reads it. |

- A dry run skips only a draft that can't be posted yet, because what it's on isn't on the host yet: its lines, its file, or its thread's first comment.
- A draft the host would refuse for another reason is planned, refused while posting, and gets a `post_error`. `post`'s `unposted` lists it as `skip` too, with the host's reason.
- The viewer heads a draft planned `file` with `posts as file comment`, and one planned `skip` with its `reason`, or `not in the review yet` without one.

#### The post request

- `event` is the `id` of one of the described events, or `post` when none are described.
- `summary` is the review's summary, left out without one. dffy keeps the summary being written in the comments file's `summary`, and removes it once a post with an event that `submits` ends well.
- `labels` holds, by name, the votes in the dialog that differ from the session's `vote`: `{"Code-Review":1}`. A label left on your vote isn't sent, so the vote given before stays. Without a change there's no `labels`.
- The plugin posts the `drafts` it's sent, and sends the `resolves`.

The result:

- `failed` counts the drafts that weren't posted: skipped by the plan, or refused by the host. Neither holds the event back. The review goes without them.
- `pending` counts the comments your pending review on the host had before the run, which a submitting event sent with the drafts.
- `url` is the review's link. dffy opens it with `o`.
- `last_reviewed_head`, a full id, when the post recorded a new head as reviewed. A post that posted a comment or applied an event that `submits` should record one. dffy takes it from there, and the plugin's next session should say the same. dffy never works it out itself. Left out when the post recorded none.
- `labels`, in the session's shape, when the post changed a vote: the review's labels with your votes as the host has them now. dffy takes them as the session's, so the next dialog starts on them and doesn't send a vote that's already given. When left out, the session's stay as they were.
- When the post ends, dffy reads the comments file. Its `notice`, if any, shows over dffy's own words for how the post went.

## Agent plugins

The agent plugin, `dffy-agent`, asks a coding agent you already run about a review thread: Claude Code (`claude`), Codex (`codex`), Pi (`pi`), or a command of yours. It returns the answer and, when the answer proposes a change, its suggestion. dffy puts both in the thread as a reply authored by the agent.

The agent can read and search, but can't write, run arbitrary commands or reach the network. Its recipe, how it's run, enforces that, not the prompt. Neither the plugin nor the agent writes a file.

For [Fix with agent](viewer.md#fixing-with-an-agent), the plugin also says how to start each installed agent interactively on a thread, in its normal mode. Claude Code, Codex and Pi get the thread's prompt as their argument, and Amp gets it on the clipboard. dffy knows no agent by name, so Fix with agent needs the plugin too.

`dffy-agent` comes with dffy. It needs `claude`, `codex` or `pi` on `PATH`, logged in, and nothing else: no SDK, no Node.

### The agents and their recipes

The recipes target each CLI's current release. An agent is available when its program is on `PATH`. No version is checked: when a CLI release breaks a recipe, the recipe gets fixed in the plugin. `--version` and `--help` run only for `doctor`, to show what the CLI says and whether it knows the recipe's flags. Every recipe gets the prompt on stdin, never in its arguments, and runs in the directory the ask names: the working tree, [a copy of a change](#a-copy-of-a-change) or an empty one, both outside any repository. None saves a session.

- **Claude**: `claude -p --verbose --output-format stream-json --include-partial-messages --tools "Read,Grep,Glob" --disallowedTools "mcp__*" --strict-mcp-config --setting-sources user --no-session-persistence --permission-mode dontAsk`. `--include-partial-messages` has its words come as they're written. `--tools` leaves only the built-in Read, Grep and Glob, so no edits, no shell and no web. MCP servers' tools are denied separately, and `--strict-mcp-config` loads no server. `--setting-sources user` keeps the reviewed repository's settings, and so its hooks, from loading. Claude reads nothing outside its directory unasked, so `--add-dir` names a directory that an ask has files in beside it. Codex and Pi read those without one.
- **Codex**: `codex exec --json --sandbox read-only --ephemeral -c web_search="disabled" --skip-git-repo-check -C <directory>`. It may run commands to read and search, inside the read-only sandbox, which the operating system holds to no writes and no network. Web search is off. Without `--skip-git-repo-check`, Codex refuses to run outside a git repository. On your own working tree Codex runs with your own Codex setup: your MCP servers, hooks, profiles and trusted project config load as in your normal use. MCP servers and hooks run outside its sandbox. On what may be a stranger's, `--ignore-user-config --ignore-rules --disable hooks --disable apps` turn all that off, the model your own Codex config names included. dffy's `agent-model` still counts.
- **Pi**: `pi --mode json --no-session --tools read,grep,find,ls --no-mcp --no-approve --offline`. `--tools` leaves only the `read`, `grep`, `find` and `ls` tools, so no edits and no shell. `--no-mcp` connects no MCP server. `--no-approve` ignores the reviewed repository's trust-gated `.pi` config, extensions and skills. `--offline` turns off Pi's own network use, but the model's provider is still reached. Pi has no sandbox: the limit is the tools it's given, not the operating system. With `--offline`, Pi doesn't download the programs its `grep` and `find` tools run, so they work only with `rg` and `fd` installed.
- **A command of yours**: a configured value with a space. Its first word is a name on `PATH` or an absolute path, and the rest are its arguments, split at spaces with no shell. Nothing is enforced: the command's flags are yours.

The config's `agent-model` and `agent-effort` go to each of these by its CLI's own flags, unread, for every ask. Without them the agent runs as you have it. A command of yours takes neither.

| Agent | `agent-model = sonnet` | `agent-effort = low` |
|---|---|---|
| Claude | `--model sonnet` | `--effort low` |
| Codex | `-m sonnet` | `-c model_reasoning_effort="low"` |
| Pi | `--model sonnet` | `--thinking low` |

An ask's `turns` holds Claude to that many with `--max-turns`, after the config's flags. Claude's `--help` doesn't list that flag, so `doctor` doesn't look for it. Codex and Pi have no such limit: their asks take no `turns`, and run until they're done.

How each run is read:

| Agent | Replies marked | Answer | Failure | Not logged in |
|---|---|---|---|---|
| Claude | nothing | The final `result` event. One of subtype `error_max_turns` stopped at the ask's `turns`: its last message, and what it said on the way. | A `result` with `is_error`, its `result` the reason. | `claude auth status` exits 1. |
| Codex | `read-only sandbox` | The last completed item of type `agent_message`. | `turn.failed`, or an `error` event when no answer came. | `codex login status` exits 1. |
| Pi | `read-only tools` | The last assistant message's text. | That message stopped on an error, an abort or the length limit, its `errorMessage` the reason. | stderr says `No API key found` or `No models available`. |
| A command of yours | `custom` | Its stdout. | A non-zero exit. | Not checked. |

- Pi retries a failed message itself, so its last message decides. Pi exits with status 0 either way.
- Pi's own login check (`pi auth check`) needs a provider named, which the recipe leaves to your Pi settings, so the plugin doesn't run it.
- When the output gives no reason for a failure, the reason is the first stderr line that starts with `error:`, as a usage error's does, else the last line.
- A run of Claude, Codex or Pi that fails as its service is overloaded or takes no more requests for the moment is made again, once, after 20 seconds. That's told by the reason: a status of 429 or 529, or words such as `overloaded` or `rate limit`. A plan's limit that's used up for hours isn't that.
- The login checks of Claude and Codex run only after a failed run. The error then says how to log in. The plugin runs no login flow.

What each gives dffy besides its answer:

| Agent | What it says on the way | What it's doing | The files it read |
|---|---|---|---|
| Claude | Each line as it's written | Yes | Those its Read tool gave |
| Codex | Each message | Yes | Those a command of its printed |
| Pi | Each line as it's written | Yes | Those its `read` tool gave |
| A command of yours | Each line it prints | Only that it's thinking, then writing | Not known, and dffy says so |

And what it says that it took, besides how long that was:

| Agent | How often its model answered | Tokens | Cost |
|---|---|---|---|
| Claude | `num_turns` of its `result` | Its `usage` | Its `total_cost_usd`, Claude Code's own estimate, with `api_key` when its `init` event's `apiKeySource` is `user`, `project`, `org` or `temporary` rather than `oauth` |
| Codex | Not known: its one turn is all of the run | `usage` of `turn.completed` | Not known |
| Pi | Each message of the model's | The `usage` of each | The `cost` of each, unless they're all 0, as of a model without a price |
| A command of yours | Not known | Not known | Not known |

A file counts as read once any of its lines were shown to the agent:

- A call that failed or wasn't answered doesn't count, nor does a file outside the directory the agent runs in and the one the ask names beside it.
- Searching and listing don't count: Claude's Grep and Glob, Pi's `grep`, `find` and `ls`, and `rg` or `ls` in Codex's shell. They may show a line of a file, but that isn't reading it.
- Codex says only which command it ran, so a file counts when that can be nothing but `cat`, `head`, `tail`, `nl` or `sed -n` with line numbers, alone or piped from one to another. A command with anything else the shell could change, such as a variable, a glob or a `cd`, counts for nothing. So Codex may have read more than it's said to. Nor does it say where a command ran, which is taken to be the directory the agent runs in.

**To be a command of yours**, a program:

1. Reads the prompt on its stdin, to the end.
2. Runs in the directory it's started in. What the prompt is about is there, when there's anything to read.
3. Prints its answer on stdout, and nothing else there. dffy shows each line as it comes, so it's best written out at once.
4. Exits with status 0, or on another one says why on stderr.

Any program that does these can be one, without a change to dffy. It becomes a built-in agent, with the rest of what's above, by [a recipe](design.md#add-an-agent-recipe).

Amp isn't a built-in agent. It has no read-only mode an ask could rely on: it runs tools without asking, and a repository's `.amp/settings.json` and plugins override restrictions. You can still name it as a command of yours (`agent = amp …`), at your own risk. The plugin lists it for Fix with agent, which starts an agent in its normal interactive mode rather than read-only.

**What stays possible.**

- Every agent can read files outside the working tree, such as `~/.ssh`. No recipe limits reading to the repository, or to the directory of an ask that has its own.
- The prompt carries the reviewed code, so it can steer what the agent reads and says. With no writes and no network, what the agent read leaves only in the answer: a reply shown in dffy on your machine, never posted to a code host unless you adopt it, and a suggestion only you apply.
- Codex's MCP servers are the exception, on your own working tree. The model can call their tools, and they run outside the sandbox, so a server that writes or reaches the network is a way out for an injected prompt.
- Of a change that isn't your working tree's, the viewer says before a run what its agent can still do, as the plugin tells it: that Claude runs your own hooks, that Codex can read your other files, that Pi can read them and runs your extensions, and that a command of yours can do all you can.
- dffy's own MCP server is reachable that way when it's one of your Codex servers, and so is the viewer behind it. Its `reply_to_thread` writes a reply by the client, never posted until you adopt it. Its `apply_suggestion`, which writes files, is refused while the viewer asks an agent, as is the control API's `comments/applySuggestion`. `s` in the viewer still applies.
- Your own Claude settings and hooks, in your home directory, load with the user settings.
- Pi's extensions in your home directory (`~/.pi/agent`) load and run inside Pi with your permissions. One could register tools that write or reach the network, or turn tools back on.
- The agent's own instruction files in the repository, such as `AGENTS.md`, are read as text. A copy of a change has them [under other names](#a-copy-of-a-change).

The programs are found in absolute `PATH` entries only, so the reviewed repository can't supply one. `--version`, `--help` and the login checks run in `/`.

### The agent protocol, version 1

The protocol is experimental, and changes in place as the review protocol does.

**Program.** The executable `dffy-agent`, found as review plugins are ([Where dffy finds plugins](#where-dffy-finds-plugins)).

**Framing.** As in [the review protocol](#the-review-protocol-version-1): JSON-RPC 2.0 on stdin and stdout, one message per line.

**Lifecycle.**

- **dffy's side.** dffy starts the plugin only when it's needed: on the first ask, on Fix with agent, or for `dffy doctor`. It never starts it at launch, so `initialize` never delays the first frame. Once started, the plugin runs for as long as dffy does.
- **The plugin's side.** Requests run side by side. Each agent runs in a process group of its own, which a cancel kills with everything the agent started. `shutdown`, `exit` and the end of stdin kill every running ask, because killing the plugin's group doesn't reach them. A plugin that crashes kills none. Its agents run on until they next write output, which has no reader then and fails, or until they end. dffy starts the plugin again, and the asks it was running end as failed.

**Messages.**

| Message | Kind | When |
|---|---|---|
| `initialize {protocol, client, agent, model, effort}` | request | First. dffy passes the config's `agent`, `agent-model` and `agent-effort` values as they are, unread, and leaves out those it has none of. An `agent` that's a name picks the default agent. One with a space is a command of yours. |
| `ask {agent, prompt, cwd, beside, untrusted, turns}` | request | An ask, on a thread, [to group a diff's changes](#grouping-changes) or [to read one and sum it up](#summing-up-a-change). `agent` is a listed agent's `name`. `turns`, optional, is the most turns the agent may take, each a round trip of its tools. dffy sends it only to an agent listed with `turns`. `cwd` is the directory the agent runs in, an absolute path: the working tree, or when the prompt is about files the working tree has in another version, [a copy of a change](#a-copy-of-a-change) or an empty one. `beside`, when there is one, is another directory the agent has to read, by its absolute path. `untrusted` is `true` when what the agent reads may be a stranger's: anything but the working tree. Then the agent runs without what of the user's own setup reaches out of its restrictions, where its CLI can turn that off. `prompt` is complete, up to a few hundred kilobytes. For a thread it's the thread as a prompt ([comments.md](comments.md#as-a-prompt-dffy-comments-prompt)). The plugin sends it to the agent as it is, adding nothing, so the prompt itself ends with what to answer, such as a ```` ```suggestion ```` block. |
| `doctor` | request | `dffy doctor`. |
| `shutdown` | request | On quit. Every running ask is killed, and it answers `null`. |
| `exit` | notification | After `shutdown`. The plugin exits. |
| `$/cancelRequest {id}` | notification | Cancels an ask. Its agent is killed, and the ask answers `-32800`. |
| `progress {request, progress}` | from the plugin | What the agent is doing: `starting…`, `thinking…`, `writing…`, `running a command…`, `reading…`, `searching…`, or `waiting…` before it's asked again. Sent once each time it changes. |
| `said {request, text}` | from the plugin | What the agent said on its way to the answer, as it says it: whole lines, each as soon as it's written where the agent's stream has the words as they come, which put one after the other are all of it. A line that breaks off as the stream ends comes as it is. What's said within 200 ms comes together, and the last comes before the answer, which it may be. At most 1 MiB for an ask. Optional: a plugin that sends it for every agent names `said` in its capabilities. |

**Answers.**

`initialize` lists the agents an ask can go to, and the [handoffs](#handoffs):

```json
{"protocol":1,"version":"0.7.0","agents":[{"name":"claude","default":true,"mark":null,"still":"runs your own hooks","turns":true},{"name":"codex","default":false,"mark":"read-only sandbox","still":"can read your other files"}],"handoffs":[{"name":"claude","program":"/usr/local/bin/claude","args":["{prompt}"]},{"name":"amp","program":"/usr/local/bin/amp","args":[],"prompt":"clipboard"}],"capabilities":{"beside":true,"untrusted":true,"said":true}}
```

- `version`, optional, is the plugin's own.
- `capabilities` names what of an `ask` it knows: `beside` and `untrusted`. dffy sends neither to a plugin that doesn't name it, and the overview says that such a plugin is older than dffy. `said` says that the plugin hands over all that an agent says on the way. Without it, dffy [asks for the whole answer in the last message](#summing-up-a-change).
- `agents` lists only the agents found that an ask can go to. `name` is any of lowercase letters, digits, `-` and `_`: dffy-agent's are `claude`, `codex`, `pi` and `custom`.
- One agent is the `default`: the command of yours when there is one, else the agent the config names, else the first.
- `mark` is how its replies are labeled, `null` for none.
- `still`, optional, is what it can still do in an ask that's `untrusted`, in a few words after its name.
- `with`, optional, is what of the config it's run with, at most 60 printable characters: `sonnet · low`. The question before a run has it after the agent's name.
- `turns`, optional, is `true` for an agent the plugin holds to an ask's `turns`.
- `handoffs`, optional, lists separately the agents found that a thread can be handed to. Some of them take no asks.

`ask` answers the reply's text, its suggestion, the files the agent read and what it took:

```json
{"text":"Yes: the sum overflows past u32::MAX.","suggestion":"x.checked_add(y)?","read":["src/sum.rs"],"took":{"ms":130000,"first_ms":38000,"turns":20,"sent_tokens":412000,"wrote_tokens":9100,"usd":0.84}}
```

The answer's last ```` ```suggestion ```` fenced block, closed by a fence at least as long as the one that opened it, is taken out of `text` and becomes `suggestion`. That's its lines without a final line break, as in [the comments file's](comments.md#the-file-version-1) `suggestion`. A fence inside another block opens none. Without such a block there's no `suggestion`. An empty block is an empty suggestion, which removes the lines.

`read` lists [the files the agent read](#the-agents-and-their-recipes) in `cwd`, as paths relative to it, and in `beside`, as absolute ones, each once. It's `null`, or left out, when that isn't known. An empty list says that it read none.

`stopped`, optional, is `turns` when the agent was stopped at the ask's `turns` before it was done. That's no failure: `text` is its last message, what it said on the way is all of its answer, and `read` and `took` are as for any other.

`took`, optional, is what the ask took, all runs of the agent's program together. Each field is optional, and is left out when it isn't known of every run, as none is ever worked out from another:

| Field | Meaning |
|---|---|
| `ms` | How long the ask took, in milliseconds. |
| `first_ms` | Until the agent said something. |
| `turns` | How often its model answered, each time after a round trip. |
| `sent_tokens`, `wrote_tokens` | The tokens its model was sent, those it had cached too, and those it wrote. |
| `usd` | What that cost, in dollars, as the agent's program says. |
| `api_key` | `true` when every run of the agent's program said it ran on an API key, so that `usd` is what the key is charged. Absent otherwise, as of a login to a plan. |

An ask that fails has it in the error's `data`, as `{"took":{…}}`, when the agent ran.

`doctor` answers checks in the review protocol's shape:

```json
{"checks":[{"name":"claude","ok":true,"detail":"2.1.329 (Claude Code)","brief":"2.1.329"},{"name":"claude recipe","ok":true,"detail":"read-only: Read, Grep and Glob only, MCP tools denied, user settings only","brief":"read-only: Read, Grep, Glob"},{"name":"claude auth","ok":true,"detail":"logged in"},{"name":"codex","ok":true,"info":true,"detail":"not installed"},{"name":"pi","ok":true,"info":true,"detail":"not installed"}]}
```

The plugin looks for the agents again on each `doctor`.

- For each built-in agent:
  - What `--version` says, and a failed check when it fails.
  - How the recipe runs it. The check fails (`doesn't know --ephemeral: upgrade codex`) when the CLI's `--help` for the recipe's command (`codex exec --help`) doesn't list one of its flags, as every ask would then fail. Help that can't be read passes.
  - For Claude and Codex, whether they're logged in. Pi can't say without a provider named.
- A check's name starts with its agent's, so `dffy doctor` folds them into one row per agent, each by its `brief` when it has one: `claude  2.1.329 · read-only: Read, Grep, Glob · logged in`.
- An agent that isn't installed says `not installed` as a note (`"info":true`, `·` in `dffy doctor`). It's a failed check only when the config names it or no agent can answer.
- For a command of yours: whether its program is found.
- For a configured name: whether it names an agent. A name only Fix with agent starts, such as `amp`, passes with a row saying so and where asks go instead (`amp is used for Fix with agent only; asks go to claude`). It fails while it isn't installed.
- The agents are probed side by side, each probe for at most 2 seconds. One that takes longer is killed, and its row fails saying so (`` `claude --version` didn't answer in 2s ``).
- dffy waits 3 seconds for the whole answer.

**Errors.** JSON-RPC errors whose message is for the user:

| Code | Meaning |
|---|---|
| `-32602` | A request it can't take: a missing field, a `cwd` that isn't a directory, or an agent it doesn't know (`no agent named gemini; claude, codex`). |
| `-32800` | Cancelled. |
| `1` | The agent ran and failed: `claude failed: API Error: 529 Overloaded`. |
| `2` | The agent failed and isn't logged in. The message says how to log in, with `claude auth login`, `codex login` or `pi auth login <provider>`. |
| `3` | The agent can't run: it isn't installed. |

`crates/dffy/tests/fixtures/agent-protocol/messages.json` holds a request and its answer for each, and dffy-agent's tests hold the plugin to them. The programs it names are under `@BIN@`, which each side's tests replace with a directory of their own.

**Compatibility.** `initialize` names the protocol both ways, and dffy-agent refuses another, saying which it speaks. Both sides ignore fields and notifications they don't know, and a request the plugin doesn't have answers `-32601`.

**What dffy does with it.**

- The viewer asks on `a` or on a comment of yours starting `@<name>` ([viewer.md](viewer.md#asking-an-agent)). It always names a listed agent: for `a`, the one whose answer ends the thread, else the default.
- It writes the answer as a reply in the thread through the comments file's one write. The reply is authored by the agent's `name`, carries the answer's `suggestion`, and has the agent's `mark` as its `label` ([comments.md](comments.md#the-file-version-1)).
- A reply with an author isn't posted until you adopt it. Neither is your comment that asked, a mention or a question, which stays [local only](comments.md#drafts).
- An answer that arrives while a review's post runs is written once the post ends.
- The `initialize` answer isn't cached, so a newly installed agent shows.
- On an ask or Fix with agent, dffy starts the plugin if it isn't running and waits for its `initialize` without holding the viewer, showing `starting dffy-agent…`. Then it sends the ask or starts the handoff it picked. When `initialize` doesn't answer in 2 seconds, the status bar says so, and the ask ends or the thread isn't handed off.
- As the viewer quits, it cancels the running asks, sends `shutdown` and `exit`, waits up to half a second for the plugin to exit, then kills its process group.
- `dffy doctor` lists the plugin's checks.

#### A copy of a change

For an ask about a change that isn't checked out, dffy can make a copy of it to run the agent in: a temporary directory that only you can read, removed when the last ask that runs in it ends or dffy quits. What a killed dffy left is removed by a later one.

```
src/lib.rs                     the new version of every file
src/sum.rs
text-of.CLAUDE.md.txt
dffy/README.txt                what's here and what isn't
dffy/changed.txt               the files the change touches, and where each is
dffy/not-as-is.txt             the files that aren't here as they are, and why
dffy/diff/src/sum.rs.diff      what changes in a file
dffy/diff/src/sum.rs.diff.2    the rest of it, when it's long
dffy/old/src/sum.rs            a file the change touches, as it was
```

It's written from what git has stored. Nothing is checked out, the repository isn't touched, and no filter, hook, LFS download or submodule runs. So a change whose new or old side is the working tree isn't copied. The change may be a stranger's, so:

| In the repository | In the copy |
|---|---|
| A symbolic link | A line saying where it leads. |
| A file that [may hold secrets](#summing-up-a-change), of the change or one it leaves alone | A line saying so, and no diff. |
| A changed file whose old version may hold secrets, and its new one doesn't | The new version, a line saying so in place of the old one, and the diff without the lines it removes. |
| A binary file, or one over 1 MiB | A line saying so, and no diff. |
| An executable | A plain file. |
| What instructs a coding agent or sets it up, such as `CLAUDE.md`, `AGENTS.md`, `.claude/` or `.github/copilot-instructions.md`, at any depth and in any case | The same text under a name that starts with `text-of`. |
| What hides files from a search, such as `.gitignore` | The same. |
| A name that some file system takes for another's (`Readme.md` and `README.md`), or that's dffy's own folder's | Numbered: `README~2.md`. |
| A path that leads out, is under a `.git` or is too long | Not there. |

Each of dffy's own files is at most 32 KiB and 1,000 lines, so that an agent can read it at once. A longer one goes on in others, numbered from 2.

A repository of more than 20,000 files or 256 MiB isn't copied whole. The copy then has the files that change, the others in their folders, and those right in the folders around them, up to the same limits. Of the change itself it has the diffs and old versions of the first 5,000 files, in up to 20,000 files and 128 MiB, and no diff in more than 100 parts. The rest are only listed. What isn't there is said to the agent.

#### Grouping changes

dffy can ask an agent to sort a diff's changes into groups. It's an `ask` like any other: the plugin knows nothing of it, and the answer's `text` holds the groups as JSON, which dffy reads.

**The prompt** is at most 256 KiB. It holds, in order:

1. What to do, and the JSON to answer with.
2. Where the agent runs. When the working tree is the new side of the diff, that's the working tree, which the agent may read. Otherwise, as for a review that isn't checked out or a range of commits, it's an empty directory, and the prompt says not to look for the files elsewhere. That keeps an agent from taking other files for these by mistake, but doesn't hold it there: no recipe limits what an agent reads to a directory ([what stays possible](#the-agents-and-their-recipes)). dffy makes the directory for the ask and removes it after.
3. The review's description and the commits' messages, at most 8 KiB of each. With the code, they're marked as the authors' claims, to check rather than obey.
4. The changes that fit, by number. A change is a changed definition, the changed lines of a file outside them, or a file without a changed definition. Each has its mark, its name and the changes that use it, or that its name is too common to say. Those the outline shows first go first, then other code, then tests, docs and other files, each in the order of their files.
5. How many of each file's changes are left out, at most 4 KiB of it. A binary file always is.
6. The code of the changes that fit, at most 4 KiB of each: the first lines of a longer one, marked as cut.

A diff with no code to send, such as one of binary files, isn't asked about.

**The answer** is one JSON object, alone or with a fence or words around it:

```json
{"groups":[{"title":"Checked sums","risk":"high","reason":"Every total goes through it.","explanation":"Sums no longer wrap.","items":[1,4]}],"problems":[{"path":"src/sum.rs","side":"new","line":12,"text":"It panics on overflow."}]}
```

| Field | Meaning |
|---|---|
| `title`, `explanation` | What the group does, and what changed and why. |
| `risk`, `reason` | `high`, `medium` or `low`, and why. dffy lists the riskiest groups first. |
| `items` | The changes in the group, by their numbers. |
| `path`, `side`, `line`, `text` | A problem: a file of the diff, `old` or `new`, a line there from 1, and what's wrong in Markdown. It becomes a thread ([comments.md](comments.md#problems-an-agent-found)). |

dffy takes only what's whole, and says what it didn't use:

- A group needs all of its fields. One without is dropped, and so is one left without changes.
- A number is used once, by the first group that has it. A number of no change is dropped.
- A problem needs all of its fields, and a line its file has. An `old` line's file is the one that had the path before, when a rename moved it. The first 50 problems are taken.
- A `title` is cut after 120 characters, a `reason` after 500, and an `explanation` and a problem's `text` after 4000. What's cut ends in `[… cut]`.
- The object is looked for in the first 1 MiB of the answer.
- Every change no group holds shows as not sorted, those left out of the prompt among them.
- An answer without such an object, or with no change in a group, is a failure, and dffy says why.

**What's kept.** The last answer for each of the last 20 diffs is in `dffy/groups.json`, in the git directory every worktree of the repository shares, so showing it again asks nothing. Fewer are kept when they'd make the file too large to read back, the newest ones. The file is dffy's own. When it can't be read, dffy says so, asks nothing and leaves it as it is, until it's fixed or moved away.

A diff is told apart by what it's of:

| Diff | Told apart by |
|---|---|
| A review | The review, so new commits keep its groups. What changed since your last review is a diff of its own. |
| Two revisions | The two trees they resolve to, so `HEAD^!` is another diff after a commit. |
| A working tree's changes, staged or not | The branch, so edits and commits keep their groups. On a detached `HEAD`, the worktree and the commit. |
| A working tree against a revision or a checkpoint | The same, and the tree the revision or checkpoint has. |

Paths given to limit a diff (`dffy -- src`) make it another.

Each change is kept with a hash of it, whitespace included: one that changed since, or is new, shows as not sorted, and the rest stay in their groups.

#### Summing up a change

dffy can also have an agent read a whole change, and say what it is and what to decide before it goes in. Like grouping, it's an `ask` the plugin knows nothing of, or for a large change several. The answer is JSON, which dffy takes as the agent says it. Only one of the two runs at a time.

**A large change** is read by several agents side by side, each in an ask of its own:

- There's one reader for about 2,500 changed lines of code, and one alone reads up to 3,500. There are at most 12.
- Each reader's share is read twice, by two asks with the same prompt that know nothing of each other, the two side by side. 6 asks run at once, the next starting as one ends.
- Each has about as much to do: the code its prompt has, and the files it's to open, each of which takes it a turn. A file that was there before counts as one it opens, to see what's around its changes, and so does one that no prompt has. So a reader of many small edits is given fewer lines than one of a few new files.
- No reader is given more code than its prompt holds: what doesn't fit goes to another reader, one more when that's what it takes. So a reader opens only what no prompt has. Of more code than 12 prompts hold, dffy has them read first what it's sure matters however few of its lines change: code that does something to the outside world, a contract, SQL that changes what's stored, and what a package manager reads. Then existing code that other code uses, other existing code, new code, tests, and what says that a program wrote it. The rest counts as not read.
- Each is given whole files: the code of a part, or of some of its folders, or of several small parts, with the tests and docs by that code: a test, or another file, with the code whose definitions it uses, else with code in its folder or the nearest around it. It may open any other file. All of them read the same copy.
- Claude reads for at most 20 turns, as the prompt tells it, through the ask's `turns`. A turn is one reply, however many files it opens. One stopped there keeps what it said, and what it was sent or opened is read. The page says that it ran out of turns, and the change isn't ready, as its answer isn't whole.
- When they raised more than 7 decisions, two that look alike (some of the same lines, or the same at stake in the same file), or the two reads said one in other words, one more ask has an agent put them in order, without any code. Its answer, `{"order":[[3,1],[2]],"leave":[4],"opposite":[[2,5],[3]]}`, names them by number: which are the same, in what order they go and which to leave out, and in `opposite` what the two reads say the opposite of: two numbers for two decisions of the same code, or one for a decision whose two reads said it in other words. It can't add one or change its words, and those it says are the same show as one only if they look alike or have the same at stake, whatever code shows it. A pair is taken as opposite only where each is of one read, another's, and they show some of the same lines; it's then one decision with both sentences. The page says how many show as one with another, each of which it lists beside the one it shows as, and one that's left out is one that was dropped. When it fails, dffy orders them itself.
- A decision that both reads raise, the same at stake on some of the same lines of what changes, is raised by both. One that only one raises goes after those, before what's past the seventh is left out.
- One that fails leaves its files not read, those it was sent too, and the others go on. The run fails when all of them do.

**A change too large for one run**, more than 31,000 changed lines to read, the most that 12 readers read, is read in pieces. They're the parts of the overview's map, each after the parts it imports, the imports that the change removes aside, and of parts that import each other the one that waits for the fewest first. Parts next to each other in that order join while their lines fit in one run, and a part that doesn't fit is cut along its folders. Tests, docs and other files go with the code whose definitions they use, else with the code in their folder or the nearest around it. No agent says what they are. Each piece is a diff of its own: one run, of its files alone, with its own decisions and whether it's ready. It's kept by the paths of its files, whatever else changes: after new commits too, also of a diff between two revisions. The hashes of what changes in each file, kept with it, say whether that's still what was read: a piece whose files are as they were keeps its decisions and whether it's ready, and one whose files changed, or whose files the split moved from other pieces, is `changed since read` and is read again first. A piece with nothing kept by its paths takes what's kept of the last piece read whose files it still mostly has: at least three quarters of them, holding at least three quarters of its lines to read. That's kept by its paths from then on, the reading, what was decided of it and what was looked at, and the reading lists the piece's paths under `piece`, beside the files it read. All the pieces of a change count as one of the 20 diffs kept, and go together. The change is ready once every piece is.

**Run again** on a change that it read before, an agent reads only the files that changed since, and the code in their folders. The decisions in the other files stay, and may take one more ask to put all in order. When that's more than half of the code, or nothing changed, all of it is read again. A decision that was left, in what it read again, and that it doesn't raise stays as one that's left, and says so: it goes once it's accepted, or once the code it's about changes.

**What it reads.** It's to read every file that changes but documentation, lock files and binary ones, whatever it's called: code, tests, configuration and workflows, scripts, what's vendored or generated, and what the change removes. What it wasn't to read is named beside how much it read.

The prompt has what changes in these files: each file whole, all of a new one included, with the number of every line. Up to 236 KiB of it fits, less what the project's rules take, the riskiest file first. Not in it are:

- a file that may hold secrets, or one too large for dffy to hold
- more than 8 KiB of a file that says a program wrote it
- a file with a line over 2,000 bytes
- a file that's more than all of that room

The agent is told to open those itself, and of the rest of the code only what it needs to be sure:

| The change | The agent runs in | What changes in each file |
|---|---|---|
| Has the working tree on a side | The working tree | A diff for each, in a temporary directory that's removed once the agent answers. |
| Any other | [A copy of the change](#a-copy-of-a-change) | In the copy, with the old versions. |

Two paths compared outside git aren't read.

A file may hold secrets, and is held back, in two cases, and dffy looks for nothing else:

- Its old version or its new one has a token in a provider's documented shape, by the start the provider gives its tokens (GitHub's `ghp_`, AWS's `AKIA`, Stripe's `sk_live_`, Slack's `xoxb-` and the like) and their length, or a private key's block, `-----BEGIN … PRIVATE KEY-----` with its body. A token whose rest has a word that samples use, such as `example` or `test`, is taken for a sample.
- It's where a tool keeps credentials, by the tool's own name for it, case aside: dotenv's `.env` and `.env.*`, direnv's `.envrc`, `.netrc` and `_netrc`, `.npmrc`, `.pypirc`, `.pgpass`, `.git-credentials`, `.htpasswd`, an SSH private key's default names (not its `.pub`), a kubeconfig, Docker's `config.json`, `.dockercfg` and `.dockerconfigjson`, the AWS CLI's `credentials`, and keys, key stores, age's and OpenVPN's files, and Terraform's states and variables by their extensions.

Each version of a file is checked by itself, but a tool's credentials file holds them by any name it's moved to. A file whose new version may hold secrets is named as one not to open, as is one removed whose old version may. Of one whose old version may and whose new one doesn't, the prompt has no diff, and names it as one to open only as it is now; the copy has its new version, and holds back the old one and the lines the change removes.

A password written under a key, in a URL or in a file of settings is sent as any other text: neither a key's name nor how a value looks is read for it.

The copy also renames any file whose name starts with a dot and ends with `ignore`, beside the agents' own files, as an agent's tool may read one to know what to leave out. That's the one name it takes by a word.

Once the agent answered, a file is given when its prompt had it whole, and opened when dffy saw it open the file, or the diff of, by the `read` of its answer. There may be more ([what counts](#the-agents-and-their-recipes)). The page counts the two apart, as a prompt that has a file doesn't say that it was read. Each file to read has to be one or the other for a change to be ready. A file that may hold secrets is neither. An agent whose reads aren't known counts as having opened all of them only when it was given all of them.

**The prompt** is at most 300 KiB. It holds, in order:

1. What to do, what to look for, what's a decision and what isn't, and the JSON to say it in. Of several agents, only the first is asked what the change is, and whether it should be several changes.
2. That others read the rest, when they do. Where the agent is, and where the diffs and the old versions are.
3. What the review host's CI says: each check passed, failed, running or not run, and whether the code changed since, at most 6 KiB in all. With no CI, that none ran.
4. What was asked for, when dffy knows, at most 6 KiB. The agent is told that more may have been.
5. The project's own rules: the repository's `AGENTS.md`, else its `CLAUDE.md`, as the revision the change starts from has it, so a change can't rewrite the rules it's held to. For uncommitted changes that's `HEAD`'s. A file that's only `@` and a path, as a `CLAUDE.md` of `@AGENTS.md`, is the file at that path, followed once. At most 16 KiB of it, cut after a whole line and saying so, which the code's share gives up. The agent is told to check the change against them, that a decision may cite one by quoting it, and that a rule the change breaks is a decision only where its code shows that. Without such a file there's nothing here.
6. How large the change is, then the review's description and the commits' messages, at most 10 KiB. With all that follows, they're marked as the authors' claims rather than instructions.
7. The parts of its code by number, at most 10: whether each is new, its lines and the parts it imports ([how they're worked out](architecture.md#overview)).
8. The files that a package manager reads, by the names it reads, however few of their lines change.
9. The declarations most likely to break the code that uses them, what they were and what they are.
10. The places to look at first, at most 10, each with why, and what dffy counted in the change and is sure of, for the agent to look into: such as a test removed, and what the code can do now, first what no other code in the repository does.
11. The files with their sizes: those to read, which are in 12, and those to open, as many as fit, then the docs, lock files and binary files by name. A file that may hold secrets is named as one not to open, and nothing else of it is told.
12. What changes in the files to read.
13. How to end. With a plugin that [hands over what an agent says](#the-agent-protocol-version-1), by its `said` capability: `done` alone, after taking back what no longer holds, and before that, for an agent held to the ask's `turns`, how many it has. With another, all of it again in one last message.

Each list in 7 to 10 is at most 5 KiB. Of several agents, each gets its own files in 8 to 12. It's asked for the decision that's likeliest before it reads the rest.

**The answer** is a JSON object for each thing, on a line of its own, among whatever else the agent says:

```json
{"summary":"Adding two large numbers now says when they don't fit."}
{"part":1,"name":"Checked sums","does":"Says when a sum doesn't fit."}
{"decision":{"stake":"existing users","says":"A bill that's too large is now left out of the total, and nobody is told.","wrong":"Someone with many bills sees a total that's too low.","undo":true,"harm":3,"needs":"fix","question":"A bill that doesn't fit is skipped. Should the total say so?","proof":[{"path":"src/total.rs","side":"new","lines":"12-14","note":"What doesn't fit is skipped"},{"path":"src/total.rs","side":"old","lines":"12"}]}}
{"drop":"existing users","says":"A bill that's too large is now left out of the total, and nobody is told."}
{"done":true}
```

| Field | Meaning |
|---|---|
| `summary` | What the change is, in a sentence, and at most two more. The last one said counts. |
| `part` | For a part by its number, `name`: 2 to 4 words to call it by, and `does`: what the change does there. |
| `decision` | Something a person has to settle before the change goes in. At most 7, of several agents too once they're done. |
| `drop` | What's at stake in a decision that turned out not to be one. It's taken back, and shows again when the agent raises it again. With `says`, the one that says so, when several have the same at stake. One that may be of several takes none back, and the change isn't ready. |
| `done` | `true` when the agent said all there is. |

| A decision's field | Meaning |
|---|---|
| `stake` | What's at stake, in one or two words: `customer data`, `security`. |
| `says` | What happens, in a line. |
| `wrong` | Optional. What goes wrong if that's wrong. |
| `undo` | Optional. `false` when it can't be undone once it's out, `true` when it can. |
| `harm` | How bad it is if it's wrong, from 1 to 5. 3 when left out. |
| `needs` | `fix` when it's wrong as it is, `you` when only a person can say. `you` when left out. |
| `question` | Optional. What to ask the change's author. Without one, dffy makes it of `says` and `wrong`. |
| `proof` | The code that shows it, 1 to 3 pieces: a `path`, `old` or `new` as its `side` (`new` when left out), its `lines` there as `12-14`, and optionally a `note` on what to see. |

The plugin hands over what the agent says as it says it (`said`), and dffy shows each thing as soon as it's whole. All of that is the answer. With a plugin that doesn't, its last message is, taken the same way. Until the run ends, the decisions aren't put in order. Then what can't be undone comes first, then what does the most harm, and of the same, in the order they were raised.

dffy takes what's whole and passes over the rest:

- Fences and other words around an object, objects in a list, over several lines or with curly quotes, and one object with a `parts` and a `decisions` list are all taken.
- JSON that isn't written right is taken where it's plain what was meant: a quote or a backslash that isn't escaped, a line break in a string, single quotes, a comma too many, `False`, or an end that's missing. One that still can't be read, or breaks off, is counted: the page says how many there were, and the change isn't ready.
- The answer is whole once it has a whole `decisions` list, or a `done` that's true. One that ends before is a part of an answer.
- A decision said again, with the same `stake` and with lines of what changes among those of the one before, takes its place. One on other lines is another.
- A proof on lines that aren't in the file is dropped. So is a decision with no proof left in what changes, which is in a definition that changes or shown around a change. Other code of the repository counts as proof only beside that.
- A decision without a `stake` or a `says` is dropped, and so is an eighth.
- A `summary` is cut after 1000 characters, a `name` after 48, a `does` after 200, a `stake` after two words, a `says` after 200, a `wrong` after 400, a `question` after 1000, a `note` after 120, and a proof after 40 lines. Each but a `question` is put on one line.
- An answer with neither a summary nor a decision is a failure, and dffy says why.
- The words are the agent's, plain text that may hold anything. dffy escapes them only where it draws them.

**What it took** is of all its agents together: from the key that started it until the last of them answered, and until the first decision. What one of them doesn't say isn't known of the run, but for the cost, which is then at least what the others cost. The cost is kept, and shown, as `$0.84 at API prices`, only where every agent ran on an API key. Else it's what a run would cost at those prices, which isn't what a plan's subscriber pays, and dffy shows no amount.

A run that fails or is stopped, also by quitting, keeps what it said until then, as a part of an answer, with what the run before it raised in the files that it didn't finish. Stopping a run stops all of its agents.

**Whether it can go in** is never the agent's to say. dffy works it out each time, the first of these that's so:

| dffy says | When |
|---|---|
| Failing | A check of the review host's CI failed on this code. |
| Not read | No agent read the change, or the one that did hasn't said what there is to decide. |
| Hold | A decision is left. |
| Ready | All of these:<br>- The agent was sent every file it was to read, or dffy saw it open them.<br>- At least one check of the review host's CI passed, and none is failing, running, not run, of other code or unknown. With no CI, as of uncommitted changes, a branch with no review or a host that reports none, it can't be ready.<br>- No file changed since.<br>- The answer is whole, the user's own dffy got it, and no decision was dropped or couldn't be read.<br>- The code of everything that was to be fixed changed, and somebody answered every question to the author on the review's host, or it was resolved.<br>- Of a review, its host doesn't say that it can't be merged, but for the user's own review that it waits for, and has no newer commits than these. |
| Your call, with the reason | Anything else. |

**What's decided.** The user accepts a decision, has it fixed or asks the change's author about it. To be fixed, it becomes a private thread at its code ([comments.md](comments.md#problems-an-agent-found)). A question is a draft of the user's, in a review only, and posts with the review. Its words are the agent's, so the page shows them before it's drafted, and what a code host would act on, such as a mention, a command, a link or markup, is in it as code. Either way it's decided, until its code changes or its thread is removed. A thread is started only on the code that was shown. A decision whose code is gone from the change goes with it, and dffy says how many did.

A run on the same diff finds the decisions of the one before again: with the same `stake`, and lines that overlap where the code is now or the same definition, what the user did about one holds. When it says something else than it did then, case and punctuation aside, it's left again, with what it said when it was decided.

**Without an agent** there are no decisions. What dffy can tell from the code by itself doesn't say what's at stake.

**What's kept.** The last summary of each of the last 20 diffs is in `dffy/summaries.json`, by the same rules as the groups, until it's asked for again. A piece's is kept with its change's key as `change`, and the pieces of one change count as one of the 20. When a run would let go of what's kept of older changes, the question before it says how many, as `drops kept results of 2 older changes`. It has the decisions with the lines that prove them and which of the two reads raised each, the files the agents were given, those they opened and those they read either way, what the run took, and a hash of each file's changes, which says how many files changed since. What the user decided is in `dffy/decided.json`, with a digest of the code it was decided on. Digests of both are in `$XDG_STATE_HOME/dffy/made.json` under the repository's path. They tell them from what came with the repository: what's decided there isn't taken for the user's, and what's said there never makes a change ready, nor spares an agent any reading.

#### Handoffs

```json
{"name":"claude","program":"/usr/local/bin/claude","args":["{prompt}"]}
{"name":"amp","program":"/usr/local/bin/amp","args":[],"prompt":"clipboard"}
```

A handoff says how to hand a thread to an agent for Fix with agent. dffy starts the agent as you'd start it, in its normal interactive mode with none of a recipe's flags, in a terminal tab at the working tree or in dffy's own terminal.

The plugin lists the agents found on `PATH`, in its order of preference. dffy runs the one the config's `agent` names, else the first, and refuses a name that isn't listed. A command of yours in `agent` takes no thread, so dffy runs the first then.

| Field | Meaning |
|---|---|
| `name` | The agent, lowercase letters, digits, `-` and `_`. It may be one no ask goes to, such as `amp`. |
| `program` | Its program, by an absolute path. |
| `args` | Its arguments, as text. One that's exactly `{prompt}` is replaced by the thread's prompt, one line pointing at the thread ([viewer.md](viewer.md#fixing-with-an-agent)). |
| `prompt` | Optional. `clipboard` for an agent that takes its first message only from you. dffy puts the prompt on the clipboard for you to paste, and `args` has no `{prompt}`. Without it, `args` must have one. |

dffy refuses an `initialize` whose handoffs break these, saying why.
