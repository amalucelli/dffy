# Architecture

This page maps dffy's crates and modules, and how data moves through them. [design.md](design.md) has the rules a change follows. The reference workload is the Linux kernel repository, where `v6.0..v6.1` changes 13,168 files.

## The big picture

dffy is a library, `dffy-core`, that decides what a diff means, and thin frontends in `crates/dffy` that show it. The comments and review session sit between them, and the JSON form of the model is written in one place for every frontend that speaks JSON.

```mermaid
flowchart TB
  frontends["Frontends in crates/dffy: the viewer, printed output, pager mode, --json, dffy mcp, the control API"]
  review["review: the comments file, threads and review session"]
  encode["encode: the one JSON form of the model"]
  core["dffy-core: diffs, rows, positions, navigation, search, outline, overview"]
  dgraph["dffy-graph: graphs drawn as text, also for plugins/mermaid"]

  frontends --> review
  frontends --> encode
  frontends --> core
  frontends --> dgraph
  review --> core
  encode --> core
```

At run time, the viewer talks to other processes, never linking them in:

```mermaid
flowchart LR
  viewer["dffy, the viewer"]
  dffyd["dffyd: one watcher per repository, and the control socket"]
  clients["dffy ctl, dffy mcp, dffy comments listen"]
  nav["dffy __navigate: the definitions index"]
  plugins["Plugins: renderers, review, agent"]
  host["gh, for GitHub"]
  agents["Claude Code, Codex, Pi"]

  viewer <-->|"file events, registration"| dffyd
  clients <-->|"control socket"| dffyd
  viewer -->|"go to definition"| nav
  viewer -->|"JSON over stdin and stdout"| plugins
  plugins -->|"dffy-review-github"| host
  plugins -->|"dffy-agent"| agents
```

## Crates

| Crate | What it is |
|---|---|
| `crates/dffy-core` | The engine, which decides what a diff means. Versioned on its own, not published, with a 0.x API. |
| `crates/dffy` | The binary that shows it in a terminal. It's also a library so the benchmarks can reach it, with no supported API. |
| `crates/dffy-graph` | Graphs drawn as text, for the Mermaid plugin and for dffy. Versioned with the plugins, not published. |
| `crates/xtask` | The perf gate and the comparison with other diff tools. |
| `plugins/*` | `markdown`, `mermaid`, `review-github` and `agent`. Each is a program of its own, never linked into dffy. |

## `dffy-core`

Core decides and the host draws. Core decides which lines changed, what each line is (modified, moved, reformatted), the rows of each arrangement, where a position is, where navigation goes and what a search matches. The host supplies the executor, text measurement, colors and drawing. Core has no terminal code and no code-host knowledge.

Core has no thread pool or event loop. The host runs the work `Document::missing` names on its own threads. A few calls fork scoped threads for one job and join them before returning: parsing two sides at once, the status scan, rename scoring. The watcher and the cache's trimming run their own threads.

A module imports only from its own layer and the layers below it:

```mermaid
flowchart TB
  L3["Layer 3: document, annotation, navigate, outline, overview"]
  L2["Layer 2: git, watch, cache"]
  L1["Layer 1: highlight, structural"]
  L0["Layer 0: diff, patch, view, conflict"]

  L3 --> L2 --> L1 --> L0
```

| Layer | Modules | Built on |
|---|---|---|
| 0 | `diff`, `patch`, `view`, `conflict` | memchr and rustc-hash. No git, no tree-sitter, no I/O or threads. |
| 1 | `highlight`, `structural` | tree-sitter |
| 2 | `git`, `watch`, `cache` | gix and the filesystem |
| 3 | `document`, `annotation`, `navigate`, `outline`, `overview` | Everything below |

Layer 1 is the exception: `highlight` and `structural` store results through `cache` and name blobs by `git::ObjectId`, and the grammar registry hashes grammar identities with gix. `suggest` imports nothing, and `git` uses it.

| Module | What it owns |
|---|---|
| `diff` | The hunk model and the line diff. `diff::intraline` is token emphasis inside changed lines. |
| `view` | What a frontend draws, short of how it looks: line states, headers, rows per arrangement, syntax runs. No widths, colors or cells. |
| `patch` | Unified diffs read as text: the line-at-a-time parser and the builder that collects its events into commits and files. No I/O. |
| `highlight` | tree-sitter highlighting of the requested lines. The host builds the grammar registry and passes it in (`Registry::builtin`). A grammar loads on first use, and its identity goes into cache keys. |
| `structural` | The syntax diff: anchoring, per-region matching, the result cache. |
| `conflict` | A conflicted file's regions, a choice per region, and the text the choices resolve to. |
| `git` | Revision resolution, streaming change enumeration, content loading, and one side of a diff as a whole (`Snapshot`). |
| `git::spec` | `git diff`-style arguments resolved to a diff's two sides. |
| `git::tree` | Tree diffs as ordered merge-joins that skip equal subtrees. |
| `git::status` | The working tree's side: a parallel stat scan of the index, then the untracked walk. |
| `git::rename` | Rename detection after enumeration. |
| `git::changes` | A diff's file list kept current for watch mode. |
| `git::checkpoint` | The working tree written as a commit under `refs/worktree/dffy/checkpoints/<n>`, the last 5 kept. Taking one never touches the index, `HEAD` or the working tree. |
| `git::conflict` | A conflicted file as the index and working tree have it, and writing a resolution. |
| `git::stage` | Staging, unstaging and discarding lines. It works out all of what's written first, and writes it only while the index and the file are what it was worked out on. `git apply` writes the index. |
| `git::suggestion` | Replacing lines on disk for a review suggestion, never the index. |
| `git::worktree` | Working-tree files as git reads them, after its conversions and filters. |
| `git::paths` | Two files or folders compared outside git, behind the same `Repo` handle. Results come back in path order. |
| `git::stats` | Line counts kept in the disk cache (`StatStore`). |
| `watch` | The file watcher: inotify and FSEvents backends, coalescing, ignore rules, polling. |
| `cache` | The content-addressed disk cache every dffy process shares. |
| `document` | A diff as a frontend shows it, one file at a time. `document::blocks` is rows a host inserts among a file's rows. `document::folds` is the part of a diff a host chooses to show, with the rest folded. |
| `annotation` | Line ranges something outside the diff holds on to, such as comments, and where they land on a version of the file. |
| `navigate` | Go-to-definition at one side of a diff, by matching names. |
| `navigate::imports` | Each language's imports mapped onto the side's paths. |
| `navigate::resolve` | A lookup's candidates ordered by what the asking file says of the name. |
| `navigate::references` | A name's uses at a side, a step of files at a time. |
| `navigate::names` | The names on a line of code a frontend offers. |
| `navigate::manifests` | The packages a manifest says it depends on. |
| `navigate::direct` | The files one file imports, with no index. |
| `navigate::store` | A process's definitions in an unlinked file, read back by position, not on the heap. |
| `outline` | What one file's changes do to its definitions, and whether the file is code, tests, docs or other. |
| `outline::declaration` | A declaration's text before and after, on a line each. |
| `outline::digest` | Hashes of a change a host keeps, to tell later whether it's still as it was. |
| `outline::seen` | Where code may name a definition from, by each language's visibility rules. |
| `outline::uses` | Which changed code uses which, by each language's rules and else by name. |
| `outline::uses::scope` | What a file's code names things by: its place, imports and re-exports. |
| `outline::uses::reach` | Which new and changed functions a test reaches. |
| `outline::uses::codebase` | What all the code of one side says of a change. |
| `outline::uses::silent` | Existing code that changes where no build tells what relies on it. |
| `outline::uses::copied` | New functions that copy others, and new code nothing names. |
| `overview` | A change as a whole: its size, parts, what could break, and where to start reading. |
| `overview::parts`, `arrows` | The change's parts, and the imports between them. |
| `overview::breaks`, `weigh` | What could break, and how much a changed declaration is worth telling of. |
| `overview::means` | What a declaration's change means for the code that uses it. |
| `overview::touches` | Dependencies and files that hold credentials, by the names tools give them. |
| `overview::places` | The at most 10 places to look at. |
| `overview::sure` | Facts plain from a change, such as tests removed or warnings silenced. |
| `overview::suggest` | The table of what those facts make a change worth checking for. |
| `suggest` | Closest-name suggestions for "did you mean" hints. |

### Contracts with the host

- `File::prepare` is the per-file work, split per file, hunk and gap so a host runs only what it draws. It reads no files but the cache's and starts no threads. A move that needs the host's screen returns a `Settle` the host finishes.
- `Document` evicts the least recently shown diffs. `Document::show_unchanged` adds a file the diff doesn't list, such as one with comments, until a refreshed list has its path.
- Blocks are rows of the row model, so positions, movement, `Document::missing` and revealing count them. The host gives their heights through `Arrange::measure`, and they're kept per block and width until it calls `Document::remeasure`.
- A host can show part of a diff, as an ordered list of places (`Document::set_places`), and can set lines of a file aside, in kinds (`Document::set_aside`), in places or without any. Core folds what doesn't show into rows that count it, each of one kind, and moving by file follows the order. `Document::next_unseen` goes through the places by what the host says is on screen, so nothing is passed over unseen. The one fold that moving stops at is that of a file with nothing else. The host gives the places again when a file's line numbers change, and files whose lines are the same stay as they are. `Lines::split` keeps both versions of an edit together. Core works out folds only for the files that show, and knows nothing of why lines were chosen.
- A part inside a fold that starts above it has no rows, so a host takes a file's last row from `Document::bottom`. What acts on a hunk takes `Document::taken_lines`: what's set aside goes along, and lines in no place don't, but for the rest of a block that replaced lines. It also gives those that are folded, which a host shows before it acts on them (`Document::open_folds`).
- `AnnotationSet` stamps each path with the generation its annotations last changed at, so a change to one path re-places that path alone. Placement reads only the diff's two sides, so the host runs it off its main thread.
- `git::worktree_file` is the check a path from outside git, such as a comment's, passes before dffy reads or writes it.
- A `Navigator`'s index is built a chunk at a time on the host's threads, one chunk per symbol cache pack, so a build resumes where it stopped. Lookups and reference searches cancel between files. The working tree's changed files are never cached. `Navigator::refit` decides whether a navigator still answers after a reload, and every host uses it.
- `Outline::of` keeps only what it lists, so the host can drop the diff. Its definitions are never cached. A file with conflicts, a side over 512KB or a parse over 2s has no items and says why. `Mentions::of` needs no parse and no other file, so it runs in the outline's job. A file may change between two reads, so a host that uses an outline with a diff read apart from it asks `Outline::is_of` first.
- `Codebase::read` reads every code file at the new side, and isn't done on a side of over 4,000 files or 32MB of code.
- `Overview` decides no words or colors. Its size and parts come from the file list before any file is read. The rest comes from `Reading::of`, `Imports::of` and `Evidence::of`, which a host runs per file on its threads in any order. Arrows come from `navigate`'s imports resolved to files, never from matched names.
- A kind of fact is a fact only in the languages `overview::sure::proof` lists. Elsewhere it goes to `Sure::look`.
- Test files are told by where their test tool looks (`navigate::is_test`) and by their framework's marks (`highlight::tested`). No kind of file is told by a word in a path, except the few exceptions `navigate::is_test` lists.

## `dffy`

| Module | What it owns |
|---|---|
| `cli`, `config`, `state`, `keys`, `docs` | clap definitions; the config file and its keys; remembered viewer settings; named actions and key tables; the generated reference pages. |
| `theme` | Roles, themes and tints. The added, removed, moved and modified hues share one OKLCH lightness and chroma, so their tints read equally strong on any background. |
| `output`, `print`, `render`, `columns` | Terminal facts and stdout or a pager; printed output, streamed file by file; the core's rows turned into cells, shared by printing and the viewer; how many columns text takes, which everything that places or cuts text measures by. |
| `encode`, `json` | The one JSON form of the model, for `--json`, MCP and the control API ([json.md](json.md)), and `--json` as JSON Lines. |
| `mcp` | `dffy mcp` ([mcp.md](mcp.md)). Its viewer tools go through `control::client`, and those for a walkthrough through what `dffy walkthrough` runs. |
| `control` | The control API ([control.md](control.md)): dffyd's side (`server`), a viewer's registration (`viewer`), the side `dffy ctl` and MCP use (`client`), and `dffy comments listen` (`listen`). |
| `no_index` | When two arguments are paths to compare rather than revisions. |
| `pager` | Pager mode, and `--color-only`. |
| `plugin` | Finding plugins, in `dffy-plugins` beside the executable and then on `PATH`, and running them. |
| `review` | The comments file, written under a lock, its threads and the review session. Nothing in it draws or reads keys: a word that points to an action carries a `Hint`, and the frontend names the key. |
| `asked` | What the user asked their coding agent for ([asked.md](asked.md)): `hear` is `dffy asked add`, `kept` stores the prompts in `dffy/asked.json` of the worktree's git directory, `about` says which a diff is about. |
| `copy` | A private copy of a change for an agent to read, written from what git stored, with nothing checked out. |
| `locked`, `listed`, `ours` | Files more than one dffy writes, under a lock and replaced whole; and what this user's dffy kept in a repository. |
| `fuzzy` | Fzf-style matching for filters. |
| `term` | The terminal layer: cell grid, raw mode, input parsing, OSC 52, OSC 7501. |
| `terminal` | Which terminal dffy runs in, and the command that opens a tab there. The directory and each word of the program are always separate arguments. |
| `tui` | The viewer. |
| `daemon` | `dffyd`: the broker, its client and the socket protocol. It also serves the control socket. |
| `navigator` | `dffy __navigate`, the helper process that holds a host's navigators and index, so its exit gives the memory back ([navigate.md](navigate.md)). |
| `doctor`, `agents`, `rex`, `bench` | `dffy doctor`; `dffy agents` ([agents.md](agents.md)); `dffy rex` ([viewer.md](viewer.md#rexs-command-palette)); benchmark entry points. |

`plugin` and `review` hold dffy's side of the plugins:

- `plugin::rpc` runs a long-lived JSON-RPC plugin process, started in its own session through `dffy __review-plugin` and restarted when it crashes. One thread writes requests and another reads answers.
- `plugin::review` runs one review plugin per repository and applies the comment operations it sends back. `plugin::agent` runs one agent plugin per viewer.
- `review::model` builds threads from the comments file and where the core placed them. `review::listing` is the comments panel's list, and `review::prompt` turns a thread into the prompt a coding agent answers.
- `review::session` is the session with a review plugin, as a state machine. It takes intents and plugin messages and returns effects for the frontend to carry out. `review::ask` keeps the asks to a coding agent through the same effects.
- `review::groups` has agents read a diff. It keeps `dffy/summaries.json` and `decided.json` in the shared git directory, outside the cache because they cost an agent run.
  - `walkthrough` is a change's walkthrough ([walkthrough.md](walkthrough.md)), from `dffy walkthrough apply` or from a run, in `dffy/walkthrough.json` there: `given` is its JSON, `files` checks what's given against the diff, `found` says where what a page names is in a file, and `Of` which changes it's of.
  - `sorted::Sorted` puts every change of a diff on its pages or in what's not covered. It's the only way to read a walkthrough's pages.
  - `owners` is the one rule for which change each changed line is, for a lens.
  - `read` is what the user read of a change, in `dffy/read.json` there, by the walkthrough's key. A mark is on a change or on lines of one, with a hash of its code, never on a page or a file. Whether those are read follows from it.
  - `rounds` is what became of the comments on a review: which thread is in which group, and in `dffy/rounds.json` there how many of the user's were open after each review posted.
  - `request` reads a diff for a run, and `answer` finds the JSON in what comes back. `kept` stores results.
  - `summary` is what agents that read a diff say of it, split among readers (`readers`, `took`) and merged. A change is read twice by agents that know nothing of each other. `summary::pages` has the pages that the first read writes.
  - `pieces` reviews a change too large for one run in pieces. A piece whose files didn't change keeps what was decided.
  - `findings` is what reviewers found ([findings.md](findings.md)): `request` is the one request for a check, whoever gets it, `checks` runs one and keeps in `dffy/checked.json` there what was checked, and `command` is `dffy findings`. A finding is a comment thread, and `review::finding` is its JSON.
  - `decisions` is what's to decide on a diff, with `raised`, `settle`, `marks` and `checks`. A problem and something that was asked for are decisions of another `Kind`, so their keys, fixes and marks are the same code. `Grouping::sheet` is the one place that says whether a change can go in.

The viewer's submodules, under `tui`:

| Submodule | What it owns |
|---|---|
| `app` | State and event handling. Input reaches the overlays, the panels and the key tables in a fixed order. |
| `view` | The screen layer over `Document`. It reports what `Document::missing` names for the rows drawn last frame. Threads, the text box and the peek are core blocks. |
| `worker` | The change-set thread, and the pool that runs diffs, placements, renderings, `File::prepare` steps and outlines off the UI thread. |
| `tree` | The file tree. `tree::outline` is the change outline's rows, `tree::pages` a walkthrough's pages. |
| `picker`, `commands`, `help`, `menu` | The file picker, command panel, key list and right-click menu. |
| `comments`, `textbox` | Thread boxes, the comments panel and the comment text box. |
| `uses`, `overview` | The outline's uses and the overview page, put together by a worker so `Uses` and `Overview` never run on the UI thread. |
| `peek`, `chrome`, `editor` | Go to definition on screen, the frame, and opening `$VISUAL` or `$EDITOR`. |
| `piped` | Diffs from a pipe, with backpressure and a spill file that keeps patches out of memory until drawn. |

The `app` submodules:

| Submodule | What it owns |
|---|---|
| `threads` | Comment threads: the comments file, placing, writing, the thread's keys and the comments panel. |
| `search`, `mouse`, `command_panel`, `draw` | The diff's search; clicks, drags and the right-click menu; the leader key's panel; a frame's chrome and status bar. |
| `staging` | Staging, unstaging and discarding lines, asking before a discard. |
| `checkpoint` | Taking a checkpoint on its own thread, and switching to the changes since one. |
| `review` | Review mode over `review::session`, whose effects it carries out. |
| `control` | The control API's commands, which arrive as `Event::Control`. |
| `outline`, `overview` | The change outline and the overview, which share each file's read. |
| `deciding`, `groups` | What the overview has one decide by, and the run that has an agent read the change. |
| `rounds` | Where a review stands, for the overview: counting what came since the user's last review off the UI thread, and the rows of comments. |
| `walk` | The walkthrough: reading it once a frame is out and when its file changes, and what the overview says of it. |
| `explain` | Asking the session that made the change for a walkthrough, and what the overview says until there's one. |
| `lens` | A page's changes shown alone: which lines they are, kept so over edits and refreshes, and where the view is among them. |
| `skim` | How much of the code shows: which files' tests and new bodies to have found, and what's set aside of each. `tui::skim` finds them, in a worker. |
| `marks` | What the user read: setting marks from the tree, the overview and the diff, keeping them one at a time off the UI thread, and what that makes of files and places. |
| `press` | Whether a key came from a press of its own or from one held down. |
| `listeners` | The sessions listening for threads in the view's working tree. |
| `peek` | Go to definition: a navigator per version of the diff, and the lookup, which the next one cancels. |

Rules the viewer keeps:

- Outlines are read after every other job, leaving one worker free where the pool has several.
- The lines of a lens's changes are told apart by a job per file, asked for only while one is on. Until a file's come it shows whole, and nothing in it is staged without a selection.
- What skimming folds of a file is found by a job too, of the files near the one shown, and at no level but those that fold something.
- The definitions index is built in the navigator helper, not on the pool. `app::peek` drops its navigators ten minutes after the last peek.
- What the overview's decisions need from a file or a process goes to the loop as an `Errand`, on a thread of its own.
- Control requests arrive as `Event::Control` and are answered through a writer thread, so the loop never waits on the socket.
- Updating a review, switching to a checkpoint and watch refreshes go through the change-set thread as a new range.

## `dffy-graph`, the plugins and `xtask`

`dffy-graph` knows no format, color or key. `canvas` is a grid of cells whose lines join into the right junctions in any drawing order. `layout` is a layered, Sugiyama-style layout shared by every direction. `columns` measures text by dffy's rule.

- `plugins/markdown` turns Markdown into styled blocks. Mermaid fences go through `plugins/mermaid`'s library.
- `plugins/mermaid` is a library and a binary. `flowchart` and `sequence` draw on `dffy-graph`. Past the size limits in [plugins.md](plugins.md#the-mermaid-plugin), it falls back to the source lines.
- `plugins/review-github` ([plugins.md](plugins.md#review-plugins)) reaches GitHub only through `gh api` and fetches code only with git. It never touches the comments file: dffy sends the comments with each request and applies the operations it returns. `server` is the JSON-RPC loop, `github` the GraphQL requests, `git` the fetches.
- `plugins/agent` ([plugins.md](plugins.md#agent-plugins)) runs Claude Code, Codex, Pi or the user's command on a thread's prompt. It writes nothing. `server` is the JSON-RPC loop and each ask's process group, `agent` the probes, recipes and the reading of each agent's output.

`cargo xtask` runs the perf gate (`perf`), the comparison with other tools (`compare`) and `report`, which prints a run's tables. [benchmarks.md](benchmarks.md) describes them.

## Data flow

The viewer never waits for the whole diff.

```mermaid
flowchart LR
  list["Change-set thread: lists files in path order"]
  renames["Rename pass, once the list is complete"]
  diff["Pool: diffs a file about to be drawn"]
  prepare["File::prepare: highlights only the hunks Document::missing names"]
  draw["Render: only the rows on screen"]
  idle["When idle: compile queries, count lines"]

  list --> renames
  list --> diff
  diff --> prepare --> draw
  list -.-> idle
```

1. The change-set thread lists changed files in git's path order and sends them as they're found: a tree merge-join for a range, or the index stat scan then the untracked walk for the working tree.
2. Once the list is complete, the rename pass pairs deletions with additions in place.
3. The pool diffs a file when it's about to be drawn, then highlights only the hunks `Document::missing` names, through the same `File::prepare` steps printed output uses. The syntax diff, when on, runs after the line diff has painted.
4. When idle, the pool compiles the listed languages' highlight queries, then counts lines for the tree, nearest the tree's screen first. Every counting thread stops between files when a job waits.
5. A file's comments are placed in its diff's job. A placement made before a later change, or on a replaced diff, is dropped.
6. Rendering touches only the rows drawn. A position is anchored to a hunk row, not a screen row, so loading, resizing or switching layout never measures a whole file.
7. Renderer plugins run only when asked. Their blocks are diffed as units (`diff::unit_hunks`) into an ordinary `document::File`. Without a `render` setting, no renderer code runs.

Printed output resolves revisions before writing anything, so errors never land inside a pager. With renames on, files from the first addition or deletion onward wait for the rename pass. The MCP server keeps the repository, grammars and cache open across calls and diffs only the page it returns. Pager mode parses stdin in 64KB chunks, and its memory doesn't grow with input size.

## The engine

- **Line diff.** dffy's own histogram diff, falling back to Myers as git does, and also past a limit on the lines histogram's searches read, which keeps a large file with edits all over it from taking quadratic time. A file of 65,536 lines or more is first split at long equal runs, so only the lines around its changes are hashed. Lines keep their terminators, so a missing final newline is a difference.
- **Intra-line diff.** A block's removed and added lines pair in order and each pair's tokens are diffed. Pairs that share too little stay unpaired. Lines over 4KB get no emphasis. Large hunks are paired on several threads, with the pairs one thread would find.
- **Renames.** Following git's diffcore-rename, so pairs match `git diff -M`: exact matches, then unique names at 75% similarity, then scored pairs down to 50%.
- **git access.** gix provides the object database, packs, refs and revision parsing. Tree diffs, the status scan and the untracked walk are dffy's own, so they stream in path order and can stop early.

### Syntax diff (`--syntax`, `d`)

The output is the line diff's hunks, so applying them produces the new file and a real change never shows as unchanged. Within each block, emphasis goes only to unmatched or reordered tokens, unedited lines are marked reformatted (`~`) or moved (`»`), and matched lines are lined up. Parse-error subtrees match as opaque pieces.

| Limit | Value | Over it |
|---|---|---|
| Work per region | 10⁶ units and 50ms | That region keeps the token diff |
| Time per file | 250ms | Regions not yet matched keep the token diff |
| File size | 2MB | The file keeps the line diff |
| Parse time | 400ms | The file keeps the line diff |

### Highlighting and grammars

- Each side is parsed once, and the highlight query runs only over the lines asked for. Queries compile once per language, in the background once a file of the language is listed.
- When both sides are 32KB or more, they parse on two threads. Otherwise the new side reuses the old side's tree, unless either tree has a parse error, because tree-sitter's error recovery can then differ from a fresh parse.
- Sides over 512KB, or whose parse takes over 200ms, stay plain.
- The bundled grammars are Bash, C, C++, C#, CSS, Dockerfile, Elixir, Go, HCL, HTML, Java, JavaScript, JSON, Kotlin, Lua, Make, Markdown, PHP, Python, Ruby, Rust, Scala, SQL, Swift, TOML, TSX, TypeScript, XML, YAML and Zig. Each uses its own highlight query, except HCL's, which dffy writes, and Kotlin's, which dffy extends. Queries written for Neovim compile unchanged.
- `crates/dffy-core/src/highlight/queries/<language>/` holds dffy's own queries per language, such as `scopes.scm`, `tags.scm` and `outline.scm`. `highlight::tags` adds each language's definition macros.
- Definitions are stored by blob id, so revisions share their unchanged files. A side over 512KB has none and is stored as such. A parse over 2s has none and is retried. A tags query that doesn't compile is an error, not an empty result.

## Watcher and broker

- The watcher's backend thread never blocks, since a stalled inotify reader overflows the kernel queue. The coalescing thread batches paths (8ms quiet, at most 100ms), drops ignored paths and those no diff depends on, and polls when the backend can't watch. More than 4,096 paths go out as a rescan.
- `dffyd` shares one watcher per repository between every view, so inotify use grows with repositories, not views. Each view runs its own engine.
- The socket name carries the protocol version, so brokers of different versions never talk. Any change to the frame format bumps it.
- dffyd exits 60 seconds after its last subscriber, registered view and listening session leave. It starts through `dffy __dffyd`, so it's no descendant of the process that wanted it. A lock per socket keeps one dffyd per version.
- Each subscriber has its own write queue and is dropped after a one-second stall. A client that can't reach the broker watches by itself. Printed output and the pager never use it.
- The control socket is one per user, mode `0600`, in the private runtime directory. On Linux each connection's user is checked too. A view registers after its first frame, and its connection is the registration. Comments the API adds go through the comments file's locked write. A listener waits in dffyd and goes to the first view of its working tree to answer. With no subscriptions, the viewer does nothing per event. [control.md](control.md) has the protocol.

## The renderer

dffy has its own terminal layer (`term`) and no TUI library.

- The screen is a double-buffered cell grid. Each flush sends only changed cells, inside synchronized output (`CSI ? 2026 h` / `l`).
- When only the diff's position changed, rows still on screen are copied, and the terminal moves them with a scroll region.
- A wrapped line taller than the pane is laid out whole once for its diff and layout, which keeps where each of its screen rows starts. A frame draws only the rows of it on screen, so scrolling through one costs a screen, whatever its length.
- Input is raw termios and dffy's own parser. The one extension is the kitty keyboard protocol's disambiguate flag, for `shift+enter`. Every action has a key that works without it.
- The one query is the background color (OSC 11), with a 200ms timeout and a dark fallback.
- The terminal is restored on exit, on panic (release builds abort, so a hook does it), on SIGINT, SIGTERM and SIGHUP, and while the editor runs.
- `render` writes role-tagged rows into a `Canvas`, and roles become escape sequences only when written out.

## Cache and state

The disk cache, in `$XDG_CACHE_HOME/dffy`:

- It holds rename results, highlight spans and syntax diffs of files of 64KB or more, renderer answers, line counts and definitions.
- An entry's name hashes the dffy-core version, its kind and every input (blob ids, grammar identity, options), so entries never need invalidating. A grammar's identity digests its name, ABI, tables and query text.
- Writes go through a temporary file renamed into place, and each entry has a length and a checksum.
- Trimming removes the oldest entries down to 80% of `cache-size` (256MB), at most every 10 minutes across processes.
- A process reads line counts only after spending 2ms counting, stops reading after three misses in its first lookups, and writes only once counting took 100ms. A record never changes meaning, so losing a rewrite to another process costs only a recount.
- Definitions live in `symbols/` (`SymbolCache`, a separate type so the shared cache can't be passed for it) with their own budget of 128MB, or `cache-size` if smaller, so they never evict highlight spans. They're keyed by blob, grammar and tags query, so editing a highlight query keeps them.

State, in `$XDG_STATE_HOME/dffy/state`, holds remembered viewer settings under a `version` line. Each writer re-reads the file, changes only its own keys, keeps keys it doesn't know, and replaces the file atomically. A file that doesn't parse counts as empty. The config directory is never written.

## Performance

Budgets, on the kernel clone with a warm page cache:

| Budget | Target |
|---|---|
| First paint, range or working tree | 50ms |
| Pager, first output | 20ms |
| Frame render | 8ms |
| Watch refresh | 16ms |
| Line diff, worst file | 1.5× imara-diff |
| Syntax diff, per large file | 500ms and 256MB |

A change that could affect speed or memory is gated against a build of another commit on the same machine ([benchmarks.md](benchmarks.md#checking-a-change-for-regressions)). `task dffy:perf:quick` counts instructions and allocations, on Linux. `task dffy:perf` adds timing and peak memory. `task dffy:perf:full` runs every group with fresh layout bands before a release. A timing or memory metric fails past 1% or its layout band, an instruction count past 0.5%, and an allocation count on any increase. The gate that counts runs on the reference Linux machine.

## Testing

| Command | Runs |
|---|---|
| `task ci` | `dffy:fmt:check`, `dffy:lint`, `dffy:test`, `dffy:docs:check`, `dffy:doc`, `dffy:deny`, `dffy:machete`, `typos`, in order |
| `task ci:quick` | `dffy:fmt:check`, `dffy:lint`, `typos`, `dffy:deny`, `dffy:machete`, and marks the pushed commit on GitHub with `gh signoff` as they pass |
| `task ci:complete` | `ci:quick`, then the tests, the docs and the website, marked the same way. The speed gate is apart |
| `task dffy:test` | Every test with cargo-nextest, then doctests |
| `task dffy:test:kernel` | The kernel tests, in release mode |
| `task dffy:bench:compare` | dffy against other diff tools |
| `task dffy:docs` | Regenerates [keys.md](keys.md) and the settings table in [config.md](config.md) |
| `task dffy:setup` | Installs the tools the other tasks use |

| Kind | Where and how |
|---|---|
| Kernel | Need a kernel clone with tags `v6.0` and `v6.1` in `DFFY_BENCH_REPO`, and skip without it. They check the change list against git's, apply dffy's hunks to reproduce the new files, and run the syntax diff and watch storm tests. Release mode, because the parse budget is wall-clock. |
| Snapshot | insta, inline or in `snapshots/` directories. Review changes with `cargo insta review`. |
| Property | proptest. Failing seeds in `crates/dffy-core/proptest-regressions/` rerun on every run. Keep them. |
| pty | `crates/dffy/tests/tui.rs` runs the binary in a pseudo-terminal, types keys and reads the screen back. |
| CLI | `crates/dffy/tests/cli.rs` runs the binary on fixture repositories with an empty config, state and cache. |
| Stub programs | Editors, agents and other programs a test runs are files under `crates/dffy/tests/fixtures/stubs/`, never inline shell. |

`task dffy:docs:check` fails when the generated pages differ. After changing a config key, an action, a default key or a remembered setting, run `task dffy:docs`.

## Code rules and dependencies

- Lints live in `[workspace.lints]`. `unsafe_code` is denied, allowed only in the FSEvents backend. Clippy `all` is denied, `pedantic` warns, and CI fails on any warning.
- MSRV is Rust 1.90, set by tree-sitter. The release profile uses fat LTO, one codegen unit and `panic = "abort"`.
- A dependency must be an established crate, added with `cargo add` only when a few lines can't do the job. `task dffy:deny` checks advisories, licenses, bans and sources, and `task dffy:machete` finds unused ones.
- gix is built without `max-performance`, which pulls in an MPL-2.0 crate.
- dffy has no JSON crate. All its JSON is hand-written.

## Releases

goreleaser builds the release from `.goreleaser.yaml`: macOS with the native toolchain and Linux through cargo-zigbuild, each for x86_64 and aarch64. Each archive, `dffy_<os>_<arch>.tar.gz`, holds `dffy` and the built-in plugins in its `dffy-plugins` folder. The Homebrew cask `dffy` goes to `dffydev/homebrew-tap` and links only `dffy` into Homebrew's `bin`. dffy finds the folder beside the file the link leads to. The install script and mise install the same archive. dffy looks in that folder before `PATH`, so the plugins that run are the ones released with it.

```sh
task dffy:bump VERSION=0.3.0    # set the version in every Cargo.toml and Cargo.lock, then commit
task dffy:snapshot              # build the artifacts locally, no tag, no publish
task dffy:release TAG=v0.3.0    # sign and push the tag, then publish with goreleaser
```

`task dffy:bump` only edits files. `task dffy:release` refuses a tag that doesn't match dffy's and dffy-core's versions, and reads a GitHub token from `gh auth token`. The tag is pushed before goreleaser runs, because goreleaser reads it from the remote.
