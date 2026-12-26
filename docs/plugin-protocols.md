# Plugin protocols

Every plugin is a program of its own, found beside dffy or on your `PATH`, speaking JSON over its standard input and output. Code-host logic lives only in plugins, so dffy itself never touches the network.

## The renderer protocol, version 1

A renderer is an executable named `dffy-render-<name>`, where the name is lowercase letters, digits, `-` and `_`. dffy runs it with no arguments, writes one JSON request to its stdin and closes it, then reads one JSON answer from its stdout.

```json
{"version": 1, "path": "docs/README.md", "old": "# Title\n\nOld text.\n", "new": "# Title\n\nNew text.\n", "width": 72, "background": "dark"}
```

| Request field | Meaning |
|---|---|
| `version` | `1`. |
| `path` | The file's path in the repository. |
| `old`, `new` | The two sides' whole text, or `null` for a side that doesn't exist. |
| `width` | Roughly the columns a pane has for text. Wrap tables and other wide blocks to it. |
| `background` | `dark` or `light`, for renderers that pick colors. |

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

`old` and `new` are each a list of blocks, or `null` when the request's side was. A block is a piece of the document that only changes whole: a heading, a paragraph, a list item, a table row.

| Block field | Meaning |
|---|---|
| `kind` | Any word for what it is (`heading`, `paragraph`, `list-item`, `code`, `table-row`...). Part of the block's identity. |
| `source` | `[start, end]`, the 0-based source lines it comes from, `end` excluded, within the side's lines. |
| `lines` | The lines on screen, each a list of spans. A span is a string, or an object with `text`, a `style` list and, for a link, its `url`. No span holds a line break. |
| `language` | Optional, for a code block: its language (`rust`, `py`, `sh`), highlighted by dffy when it knows it. |

An empty `source` range, `[n, n]`, is a block drawn from no source line, such as a blank line between blocks. It gets no line number and is never marked moved. Make such a blank line its own block.

| Style | Drawn as |
|---|---|
| `bold`, `italic`, `underline`, `dim` | That attribute. |
| `code` | The theme's string color. |
| `link` | Underlined, in the theme's function color. The target goes in the span's `url`. |
| `heading` | Bold. With `level` 1 also underlined, and levels 1 and 2 in the theme's keyword color. |
| `syntax-<role>` | A theme's syntax color, such as `syntax-keyword` or `syntax-string`. [themes.md](themes.md) has the roles. |

- Unknown names and fields are ignored. Escape sequences aren't interpreted: control characters show escaped.
- To fail, answer `{"version": 1, "error": "what went wrong"}`. dffy shows the message whatever the exit status. Any other answer counts only with exit status 0.
- dffy refuses an answer in a version it doesn't speak. Answer a request in a version you don't speak with an error.
- This protocol isn't experimental. A change that breaks renderers bumps the version. New optional fields and style names don't.

**How dffy diffs blocks.** A block's identity is its `kind`, its words with each one's style and link target, and its `source` lines, ignoring trailing whitespace. A block is unchanged only when its source is.

Within each run of changed blocks, a removed block pairs with an added block of the same kind and similar text, and the words that changed in a pair are emphasized. A changed block whose identity is among the other side's changed blocks is marked moved.

**When it runs.** A renderer runs in the background, only when a file of its type is about to show rendered. The file's lines show until the answer arrives. Moving to another file, pressing `r` again or quitting stops it.

A renderer that takes longer than 500ms is killed with every process it started. Then, or when it crashes or prints something that isn't a valid answer, the file keeps its lines, with a note.

dffy doesn't retry a failed file until the file changes or `r` turns rendering on again. stderr is discarded, and answers over 64MB are refused.

Answers are kept in the disk cache (`cache`), keyed by the renderer's name, its program's modification time and size, both sides' contents, the width and the background.

### Writing your own

You can write a renderer in any language. It reads all of stdin, renders each side that isn't `null`, and prints the answer. A few rules make its diffs read well:

- Make each block as small as one change a reader would notice: a paragraph, an item, a row. A whole table as one block shows a one-cell edit as the whole table replaced.
- Leave paragraphs on one line. dffy wraps them. Wrap only what has its own layout, like tables, to `width`.
- Answer within 500ms.
- Point `source` at the right lines. Copies and `e` use it.

For example, to show CSV files as rows of cells, save this as `dffy-render-csv`, make it executable, put it on `PATH`, and add `render = csv:csv` to the config:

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

`plugins/markdown` is a fuller example in Rust.

## The review protocol, version 1

The protocol is experimental. It changes in place, without a new version number, and dffy and the plugins in this repository change with it. It knows nothing of any host: the plugin names its reviews, events, labels and groups, and dffy draws them.

**Designed for.** Each message is checked against these hosts before it's added or changed. [design.md](design.md#designed-for) maps [the checks](#the-checks) onto them.

- GitHub pull requests through `gh`: a pending review that a submitting event sends, threads resolved by id, and `yours` for a PR you opened.
- GitLab merge requests through `glab`: draft notes published together, discussions resolved by id, an approval as an event, and `yours` for its author.
- Gerrit changes:
  - a patch set as the head, and a newer one as `head/moved`
  - drafts published with a reply
  - comments ported from older patch sets and placed by their anchors
  - votes on several labels
  - a thread resolved by a reply sent from `resolves`
  - the owner as `yours`
- A review with no host, kept in the repository: no `url`, `watch` or `checks`, its own `detect` and `list`.

**Program.** An executable named `dffy-review-<name>`, found as [plugins.md](plugins.md#where-dffy-finds-plugins) says. Names are lowercase letters, digits, `-` and `_`.

**Framing.** [JSON-RPC 2.0](https://www.jsonrpc.org/specification) over stdin and stdout, one message per line: a JSON object, then `\n`.

- Requests carry an `id` (dffy's are numbers) and get one `result` or `error`.
- Notifications carry no `id` and get no answer.
- stderr isn't shown, except that its last line goes in dffy's message when the process exits.

**Lifecycle.**

- One process per repository. The viewer starts it on first use, after its first frame. `dffy pr` starts it before the viewer, which takes it over.
- dffy starts it in the root of the working tree, in a session of its own, so a password prompt fails instead of reaching the screen. That session is its process group, which dffy kills when it quits.
- `initialize` comes first, and requests made before its answer wait. A plugin that answers it with an error, or writes anything but a JSON object before answering, is refused and not started again.
- If the process exits otherwise, its unanswered requests fail. dffy restarts it after 1, 2, 4, 8 and 16 seconds, so at most 5 times in a row, and a process that ran a minute starts the count over.
- A restarted process is sent `watch`, `checks/watch` and `idle/changed` again. Running requests aren't resent: a `post` resumes at the next `P`.
- On quit, dffy sends `shutdown` and `exit`, then kills the process group. While a `post` runs, a second quit or a signal cancels it, and dffy waits up to 30 seconds for it to end. The plugin stops between drafts, so what it posted gets its refs.
- dffy also starts the plugin just for `initialize`, when the cache has no answer, and for `dffy doctor`, in a repository or not. These are killed once answered, or after 2 seconds (`initialize`) or 3 (`doctor`).
- The plugin gets dffy's environment, with `DFFY` set to the path of the dffy that started it.

**Messages.**

| Message | Kind | When |
|---|---|---|
| `initialize {protocol, client}` | request | First. `client` is `{"name":"dffy","version":"…"}`. |
| `list` | request | The review command without an id, and "Open review…" (`O`). |
| `detect` | request | Plain `dffy` on a branch, without revisions or paths. The viewer doesn't wait for it. |
| `prepare {id, known}` | request | The review command with an id, a review picked from the list, or the first `comments/changed` after a `post`, for the comments of the review that's open. |
| `pull {id, known}` | request | `p`. |
| `dryRun {id, drafts, resolves}` | request | While there are drafts and no post runs: shortly after your drafts change, after a `prepare`, `pull` or `post` ends, and as the `P` dialog opens when the last answer is older than the drafts. |
| `post {id, event, labels, summary, drafts, resolves}` | request | `enter` in the `P` dialog. dffy first moves the local review's drafts shown on the review into the review's comments file. |
| `doctor` | request | `dffy doctor`. Never cached. |
| `shutdown` | request | On quit. Answers `null` once every running request is answered. |
| `exit` | notification | After `shutdown`. The plugin exits. |
| `$/cancelRequest {id}` | notification | Cancels a request: a `prepare` or `pull` when another review opens or you update, a `post` on a second quit or a signal, and any request whose answer dffy can no longer use. |
| `watch {id}` | notification | To a plugin that watches: the review dffy shows, `null` for none. |
| `checks/watch {id}` | notification | To a plugin that has [checks](#the-checks): the review whose checks dffy shows, `null` once it doesn't. |
| `idle/changed {idle}` | notification | To a plugin that watches or has checks: `true` after 10 minutes without a key on a review, `false` at the next key. |
| `session {request, session}` | from the plugin | During `prepare` or `pull`: the review's [session](#the-session), once its commits are in the clone. dffy opens it at once. |
| `progress {request, progress}` | from the plugin | Done of all, such as `100/312`, for the status bar. |
| `comments/apply {request, ops}` | from the plugin | Operations for the review's comments file ([Comments](#comments)). Applied until the plugin answers `request`, ignored after. |
| `head/moved {id, head}` | from the plugin | The review's head on the host, when it isn't the session's, or no longer. dffy says there are new commits. |
| `comments/changed {id}` | from the plugin | The review changed on the host since its comments were imported, by a `post` too. Once for each import. dffy says there are new comments, or after a `post` sends `prepare`. |
| `checks/changed {id, head, checks, merge, error}` | from the plugin | How the review's [checks](#the-checks) stand: once after each `checks/watch` that names it, then as they change. |
| `log {message}` | from the plugin | Words for the status bar, such as why watching failed. |

**Concurrency.**

- dffy drops a push about a review it doesn't show.
- Of `prepare`, `pull` and `post`, one runs at a time. `list`, `detect` and `dryRun` run beside them. A `prepare` or `pull` cancels the one running.
- Nothing starts while a `post` runs, and a `post` is refused while a `prepare` or `pull` runs.
- dffy locks the review during a `post`, so a second viewer's `post` of it is refused. A plugin should still refuse a `post` while another runs for the same review.
- Answer requests on threads of their own, so a `dryRun` answers while a `prepare` downloads. Stop a cancelled request where you can, and answer it with error `-32800`.

**Answers.** The examples are dffy-review-github's.

`initialize` answers [the description](#the-description), at once and from nothing but the plugin itself.

`list` answers the reviews to pick from:

```json
{"reviews":[{"id":"7","title":"Spell out five","author":"octocat","url":"https://github.com/acme/widgets/pull/7","head_ref":"five","reason":"current_branch"}]}
```

- Each review has an `id` and an optional `label`, as a session does, and is listed once.
- `reason` is `current_branch`, `review_requested` or `mine`, which dffy titles and lists first, in that order.
- A review listed for another reason may carry a `group`, the title it's listed under. Groups keep the order they first appear in, and a review without one goes under `Other`.
- dffy counts your drafts itself.

`detect` answers `{"review":{…}}` with the session of the open review of what's checked out, or `{"review":null}`. That's the branch's review, or whichever the host ties to the commit, as Gerrit does by its Change-Id.

`detect` runs on every start of `dffy`, so answer from what the plugin keeps when you can. dffy then prepares the review and keeps showing what plain `dffy` shows, with the review's comments and status.

`prepare` sends a `session`, then `progress` for each page of threads written, and answers `{}` once the threads are in.

- If it answered the session from what it kept and the head turns out not to be the host's, it pushes `head/moved`.
- If the host then says otherwise of the session on the same head, such as `yours`, it sends the session again, and dffy takes the last one.

`pull` does the same after fetching the head, with a session on the new head.

`dryRun` answers `{"drafts":[…]}`, a [plan](#a-plan) for each draft in the order they came. It sends and writes nothing.

`post` sends `progress` for each draft, then answers:

```
{"unposted":[…],"posted":9,"failed":3,"pending":4,"url":"https://github.com/acme/widgets/pull/7#pullrequestreview-2001","last_reviewed_head":"<commit>"}
```

`unposted` holds a `skip` plan for each draft not posted ([The post request](#the-post-request) has every field). With no drafts and an event that `submits`, it submits what's pending on the host.

`doctor` answers checks, which dffy shows under the plugin:

```json
{"checks":[{"name":"gh","ok":true,"detail":"gh version 2.62.0","brief":"gh 2.62.0"},{"name":"auth","ok":false,"detail":"not logged in"}]}
```

| Check field | Meaning |
|---|---|
| `name` | A short name for what the plugin needs. |
| `ok` | Whether it's fine. |
| `detail` | A line saying what was found. `dffy doctor --verbose` shows it. |
| `info` | Optional. `true` on a check that's fine but only notes something, marked `·` rather than `✓`. |
| `brief` | Optional. The few words folded into the plugin's one row in place of `detail`. |

Answer `doctor` within 3 seconds, or dffy shows none of its checks.

**Errors.** A failed request answers JSON-RPC's `error`, `{"code":…,"message":"…","data":…}`, and dffy shows the message.

| Code | Meaning |
|---|---|
| `-32601` | A method the plugin doesn't have. dffy says the plugin may be older than dffy. |
| `-32602` | A request the plugin can't take, such as an unknown event or an id that isn't its own. |
| `-32800` | Cancelled. |

`data`, when there is one, says what was done before the failure, in the result's shape: a `post` stopped midway says what it posted. An error after a `session` leaves the session good and the viewer open. Before a session, the review command exits with the error.

**Compatibility.** `initialize` names the protocol both ways, and each side refuses another and says which it speaks. Both sides ignore fields and notifications they don't know. A plugin that can't initialize adds no command and isn't asked for the branch's review. One without `doctor` shows no checks of its own.

### Comments

dffy keeps each review's comments file ([comments.md](comments.md#where-the-file-is)), and the plugin never reads or writes it. Each request carries only what it needs of the file.

A host's comment may hold fields of the plugin's own, prefixed with its name, such as `github_thread`. dffy keeps them and hands them back wherever a request names that comment: in `known`, in a reply's `in_reply_to`, and in `resolves`.

**`known`**, in `prepare` and `pull`: an entry for each comment with a `ref`, for the plugin to merge what it imports. Empty while dffy has no file for the review.

```json
{"ref":"github:PRRC_kwDOA","anchored":true,"pending":true,"github_thread":"PRRT_kwDOA"}
```

| Field | Meaning |
|---|---|
| `ref` | The comment's. |
| `anchored` | `true` when it has its lines and anchor. An import that can't read its lines again can leave them as they are. |
| `pending` | `true` while it's marked `pending`. |
| others | The plugin's fields. |

An import sends each thread's `resolved` as the host has it, with `host_resolved`. A resolve or reopen made in dffy and not sent yet is kept, and only `host_resolved` changes.

**`drafts`**, in `dryRun` and `post`: your [drafts](comments.md#drafts), in the file's order, with those of the local review's file shown on the review. A comment by someone else, such as an agent, is never sent, because it would go out under your name.

```json
{"id":"9f3c2a71b04e5d18","path":"src/lib.rs","side":"new","start":{"old":12,"new":12},"end":{"old":null,"new":14},"text":"This can overflow.","anchor":{"before":["…"],"lines":["…"],"after":["…"]},"distance":0}
{"id":"1b7e94c0d25a6f03","path":"src/lib.rs","text":"Same here?","in_reply_to":{"ref":"github:PRRC_kwDOA","github_thread":"PRRT_kwDOA"}}
```

A draft has whichever of the comments file's `id`, `path`, `old_path`, `side`, `start_side`, `start`, `end`, `anchor`, `distance`, `text` and `suggestion` it holds, and:

| Field | Meaning |
|---|---|
| `resolved` | `true` on a thread's first comment resolved before it's posted. It's posted, then resolved. |
| `in_reply_to` | For a reply, its thread's first comment: `{"ref":…}` with the plugin's fields when that's posted, else `{"id":…}`, a draft earlier in the list. |

**`resolves`**, in `dryRun` and `post`: the posted threads resolved or reopened in dffy and not sent, each with its first comment's `ref`, the state to send, where the thread is, and the plugin's fields:

```json
{"ref":"github:PRRC_kwDOA","resolved":true,"path":"src/lib.rs","side":"new","end":{"old":null,"new":14},"github_thread":"PRRT_kwDOA"}
```

**Out.** The plugin sends changes as `comments/apply`, a list of [`dffy comments apply`'s operations](comments.md#operations). dffy applies each message as it comes, all or none, under its lock.

- `upsert` by `ref` merges a host's comment field by field, the plugin's fields included. `set` and `rm` name a comment by `id` or `ref`. A `set` can't give a comment with a `ref` another one. Clearing it first can.
- `host_resolved` on a thread's first comment says whether the host has it resolved, as the plugin last saw. An import sets it, and so does sending a resolve. It's how dffy knows what goes in `resolves`.
- `gone` names the refs of `known` the host no longer has, once the plugin has read every comment. dffy removes them, keeping a thread that holds your drafts.
- If dffy can't apply some operations, it cancels the request. What the plugin sends until it answers is still applied, so a post's refs aren't lost.
- The viewer doesn't change the comments while a `post` runs.

**Posting.** A `post` sends each draft's `ref`, `url` and `pending` as soon as the host has it, so a second `post` never sends that draft again.

- A posted comment is marked `"pending":true` while it's in your pending review on the host.
- A draft the host refused gets the reason in its `post_error`, which goes once it's posted.
- When a `post` with an event that `submits` ends well, dffy clears every `pending`.

A message about a whole run, such as why a post stopped, goes in the file's `notice` (`{"op":"notice","notice":"…"}`). dffy shows it when it reads the file.

### The description

The description is `initialize`'s answer.

| Field | Meaning |
|---|---|
| `protocol` | `1`. |
| `command` | The subcommand dffy adds: lowercase letters, digits and `-`, starting with a letter, and not one of dffy's own subcommands or their aliases. |
| `noun`, `nouns` | What it reviews, singular and plural, up to 40 printable characters each. |
| `short` | Optional. What goes before a review's id in labels, `PR` in `PR #7`, up to 40 printable characters. The noun when left out. |
| `id_prefix` | Optional. What goes right before the id, `#` in `PR #7`, up to 8 characters. |
| `events` | Optional. The post dialog's choices, in order, 1 to 9. |
| `outdated_reply_warning` | Optional. What dffy says, once, before you reply to a thread the host marks outdated, up to 200 printable characters. |
| `capabilities` | Optional. What the plugin offers, `watch` and `checks`, as listed below. |

The capabilities are:

- `{"watch":true}` for a plugin that watches the review named in `watch`, pushes `head/moved` and `comments/changed`, and pauses while you're idle.
- `{"checks":true}` for one that reports a review's [checks](#the-checks) and pauses then too.

dffy sends `watch` and `checks/watch` only to a plugin that offers it, `idle/changed` to one that offers either, and never asks on a timer of its own.

Each event has these fields:

| Event field | Meaning |
|---|---|
| `id` | Sent as `post`'s `event`. Up to 40 lowercase letters, digits, `_` and `-`, starting with a letter. |
| `key` | One lowercase letter or digit that picks it. Not `j`, `k`, `l`, `s` or `v`. |
| `label` | Shown beside the key, up to 40 printable characters. |
| `done` | Shown in the status bar once it went (`approved`), up to 40 printable characters. |
| `submits` | `false` for an event that leaves the review open on the host, such as a pending review. `true` when left out. |

No ids or keys repeat. Without `events`, there's one: `{"id":"post","key":"p","label":"post","done":"posted"}`. dffy refuses a description that breaks these rules, and `dffy doctor` says why.

dffy caches the description on disk (`cache`), keyed by the program's path, modification time and size. A failure, or no answer within 2 seconds, is cached too. `dffy doctor` always asks again.

### The session

The session is what dffy opens: the review's commits and how to name it.

| Field | Meaning |
|---|---|
| `id` | The review, as the plugin's requests take it: one printable line of up to 200 bytes, not starting with `-`. It names the review's comments file too. |
| `label` | Optional. What to show for the id when it isn't the id itself, one printable line of up to 200 bytes. Labels read `<short> <id_prefix><label or id>`. |
| `title`, `url` | The review's, or `null` when the host couldn't be reached and nothing was kept, or there's no host. |
| `base`, `head` | Commits in the clone, as full ids (40 hex digits, or 64 in a SHA-256 repository). dffy shows `<base>...<head>`. |
| `last_reviewed_head` | The head of your last review, a full id, or `null`. The plugin keeps it. "Since last review" shows `<last_reviewed_head>..<head>`. |
| `state` | Optional. `open`, `closed` or `merged`, as the host last said. |
| `checkout` | Optional. A command that checks the review out, one printable line of up to 200 bytes, such as `gh pr checkout 7`. dffy never runs it. |
| `labels` | Optional. Up to 9 labels voted on beside the event, such as a Gerrit change's Code-Review and Verified. |
| `yours` | Optional. `true` when the review is the user's own, as the host says of whoever the plugin asks as. `false`, `null` or left out is someone else's. |

- dffy shows `checkout` where HEAD must be on the review's head, as for applying a suggestion.
- When `yours` is `true`, the overview treats the review's decisions as the user's own work's ([viewer.md](viewer.md#decisions-by-an-agent)).

Each label has these fields:

| Label field | Meaning |
|---|---|
| `name` | Up to 40 printable characters. |
| `values` | 1 to 9, in the order offered, each a whole-number `value` with a `label` of up to 60 printable characters. |
| `vote` | Your vote on the host now, one of the values. The neutral value when you haven't voted. |

No names or values repeat. The post dialog shows each label under the events, starting on your vote. dffy refuses a session whose `base`, `head` or `last_reviewed_head` isn't a full commit id, whose `yours` isn't `true`, `false` or `null`, or whose labels break these rules.

### The checks

A review's checks are how its CI went on the host, and whether the host would merge it. While dffy shows them, it names the review in `checks/watch`, and the plugin pushes `checks/changed`:

```json
{"id":"7","head":"<commit>","checks":[{"name":"build","state":"failed","required":true,"reason":"2 tests failed","url":"https://ci.example.com/1"},{"name":"preview","state":"running"}],"merge":{"can":false,"why":["it conflicts with main",{"words":"it needs an approving review","waits":"review"}]}}
```

| Field | Meaning |
|---|---|
| `id` | The review. |
| `head` | The commit the checks are of, a full id. When it isn't the one dffy shows, dffy says which it is and doesn't count them for the shown one. |
| `checks` | Every check of that commit, in the order to show them, each once. Empty when there are none. |
| `merge` | Optional, left out while the host doesn't say. `can` is whether the host would merge. Otherwise `why` lists the reasons. |
| `error` | Optional. Why checks couldn't be read. Alone, none could, and dffy keeps what it had. Beside `checks`, only some could. |

Each reason in `why` is a string, or an object with `words` and, optionally, `waits`. A `waits` of `"review"` means it waits only for a review the user can give. When that's all, dffy says it waits for their approval.

Each check has these fields:

| Check field | Meaning |
|---|---|
| `name` | Up to 200 printable characters. Two checks of one name should be told apart in it. |
| `state` | `passed`, `failed`, `running` (not ended or not started), `skipped` (nothing to say), or `cancelled`. A host state that fits none is `failed`. |
| `required` | Optional. `true` when the host doesn't merge until it passes. |
| `reason` | Optional. For a failed one, a few words on why, up to 200 printable characters. |
| `url` | Optional. A web link to it. |

- The plugin owns how often it asks its host, stays well within the host's rate limit, and stops while you're idle.
- Send `checks/changed` only when what it says changed, and once after each `checks/watch`.
- dffy takes none of a message with a check that breaks these rules or is in another state, and says why. It drops a `reason` or `why` that isn't printable and a `url` that isn't a web link.

`crates/dffy/tests/fixtures/review-protocol/checks.json` holds both messages, and dffy's tests and dffy-review-github's check them.

### A plan

A plan says where a draft would post.

| Field | Meaning |
|---|---|
| `id` | The draft's `id` in the comments file. |
| `path` | Its file. |
| `plan` | `line`: on its lines, or a reply in its thread. `file`: a comment on the whole file. `skip`: not posted, so it stays a draft. |
| `line`, `side` | Where it goes at the review's head, when it has lines: the last line, on the `old` or `new` side. |
| `unsure` | `true` when the plugin chose `line` or `file` without the host's own diff of the file. dffy doesn't read it yet. |
| `reason` | For `skip`: why, in words for the user. |

A dry run skips only a draft whose lines, file or thread aren't on the host yet. A draft the host refuses for another reason is planned, refused while posting, and gets a `post_error`, and `post`'s `unposted` lists it as `skip` with the host's reason.

### The post request

- `event` is the `id` of a described event, or `post` when none are described.
- `summary` is the review's summary, left out without one. dffy removes it from the comments file once a post with an event that `submits` ends well.
- `labels` holds, by name, the votes that differ from the session's `vote`, such as `{"Code-Review":1}`. Without a change there's no `labels`.
- The plugin posts the `drafts` it's sent, and sends the `resolves`.

In the result:

| Result field | Meaning |
|---|---|
| `unposted` | A `skip` plan for each draft not posted. |
| `posted` | Counts the comments posted. |
| `failed` | Counts drafts not posted, skipped or refused, which don't hold the event back. |
| `pending` | Counts the comments your pending review had before the run. |
| `url` | The review's link, which `o` opens. |
| `last_reviewed_head` | A full id, set when the post recorded a new reviewed head, as it should after posting a comment or applying an event that `submits`. dffy never works it out itself. |
| `labels` | In the session's shape, set when the post changed a vote. It becomes the session's. |

## The agent protocol, version 1

The protocol is experimental, and changes in place as the review protocol does. The program is `dffy-agent`, found as [plugins.md](plugins.md#where-dffy-finds-plugins) says. Framing is the [review protocol's](#the-review-protocol-version-1): JSON-RPC 2.0, one message per line.

- dffy starts the plugin only on the first ask, on Fix with agent, or for `dffy doctor`, and it then runs for as long as dffy does.
- Requests run side by side. Each agent runs in a process group of its own, which a cancel kills.
- `shutdown`, `exit` and the end of stdin kill every running ask.
- If the plugin crashes, dffy starts it again and its asks end as failed.

| Message | Kind | When |
|---|---|---|
| `initialize {protocol, client, agent, model, effort}` | request | First. The config's `agent`, `agent-model` and `agent-effort` as they are, those unset left out. An `agent` that's a name picks the default agent, and one with a space is a command of yours. |
| `ask {agent, prompt, cwd, beside, untrusted, turns}` | request | An ask on a thread, or [to sum up a change](plugins.md#summing-up-a-change). Its fields are under this table. |
| `doctor` | request | `dffy doctor`. |
| `shutdown` | request | On quit. Kills every running ask and answers `null`. |
| `exit` | notification | After `shutdown`. The plugin exits. |
| `$/cancelRequest {id}` | notification | Cancels an ask. Its agent is killed, and the ask answers `-32800`. |
| `progress {request, progress}` | from the plugin | What the agent is doing, once each time it changes: `starting…`, `thinking…`, `writing…`, `running a command…`, `reading…`, `searching…`, or `waiting…` before a retry. |
| `said {request, text}` | from the plugin | What the agent says on its way to the answer. Sent only by a plugin with the `said` capability. |

An `ask` has these fields:

| Ask field | Meaning |
|---|---|
| `agent` | A listed agent's `name`. |
| `prompt` | Complete, up to a few hundred kilobytes, and sent as it is. For a thread, the thread [as a prompt](comments.md#as-a-prompt-dffy-comments-prompt). |
| `cwd` | The absolute directory the agent runs in: the working tree, [a copy of a change](plugins.md#a-copy-of-a-change), or an empty one. |
| `beside` | Optional. Another absolute directory it has to read. |
| `untrusted` | `true` when what it reads may be a stranger's, anything but the working tree. |
| `turns` | Optional. The most turns it may take, sent only to an agent listed with `turns`. |

In an `untrusted` ask, the agent runs without the parts of your own setup that reach past its restrictions, where its CLI can turn them off.

`said` comes in whole lines, batched within 200 ms, the last before the answer. Put together they're all of it, at most 1 MiB for an ask.

`initialize` answers the agents an ask can go to, and the [handoffs](#handoffs):

```json
{"protocol":1,"version":"0.7.0","agents":[{"name":"claude","default":true,"mark":null,"still":"runs your own hooks","turns":true},{"name":"codex","default":false,"mark":"read-only sandbox","still":"can read your other files"}],"handoffs":[{"name":"claude","program":"/usr/local/bin/claude","args":["{prompt}"]},{"name":"amp","program":"/usr/local/bin/amp","args":[],"prompt":"clipboard"}],"capabilities":{"beside":true,"untrusted":true,"said":true}}
```

| Field | Meaning |
|---|---|
| `version` | Optional. The plugin's own. |
| `capabilities.beside`, `capabilities.untrusted` | What of an `ask` it knows. dffy sends neither to a plugin that doesn't name it. |
| `capabilities.said` | The plugin hands over all an agent says on the way. Without it, dffy asks for the whole answer in the last message. |
| `agents` | Only the agents found that an ask can go to. |
| `agents[].name` | Lowercase letters, digits, `-` and `_`. dffy-agent's are `claude`, `codex`, `pi` and `custom`. |
| `agents[].default` | One agent is the default: the command of yours if any, else the one the config names, else the first. |
| `agents[].mark` | How its replies are labeled, `null` for none. |
| `agents[].still` | Optional. What it can still do in an `untrusted` ask, a few words after its name. |
| `agents[].with` | Optional. What of the config it runs with, at most 60 printable characters, such as `sonnet · low`. |
| `agents[].turns` | Optional. `true` when the plugin holds it to an ask's `turns`. |
| `handoffs` | Optional. The agents a thread can be handed to, some of which take no asks. |

`ask` answers the reply's text, its suggestion, the files the agent read and what it took:

```json
{"text":"Yes: the sum overflows past u32::MAX.","suggestion":"x.checked_add(y)?","read":["src/sum.rs"],"took":{"ms":130000,"first_ms":38000,"turns":20,"sent_tokens":412000,"wrote_tokens":9100,"usd":0.84}}
```

- `suggestion` is the answer's last ```` ```suggestion ```` block, taken out of `text`: its lines without a final line break, as in [the comments file](comments.md#the-file-version-1). An empty block removes the lines.
- The `suggestion` block's closing fence is at least as long as its opening one, and a fence inside another block opens none.
- `read` lists the files read in `cwd`, as relative paths, and in `beside`, as absolute ones, each once. `null` or left out when not known. An empty list means none.
- `stopped`, optional, is `turns` when the agent was stopped at the ask's `turns`. That's not a failure: `text` is its last message.
- `took`, optional, covers all runs of the agent's program. Each field is left out unless every run reported it. An ask that fails carries it in the error's `data` as `{"took":{…}}`.

| `took` field | Meaning |
|---|---|
| `ms` | How long the ask took, in milliseconds. |
| `first_ms` | Until the agent said something. |
| `turns` | How often its model answered. |
| `sent_tokens`, `wrote_tokens` | The tokens its model was sent, cached ones included, and those it wrote. |
| `usd` | The cost in dollars, as the agent's program says. |
| `api_key` | `true` when every run said it ran on an API key, so `usd` is what the key is charged. |

`doctor` answers checks in the review protocol's shape. The plugin looks for the agents again on each `doctor`. A check's name starts with its agent's, so `dffy doctor` folds them into one row per agent.

- For a built-in agent, it checks what `--version` says, that the recipe command's `--help` lists every flag the recipe uses, and for Claude and Codex whether they're logged in. Help that can't be read passes.
- An agent that isn't installed is a note (`"info":true`), and a failure only when the config names it or no agent can answer.
- For a command of yours, it checks that the program is found.
- For a name only Fix with agent starts, such as `amp`, it passes and says where asks go instead, and fails while it isn't installed.

Each probe gets 2 seconds, and dffy waits 3 seconds for the whole answer.

| Error code | Meaning |
|---|---|
| `-32601` | A request the plugin doesn't have. |
| `-32602` | A request it can't take: a missing field, a `cwd` that isn't a directory, or an unknown agent. |
| `-32800` | Cancelled. |
| `1` | The agent ran and failed. |
| `2` | The agent failed and isn't logged in. The message says how to log in: `claude auth login`, `codex login` or `pi auth login <provider>`. |
| `3` | The agent isn't installed. |

Error messages are for the user. `crates/dffy/tests/fixtures/agent-protocol/messages.json` holds a request and its answer for each, with programs under `@BIN@`, which each side's tests replace.

**Compatibility.** `initialize` names the protocol both ways, and dffy-agent refuses another, saying which it speaks. Both sides ignore fields and notifications they don't know.

**What dffy does with it.** The viewer asks on `a`, or on a comment of yours starting `@<name>`, always naming a listed agent.

- It writes the answer as a reply authored by the agent's `name`, with its `suggestion`, and the agent's `mark` as its `label`.
- That reply isn't posted until you adopt it, and your comment that asked stays [local only](comments.md#drafts).
- An answer that arrives while a review's post runs is written once the post ends.
- The `initialize` answer isn't cached, so a newly installed agent shows.
- If `initialize` doesn't answer in 2 seconds, the status bar says so, and the ask ends or the thread isn't handed off.
- On quit, dffy cancels running asks, sends `shutdown` and `exit`, waits up to half a second, then kills the plugin's process group.

### Handoffs

A handoff, an entry of `initialize`'s `handoffs`, says how to start an agent on a thread for Fix with agent: as you'd start it yourself, interactive, with none of a recipe's flags, in a terminal tab at the working tree or in dffy's own terminal.

| Field | Meaning |
|---|---|
| `name` | The agent, lowercase letters, digits, `-` and `_`. It may be one no ask goes to, such as `amp`. |
| `program` | Its program, by an absolute path. |
| `args` | Its arguments. One that's exactly `{prompt}` is replaced by the thread's prompt, one line pointing at the thread. |
| `prompt` | Optional. `clipboard` for an agent that takes its first message only from you: dffy puts the prompt on the clipboard, and `args` has no `{prompt}`. Without it, `args` must have one. |

The plugin lists the agents found on `PATH`, in its order of preference. dffy runs the one `agent` names, else the first, and refuses a name that isn't listed. A command of yours in `agent` takes no thread, so dffy runs the first then. dffy refuses an `initialize` whose handoffs break these rules.

### How dffy-agent reads each agent

dffy-agent runs each agent with its [recipe](plugins.md#the-agents-and-their-recipes), and reads the run like this:

| Agent | Replies marked | Answer | Failure | Not logged in |
|---|---|---|---|---|
| Claude | nothing | The final `result` event, or on `error_max_turns` its last message. | A `result` with `is_error`. | `claude auth status` exits 1. |
| Codex | `read-only sandbox` | The last completed `agent_message` item. | `turn.failed`, or an `error` event with no answer. | `codex login status` exits 1. |
| Pi | `read-only tools` | The last assistant message's text. | That message stopped on an error, an abort or the length limit. | stderr says `No API key found` or `No models available`. |
| A command of yours | `custom` | Its stdout. | A non-zero exit. | Not checked. |

With no reason in the output, a failure's reason is the first stderr line starting `error:`, else the last line.

What each reports besides its answer:

| Agent | Streams | Files read | Turns | Tokens | Cost |
|---|---|---|---|---|---|
| Claude | Each line as written | Those its Read tool gave | `num_turns` | Its `usage` | `total_cost_usd`, Claude Code's own estimate, with `api_key` when its `init` event's `apiKeySource` is `user`, `project`, `org` or `temporary` rather than `oauth` |
| Codex | Each message | Those a command of its printed | Not known | `usage` of `turn.completed` | Not known |
| Pi | Each line as written | Those its `read` tool gave | Each model message | Each message's `usage` | Each message's `cost`, unless all are 0 |
| A command of yours | Each line it prints | Not known | Not known | Not known | Not known |

A file counts as read once any of its lines were shown to the agent by a call that succeeded, inside the agent's directory or the one beside it. Searching and listing don't count.

Codex only says which command it ran, so a file counts only for a plain `cat`, `head`, `tail`, `nl` or `sed -n` with line numbers, alone or piped into one another. Codex may have read more than it's credited with.
