# Design

The rules every change to dffy follows, and guides for extending it. [architecture.md](architecture.md) maps the crates and modules. A plan that breaks a rule names the rule and the reason before any code is written.

## Where things go

- dffy-core owns the model: diffs, what each line is, the rows of each arrangement, positions, navigation, search, blocks and annotation placement. It has no terminal code, knows no code host and assumes no host process. The host supplies the threads, text measurement and drawing.
- Frontends are thin over the model: the viewer, the pager, printed output, `--json`, MCP and the control API. Code two frontends share goes in a layer with no frontend's types: the review layer (the comments file, threads, the review session) or the encoder (the one JSON form of the model).
- If a feature only works by giving a frontend a special case, such as rows the core doesn't count, a walker of its own or a cache that hides a mismatch, the model is missing a concept. Add it to the model. A frontend decides how things look and how input maps to actions, never what exists.
- Shared layers say what they mean, not how it looks. A word that names an action carries a hint, and each frontend shows the key it binds. Escaping, colors and roles happen where text is drawn.
- dffy-core's layers import downward only, in the order of architecture.md's layer table.

## Ownership

- Each piece of state has one owner, and every change goes through that owner's write. dffy owns the comments file: typed comments, `dffy comments apply`, the control API's `comments/add` and review plugin operations all use one write, under the file's lock.
- Others ask the owner through a small versioned protocol and never touch the state. A review plugin returns data and never writes the comments file or calls into dffy. A control API client asks the viewer, which runs the request between frames like a key press.
- The owner of a fact states it. A review's head, its last reviewed head and whether a thread is resolved come from the plugin, and dffy doesn't work them out.
- In a file with several writers, such as the remembered state, each writer changes only its own keys and writes the rest back as read.

## Integrations

- Plugins are separate processes that supply data. dffy starts them, asks them and draws their answers. They have no screen, never prompt and run nothing inside dffy. dffy has no scripting.
- Built-in plugins live under `plugins/` and ship in the `dffy-plugins` folder of dffy's archive. Each is still its own program on the public protocol, never compiled into dffy. dffy searches that folder before `PATH` and knows no built-in by name. A heavy or rarely wanted plugin can live here and ship on its own, outside the folder.
- Code-host logic lives only in plugins. dffy-core and the viewer hold no host's names, ids, URLs or rules. A review plugin names its command, nouns, events and labels for dffy to draw. Host fields carry the plugin's prefix, and dffy keeps them and hands them back unread.
- Check every new message, field or UI concept against GitHub (pending reviews, threads), GitLab (merge requests, draft notes, discussions, approvals), Gerrit (patch sets, drafts, ported comments, votes on several labels) and a review with no host. A field only one host can fill is either optional, with a meaning any host could give it, or the plugin's own. The protocol's checklist is in [plugin-protocols.md](plugin-protocols.md#the-review-protocol-version-1). The comment fields' checklist is [below](#designed-for).
- dffy never touches the network. Plugins do.

### Designed for

How the [comments file](comments.md#the-file-version-1)'s fields and the protocol's `post` map onto GitLab and Gerrit. GitHub's mapping is in [review-github.md](review-github.md).

| Field | GitLab merge request | Gerrit change |
|---|---|---|
| Thread | A discussion. Its first note is the first comment. | A comment thread. A comment on the patch set's parent is on the `old` side. |
| General comment | A note on the merge request, or a system note. | A change message, votes included, of kind `review` with the vote as `label`. |
| `ref` | The note, once posted. | The comment, once published. |
| `pending` | A draft note on the host. Before that, a draft here. | A draft on the server. |
| `outdated` | When GitLab marks the discussion outdated. | Written on an earlier patch set whose lines changed since, as the plugin says. Placed by its anchor in that patch set's file. |
| `resolved`, `host_resolved` | The whole discussion, given on its first comment. | The thread's last comment's state, given on the first comment. |
| `resolves` | A resolve by discussion id. A resolving draft reply is a reply plus a resolve. | A reply that marks the thread resolved. |
| Events | A submitting event publishes the draft notes together. An approval is an event. | Drafts are published with a reply. |
| `labels` | None. An approval is an event. | The change's labels, such as Code-Review and Verified. A `post`'s answer repeats them once it changed a vote. |
| Checks | The head's pipeline jobs and other systems' statuses on it. A job allowed to fail isn't `required`. | Each bot's vote on the patch set, as on Verified, with its message as `reason`. A running check shows only where the host says so. |
| `merge` | The merge status, in words. Missing approval `waits` for a review. | Whether the change is submittable, and its unmet submit requirements. One a vote meets `waits` for a review. |
| Session head | The merge request's head. | The patch set's commit. A newer patch set is `head/moved`. |
| Plugin's own fields | A note's position: its commits and line codes. | A comment's character range within a line. The comment keeps whole lines. |

A locked GitLab discussion takes no reply, so the plugin's plan skips it and says why. A review with no host, kept in the repository, gives each posted comment a `ref` of the plugin's own, and has no `pending` and no `url`.

## Protocols

- Every protocol is versioned, in the handshake and in the socket's name where there is one. Peers of different versions refuse each other and say which version they speak.
- Both sides ignore unknown fields, so an optional field needs no new version.
- A session protocol negotiates capabilities at connect. Each peer states once what it can do, and the other never asks for more.
- An experimental protocol has one version and changes in place, together with its single implementer in this repository, with no compatibility layer.
- The model has one JSON encoding. `--json` and the control API share the encoder's objects and add only their envelopes. MCP's read tools answer in text, the diff tools' written from those objects, and return no object beside it: a client given both shows the model the longer one. A change that breaks a consumer bumps the schema's version.
- Each protocol and format has one contract page in `docs/` ([plugin-protocols.md](plugin-protocols.md), [control.md](control.md), [json.md](json.md), [mcp.md](mcp.md), [comments.md](comments.md), [navigate.md](navigate.md)), and tests hold the code to it.

## Performance

Speed comes first. [architecture.md](architecture.md) has the priorities and budgets. The reference workload is the Linux kernel's `v6.0..v6.1`.

- Add nothing to the first-frame path. Start a feature's work after the first frame, or run it only for rows on screen. Work that must come first, such as asking a review plugin its command name, is cached and capped by a timeout.
- Do no per-frame work. Compute what a frame needs when its input changes, and look it up while drawing.
- Don't poll. dffy waits on events (the watcher, process output, a socket) or a deadline its loop sleeps until, so nothing wakes when idle. The watcher polls only where the OS can't watch. A plugin that must ask its host owns its cadence and pauses when told the user is idle.
- Compute once per load, off the main thread. Per-file work (the diff, placement, highlighting, scopes) runs in the host's worker pool once per file version. Each result carries its version, and a result for an older version is dropped, not waited for.
- Measure against `main`, before and after, with the [perf gate](benchmarks.md#checking-a-change-for-regressions). The gate that counts runs on the [reference Linux machine](benchmarks.md#setup). Each feature path gets a benchmark scenario, so later changes are gated on it too.

## User experience

- Show a problem where the user acts on it. A draft that won't post says so in its heading as soon as it's written, not after the post fails.
- Every action has one plain key that every terminal, multiplexer and phone keyboard sends, never a chord that needs an extended keyboard protocol. A key such a protocol enables is only an extra. In the text box `enter` sends, and `alt+enter` and `ctrl+j` start a new line everywhere. `shift+enter`, which needs the kitty keyboard protocol, is an extra. Actions have names, and their keys can be rebound ([keys.md](keys.md) is generated from the key tables).
- The right-click menu is a shortcut that teaches the keys. Each entry is something a key does in that spot, shows that key and does what it does. Nothing lives only in the menu or only on the mouse.
- Nothing fails silently. Every outcome is stated: a result in the status bar, a failure until it's seen, a fallback with its reason.
- Nothing changes silently. Whatever dffy merges, drops, hides, re-splits or draws differently says so where it happened, and the user can open what's behind it.
- What can be selected looks it. A row that takes `enter` or a click looks like the selectable rows of its kind (a fold has `▸`/`▾`, a place that opens looks like a place), never like prose. The selection mark and a fold's sign never stack. Dimmed means done or gone, not unselectable.
- Every key that acts on the selection shows beside it, in every state, and no key shows where it doesn't act. What isn't a key, such as where a decision stands, is never drawn as one. A key blocked for a reason the user can change says why.
- `esc` goes back, everywhere, and never stops or discards work. Anything that loses work, such as stopping an agent or dropping a draft, has its own key, named where it applies.
- A page never shows a blank area when a state has nothing to list. It says what happened (read, nothing raised) and shows what's known.
- One measure, one wording, on every page: a count of files that use something reads the same in each list. A heading's count counts the rows under it.
- A thing is listed once per page. Two lists that would show the same items become one.
- Text from outside, such as a description or an agent's note, keeps its Markdown paragraphs, lists, code and blocks.

## Testing

- Test the contract through its real consumer: the CLI through the built binary, the viewer in a pseudo-terminal, a protocol through the program on its other side, a wire format through fixtures both sides check.
- Stub programs are files under a `tests/fixtures/stubs/` directory, written to a temporary directory with `include_str!`. Never inline a shell script in a test.
- Write the failing test first for a change in behavior.
- One case per behavior. Add an input only when it takes a new path. Use property tests where values round-trip (hunks applied, positions through rows) and snapshots for screens.
- Keep the user's environment out. A test that runs the binary gives it an empty config, state and cache.

## How a change lands

1. Write a plan with a verifiable goal, such as "this scenario stays within its band" or "this test passes". It names each step's files, the order, and how each step is validated.
2. Get an independent review per phase, from a person or agent that didn't build it.
3. Pass the checks in [AGENTS.md](../AGENTS.md).
4. Measure anything near startup, scrolling or another hot path against `main` ([Performance](#performance)), and put the numbers in the pull request.
5. Docs state the current contract. History and measurements go in commits and pull requests.

## Guides

### Add a review plugin

The contract is [the review protocol](plugin-protocols.md#the-review-protocol-version-1).

1. Write an executable named `dffy-review-<name>` (lowercase letters, digits, `-` and `_`) on `PATH`. In this repository it's a crate under `plugins/<name>`, like `plugins/review-github`, which the workspace picks up.
2. Speak JSON-RPC 2.0 on stdin and stdout, one message per line. Answer `initialize` at once, without the host, with [the description](plugin-protocols.md#the-description).
3. Implement `list`, `detect`, `prepare`, `pull`, `dryRun`, `post` and `doctor`. `prepare` and `pull` send `session` once the commits are in the clone, then `comments/apply` and `progress`. `dryRun` only plans. Answer an unsupported request with `-32601`.
4. Return data, never state: comments as `comments/apply` operations, host fields under the plugin's prefix (`github_thread`), caches in the plugin's own data directory.
5. Answer each request on its own thread. Stop a cancelled request where possible and answer it with `-32800`.
6. If the host can be watched or runs checks, describe `watch` or `checks` in `capabilities` and push changes at the plugin's own cadence, pausing on `idle/changed` ([the checks](plugin-protocols.md#the-checks)).
7. If the protocol lacks a concept, change the protocol instead of working around it. Check the concept against the hosts in [Designed for](#designed-for), then change [plugin-protocols.md](plugin-protocols.md), `crates/dffy/src/plugin/review.rs`, `crates/dffy/src/review/session.rs` and `plugins/review-github` in one change.
8. Test against `requests.json` and `checks.json` in `crates/dffy/tests/fixtures/review-protocol/`, which `crates/dffy/src/plugin/review/tests.rs` and `plugins/review-github/tests/review.rs` both check. Stub the host's tools as files, like `plugins/review-github/tests/fixtures/stubs/gh.sh`.
9. Write `docs/review-<host>.md`, like [review-github.md](review-github.md), and link it from [docs/README.md](README.md). A built-in plugin also gets builds in `.goreleaser.yaml` with their binary in `dffy-plugins/`, and its package in the Taskfile's `install`. Nothing else names it: the install script and the Homebrew cask install the whole folder.

### Add an agent recipe

A recipe tells `dffy-agent` how to run a coding agent's CLI so an ask can only read, and how to read its output. Recipes are the entries of `RECIPES` in `plugins/agent/src/agent.rs`.

1. Check the CLI's latest release for a headless mode that reads the prompt from stdin, flags that restrict it to reading (tools, sandbox, MCP servers, repository config, network), and how it reports failure and being logged out. An agent with no read-only mode an ask can rely on gets no recipe, but can still be a user's command, as Amp is.
2. Add a `Recipe`. Its fields are documented on the struct. The config's `agent-model` and `agent-effort` reach the CLI through `model_flag` and `effort`.
3. Write its event reader beside `claude_event`, `codex_event` and `pi_event`. It reads one JSON line into the `Stream`: it sets `answer`, `failure` and `error` by the CLI's rule, hands over `spoke`, `wrote`, `wrote_all` and [`reads`](plugin-protocols.md#how-dffy-agent-reads-each-agent), sets `out_of_turns` and `used` as far as the CLI says, and returns the progress word to show, from the protocol's `progress` row or a new one documented there.
4. Target only the latest release, with no version checks, and fix the recipe when a release breaks it. The agent is available when it's on `PATH`, `--version` runs only for `doctor`, the prompt goes on stdin, and there's no login flow. The recipe must work in the worktree, in a copy of a change and in an empty directory, the last two outside any repository. Any repository file the agent obeys must be one a copy renames (`is_obeyed` in `crates/dffy/src/copy/names.rs`).
5. Add a stub, `plugins/agent/tests/fixtures/stubs/<name>.sh`, modeled on `pi.sh`. In `plugins/agent/tests/agent.rs`, add its directory to `Fixture::new` and a helper that installs it.
6. Add fixtures, `plugins/agent/tests/fixtures/<name>-*.jsonl`, from a real run's output: an answer, the files it reads, a suggestion, and each way a run fails.
7. Test through the built plugin: its arguments, stdin and directory, the answer, the suggestion, each failure, being logged out, and its `doctor` rows. Add its `not installed` row to the `doctor` tests and to `crates/dffy/tests/fixtures/agent-protocol/messages.json`, whose check count `crates/dffy/src/plugin/agent/tests.rs` asserts.
8. Document the recipe and what stays possible in [plugins.md](plugins.md#the-agents-and-their-recipes), and how its answer and failures are read in [plugin-protocols.md](plugin-protocols.md#how-dffy-agent-reads-each-agent), with its name, progress words and log-in command in the protocol's tables. Update the `agent` setting's text in `crates/dffy/src/config.rs` (then run `task dffy:docs`), [viewer.md](viewer.md), [architecture.md](architecture.md) and the README.

Fix with agent uses a separate list, `HANDOFFS` in the same file, sent in `initialize` as `handoffs` ([handoffs](plugin-protocols.md#handoffs)). An agent can be in one list and not the other. Amp is only in `HANDOFFS`. dffy itself names no agent.

### Add an annotation source

The comments file is the only source today. An annotation is `dffy_core::annotation::Annotation` (`crates/dffy-core/src/annotation.rs`). Comments have the source `comments` (`review::model::SOURCE`).

1. Give the source's annotations a `source` word of their own, and record their lines with `Anchor::new` on the text they were made on, so placement finds them after edits, or what took their place, or reports them lost. Ids are unique within an `AnnotationSet`.
2. Hold them in an `AnnotationSet`. `AnnotationSet::replace` returns the paths whose annotations changed, and only those are placed again. A second source either joins the review layer's set (`review::model::Comments::annotations`) with its own ids, or the set gets an owner both sources feed. A frontend tells sources apart by `source`, never by ids.
3. Place them off the main thread. The viewer publishes the set with `tui::worker::Pool::annotate`, and `worker::place_on` places it as each file's diff loads. A placement for a generation `AnnotationSet::is_current` no longer accepts is dropped.
4. Show them as `dffy_core::document::Block`s with an `Attach`, passed to `Document::set_blocks`. Heights come from the host's `Arrange::measure`, and `Document::reveal_annotations` opens the gap lines around them. Search, `Pos` and movement already count block rows, so add no row arithmetic in the frontend. Add a kind of block for the source to `tui::view::Boxes`, which defines how it looks.
5. Place them for printed output, `--json` and MCP through `review::model::Snapshot::on`. Write the source's `source` word and fields in `crates/dffy/src/encode.rs` and [json.md](json.md#annotations). Consumers skip a source they don't know, so it needs no new `encode::VERSION`.
6. Test placement in `crates/dffy-core/src/annotation/tests.rs`, rows in `crates/dffy-core/src/document/blocks/tests.rs`, and each frontend through the binary.
7. Add a [benchmark scenario](#add-a-benchmark-scenario) when the source can put many annotations on screen.

### Add a frontend or surface

1. Make it a module of crate `dffy`, under `crates/dffy/src/`, with no `tui` types. Give it its own crate only if it earns one.
2. Read the model from dffy-core: `print::prepare`'s `Plan` and `File::prepare` for a change set read once, as `json` and `mcp` do, or `dffy_core::document::Document` for a view a user moves through.
3. Get comments from `review::model::Snapshot` to read them once, or `review::model::Comments` to follow the file. Render words holding a `Hint` with `review::model::say`.
4. Write JSON with `encode`'s objects, wrapped in the frontend's envelope. Never spell the objects out again.
5. Drive a running viewer through `control::client`, as `dffy ctl` does. A new message follows the steps at the top of `crates/dffy/src/control/mod.rs`.
6. Add the command in `crates/dffy/src/cli.rs`. A new config key, action, default key or remembered setting needs `task dffy:docs`.
7. Write its contract page in `docs/`, link it from [docs/README.md](README.md), and add a row to architecture.md's module table.
8. Test through the binary, as `crates/dffy/tests/cli.rs`, `crates/dffy/tests/mcp.rs` and `crates/dffy/tests/tui.rs` do.
9. Add nothing before its first output beyond what printed output already does.

### Add a benchmark scenario

1. Pick the kind. An in-process hot path is a divan benchmark in `crates/dffy/benches/frame.rs` (the viewer) or `crates/dffy-core/benches/engine.rs` (the engine), measured with no other change. It shows as checkout-only until the baseline has it. A whole-program path is a group of `cargo xtask perf`.
2. For a new group, add it to `GROUPS` in `crates/xtask/src/ab.rs`, and to `TIMINGS_ONLY` if it has no instruction or allocation counts, which the quick tier skips. Add an arm to `ab.rs`'s `measure` returning rows named `<group>/<metric>`, with the harness in a module like `crates/xtask/src/comments.rs`. A scenario with its own example binary also needs an `EXECUTABLES` row, so both builds produce it.
3. Generate a fixed fixture at the start of each run, from the kernel range in `DFFY_BENCH_REPO` with the checkout's dffy, so both builds read the same input.
4. Make a baseline without the feature fail the run instead of passing a gate it didn't check: add a `NEEDS` row in `ab.rs`, with the need in words and a check of a build's dffy, like the comments group's `comments::opens_in`. `--allow-missing-baseline` runs the group on the checkout alone.
5. Measure its layout bands with `task dffy:perf:full -- --rev <commit> --only <group>`, which adds them to `target/perf/layout.tsv`.
6. Document it in [benchmarks.md](benchmarks.md): a row in the groups table, and a section like [the comments group's](benchmarks.md#the-comments-group) on what the fixture holds and what each metric measures.
7. Run it locally with `task dffy:perf -- --rev main --only <group>`, then on the reference Linux machine, where the gate is.
