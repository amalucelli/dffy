# Changelog

The big changes in each release. Plugins and features marked experimental can still change between releases.

## Unreleased

### Added

- **The plugins come with dffy**: `dffy-render-markdown`, `dffy-render-mermaid`, `dffy-review-github` and `dffy-agent` are in dffy's release archive, in a `dffy-plugins` folder beside the binary, and every way to install dffy installs them. dffy looks there before `PATH`, so the plugins that run are the ones released with it. Plugins of your own still go on `PATH`. See [docs/plugins.md](docs/plugins.md#where-dffy-finds-plugins).
- **`plugins`** in the config lists the only plugins dffy uses, such as `plugins = markdown mermaid`. Those left out are as if not installed. Unset, every plugin is used. See [docs/plugins.md](docs/plugins.md#choosing-plugins).
- `dffy doctor` lists every plugin it finds, where, each other copy that isn't used, and the ones `plugins` leaves out.
- **The overview**: `:` shows a change as a whole, for you to decide whether it can go in without reading all of it: what dffy is sure of, such as tests removed, what the code can do now, such as talk to a host that no other code does, what may be worth a look, such as a contract it touches or new functions that no test names, and a map of its parts. `tab` turns to what you asked for, the few places to read yourself and what could break. See [docs/viewer.md](docs/viewer.md#the-overview).
- **Decisions by an agent** (experimental): `R` on the overview has your coding agent read the whole change, several side by side when it's large, and list what a person must decide before it goes in, each with its code beside it, as the agent writes them. The change is read twice, by readers that know nothing of each other, and a decision says whether both raised it, or that the two disagree. A key on each accepts it (`a`), opens a box for what your agent should fix (`f`), for a comment, which on a pull request asks its author (`c`), or for a question your agent answers on its code without editing anything (`A`), and `S` sends the fixes waiting. One whose code is gone is listed apart, as no longer applying. With none left `enter` does what's next. The page counts the files in the agent's prompt apart from those it opened, and says `READY` only when it had or opened all of the code, nothing is left to decide and the pull request's CI passes. It asks before it starts, saying what leaves your machine and what the last run took. It needs `dffy-agent`. See [docs/viewer.md](docs/viewer.md#decisions-by-an-agent).
- Decisions by an agent: a change too large for one run is read in pieces along its map, each after the parts it imports. The overview lists them, with whether each is ready, and `R` reads the next. After new commits, a piece whose files are the same keeps its decisions, and one whose files changed says so. A piece that gained or lost a few files keeps its decisions and what you decided of them, and says it changed since read. See [docs/viewer.md](docs/viewer.md#decisions-by-an-agent).
- A decision's pane on the overview shows all it says and its keys first, then its code, one place open at a time: `n` opens the next.
- `F` on a review that isn't checked out suggests a fix: a draft of yours on the decision's code, your words and then the change your agent writes as a suggestion, that posts with your review.
- `f` on a review whose head is the commit checked out has your agent fix it in your working tree, and of a checkout behind or ahead of the review's head says which.
- What a run by an agent took shows its time and tokens, and a dollar amount only where every agent ran on an API key, as `$0.84 at API prices`. The pieces list and the question before a run say the time alone.
- An agent that reads or groups a change isn't sent a file that may hold secrets: one with a provider's token or a private key in it, or one a tool keeps credentials in by its own name, such as `.env` or `id_rsa`. The question before `R` reads a change counts them. See [docs/plugins.md](docs/plugins.md#summing-up-a-change).
- **The map for a pull request**: `y` on the overview copies its map, the change's parts and which import which, as Markdown with a Mermaid flowchart that GitHub draws, for a pull request's description. See [docs/viewer.md](docs/viewer.md#the-details).
- **The project's rules for the agent**: an agent that reads a change is given the repository's `AGENTS.md`, or its `CLAUDE.md`, to check it against, as it was before the change, so a pull request can't rewrite the rules it's held to. See [docs/plugins.md](docs/plugins.md#summing-up-a-change).
- **CI on a pull request**: with `dffy-review-github`, the overview shows what the pull request's checks on GitHub say, and `READY` needs them to pass. See [docs/review-github.md](docs/review-github.md).
- **What you asked for**: with the Claude Code plugin, dffy now keeps each prompt you type, to show beside the change. They stay on this machine, in the git directory, for 30 days, and go to an agent only when you have it read the change. `dffy asked rm --all` deletes them, and `keep-prompts = false` in the config turns it off. See [docs/asked.md](docs/asked.md).
- **The outline**: `:` again turns the file tree into an outline of the change. Each code file opens to the functions and types it adds, removes or changes, with the changed code that uses them, and tests, docs and other files fold away. `K` on one lists its uses in the whole repository. It works in the 18 languages go to definition does. See [docs/viewer.md](docs/viewer.md#the-outline).
- The outline tells what uses a definition by its language's rules where they say: who can see it, imports, paths and `self.`. Only the rest is matched by name.
- A new file in the outline lists first what other files use and what it exports, and folds the rest into `▶ 4 used only here`.
- An outline row counts a definition's uses before it names them: `← 3 uses: main, Config::load, …`.
- A use matched only by name reads as a maybe in the outline, `← 2 uses, 1 maybe: main, ?guess`, and the MCP `outline` tool's `uses` says which users are exact (`exact`).
- A file of code's own tests fold after its code into one row, `▶ tests: 2 added, 1 removed: the old check runs`, and a test named by a sentence reads with spaces.
- **Groups by an agent** (experimental): `` ` `` in the outline has your coding agent sort the outline into groups by what they do, the riskiest first, explain each, and leave the problems it found as threads only you see. It asks before sending your code. It needs `dffy-agent`. See [docs/viewer.md](docs/viewer.md#groups-by-an-agent).
- **`agent-model` and `agent-effort`** in the config pick the model your agent answers with, and how hard it thinks, such as a faster one to read a change. See [docs/config.md](docs/config.md).
- `1` goes straight to the outline, and back to the files, without the overview first. The command panel has the overview (`2`) and the outline (`1`) on their own, both actions (`show_overview`, `show_outline`) that a key can be bound to. See [docs/keys.md](docs/keys.md).
- The MCP tool `outline` and `dffy --json --outline` give agents the same outline. See [docs/mcp.md](docs/mcp.md) and [docs/json.md](docs/json.md).

### Changed

- The Homebrew casks `dffy-render-markdown`, `dffy-render-mermaid`, `dffy-review-github` and `dffy-agent` are deprecated, as the `dffy` cask now has them. Remove them with `brew uninstall --cask <name>`. The `dffy` cask doesn't install `gh`: install it yourself for `dffy pr`, such as with `brew install gh`.
- The install script installs the plugins with dffy, in `~/.local/bin/dffy-plugins`, and removes the copies it put in `~/.local/bin` before. It ignores `--plugin` and `DFFY_PLUGINS`. From a clone, `task install` installs the plugins too, and `task install:plugins` is gone.
- With `review` unset, a review plugin you installed on `PATH` is used over `dffy-review-github`, which comes with dffy. `review = github` picks the one that came with dffy, and `dffy doctor` says which is used.
- `dffy daemon stop` and `dffy daemon status` name the viewers and listening sessions that start dffyd again once it's gone, with their process ids, and `dffy daemon stop --all` ends the listening sessions too. The control API lists and stops them with `listeners/list` and `listeners/stop`. See [docs/watch.md](docs/watch.md#dffyd).
- Go to definition tells tests, generated and vendored code apart by the rules of the tools that run or write them, such as Go's `_test.go`, Jest's `.test.` and Cargo's `tests/` and `benches/`, not by words in a path. Rust's `tests.rs` counts as a test's too.
- A file whose code marks tests the way its framework does, or that imports a test framework, is tests whatever its name: C#'s `[Fact]` or `[Test]`, JUnit's `@Test`, Swift Testing's `@Test` or an `XCTestCase` class, PHPUnit's `TestCase`, ScalaTest's and MUnit's suites, ExUnit, and imports such as `XCTest`, `org.junit`, `pytest`, Vitest, Minitest and googletest. The overview, the outline's tests in the file tree, an agent's groups and the outline's `group` and `groups` in `--json` and MCP say so once the file is read. Tests removed or skipped in such files are seen.
- C#'s `[TestInitialize]` and the like no longer count as tests.
- What a C# or Swift check says when it fails, such as XCTest's and NUnit's message, isn't taken for its answer.
- An agent's groups keep a file's changes where it put them when the outline couldn't read the file's definitions in time, instead of listing them as changed.
- The MCP server stops answering a request its client cancels.
- When dffy-agent has Codex read what may be a stranger's code, such as a pull request's copy, Codex runs without your own config, rules, hooks and apps (`--ignore-user-config`, `--ignore-rules`, `--disable hooks`, `--disable apps`).
- For plugin authors: the agent plugin protocol has the capabilities `said`, `beside` and `untrusted`, an agent's `turns` and an ask's `took`, and the review plugin protocol has the `checks` capability, `checks/watch`, `checks/changed` and a merge reason's `waits`. See [docs/plugins.md](docs/plugins.md).
- With the syntax diff on, a file in a language it doesn't cover says `no syntax diff for this language`, where it said `no syntax diff: unknown language`.
- `ctrl+x` (`stop_agent`) stops an agent's ask on its thread, and every ask from elsewhere in the diff, where `esc` did; `esc` now only backs out, and the asks go on.

### Fixed

- `dffy pr` without `gh` says that the GitHub CLI isn't installed and how to install it, also on a GitHub Enterprise remote, where it said the host wasn't GitHub's.
- Opening a terminal tab works in Rex's panes, which set `REX_BLOCK` and not `REX_SESSION`.
- Searching for a name's uses no longer crashes on a multi-line string with a line ending in a backslash, as shell scripts have.
## 0.7.0 (2026-12-09)

After upgrading, run `dffy rex install` again for Rex's new actions. If they aren't in its command palette, quit and reopen Rex.

### Added

- **dffy in a floating pane in Rex**: `Dffy: Toggle` in the command palette floats dffy over the window's panes, and minimizes it when it has focus. One viewer for each repository follows you between tabs and keeps its place. To put it on a key, add `rex.bind("cmd+j", "dffy_toggle")` to Rex's config file. See [docs/viewer.md](docs/viewer.md#rexs-command-palette).
- **Review threads from Rex's palette**: `Dffy: Open Threads…` lists the branch's open threads, to show one, reply to it or resolve it without opening the viewer.

### Changed

- Rex's `Go to File` and `Go to Thread` show the pane of the viewer they move, even minimized or in another tab. With several viewers in a repository they use one in the window, else one elsewhere in the session, instead of opening another.

## 0.6.0 (2026-12-04)

### Added

- **Rex's command palette**: `dffy rex install` puts dffy's actions in the command palette of the [Rex](https://www.superlogical.com/rex) terminal, under `Dffy`: review the changes, the branch or what changed since a checkpoint, take a checkpoint, list the review plugin's reviews, and go to a changed file or a review thread, each on the repository of the focused pane. `status` checks them and `remove` takes them out. See [docs/viewer.md](docs/viewer.md#rexs-command-palette).
- **`--goto <path>[:<line>[:old]]`** starts the viewer on a file, at a line of its new or old side, and **`--thread <id>`** on a review thread, as `dffy ctl open` and `focus` would show them. See [docs/usage.md](docs/usage.md#output-options).

## 0.5.1 (2026-12-01)

### Fixed

- When a refresh leaves no files, as when you commit every change during a review, the viewer moves to the review's conversation or the last commit instead of staying on a file that's gone.

## 0.5.0 (2026-11-25)

### Added

- **Go to definition**, at either version of the diff, in 18 languages and without a language server. `K` lists the names on a line, or ctrl/alt+click one, and a peek under the line shows its definitions and, below them, the lines using it: `c` keeps only calls, `i` only files in the diff, `s` looks in the other version, all remappable in the `peek:` table. Names are matched and resolved as far as imports, locals and receiver types tell, and several definitions are all listed. The index is kept in the disk cache and lives in a helper process that exits after 10 idle minutes. See [docs/viewer.md](docs/viewer.md#go-to-definition).
- **File view**: `l` shows each file whole at one version, with changed lines marked `┃` and removed lines folded into a row that `x` opens in place. `s` flips the version, and `file-view = true` starts in it. See [docs/viewer.md](docs/viewer.md#file-view).
- **Files outside the diff**: `o` finds any file of the repository at either version (`tab` switches), and `a` in the tree lists them all, with the diff's changes colored among them (`all-files`). See [docs/viewer.md](docs/viewer.md#opening-files).
- **Back and forward**: `backspace` goes back to where the last jump left and `\` forward again. The line a jump lands on is marked `❯` until you move, in the theme's new `landed` style. See [docs/viewer.md](docs/viewer.md#jumping-back).
- The MCP tool `definitions` gives agents the same lookup, and with `references` the lines using a name. See [docs/mcp.md](docs/mcp.md#definitions).
- **Send threads to a running agent** (experimental). With a coding agent's session listening in the working tree, `f` (one thread) and `h` (all your open threads) send to it instead of starting a new agent, and the menu and command panel name it. With several, they go to the one you picked before, else the only one that edited files, else dffy asks. The dffy plugin for Claude Code makes its sessions listen: `claude plugin marketplace add amalucelli/dffy`, then `claude plugin install dffy@dffy`, for sessions started after. Any agent that can run a command in the background and act on its lines can listen with `dffy comments listen --as <name>`, and report its prompts and edits with `dffy comments listening`. After upgrading, run `dffy daemon stop` and reopen your viewers and sessions. See [docs/viewer.md](docs/viewer.md#sending-to-a-running-session) and [docs/agents.md](docs/agents.md#claude-code).
- **`h`** sends every open thread of yours, to a listening session or a new agent, after asking (`confirm_send_open_threads`).
- The control API's `comments/listen`, which waits for threads a viewer hands over, and `comments/listening`, which reports what the waiting session last did. See [docs/control.md](docs/control.md#listening-for-threads).

### Changed

- A hand-over from a code host's review names the review's comments file, so with several reviews open the agent reads the one you sent from.
- Viewers register with dffyd again when it goes, so `dffy ctl` keeps reaching them after `dffy daemon stop`.
- dffyd stays running while an agent's session listens.
- What dffy prints for agents tells your comments from anyone else's: prompts indent comments and their suggestions, `dffy comments --markdown` quotes them, and an author whose name reads as `you` shows as `someone named …`. See [docs/comments.md](docs/comments.md#who-you-is).
- `dffy ctl open` and `comment`, the control API's `view/open` and `comments/add`, and the MCP tool `open_in_viewer` open files the diff doesn't change, whole, with `"listed":false` in the result.
- In the command panel, indicators moved from `K` to `,`.
- The command panel's popup opens with no row highlighted, so `space` again shows the whole panel. Once a row is highlighted, `space` and `enter` run it.
- Files opened outside the diff, those with comments included, are listed in the tree under `Not in this diff`, and `x` in the tree closes one without comments.

### Fixed

- Comments on lines that no longer exist show at the end of their file and stay local.
- Emoji with a variation selector take the same number of columns everywhere.

## 0.4.1 (2026-11-22)

### Changed

- A review plugin on `PATH` is used without setting `review`, when it's the only one installed, and `review = none` turns it off. See [docs/plugins.md](docs/plugins.md#enabling-one).

## 0.4.0 (2026-11-22)

### Added

- **Ask** (experimental). With the new `dffy-agent` plugin on `PATH`, `a` on a thread asks Claude Code, Codex or Pi about it, read-only, and the answer lands in the thread as the agent's reply, with a suggestion when it proposes a change. `a` on selected lines opens a box for your question first, `a` again after an answer writes a follow-up to the same agent, and a comment you write starting `@claude`, `@codex` or `@pi` asks that agent. The prompt carries the thread, its lines, the changes near them, the file's language and the function they're in. Agents' answers, questions and follow-ups are private, never posted to a code host until `A` on the thread makes them yours. The `agent` setting picks the agent or names a command of yours. See [docs/viewer.md](docs/viewer.md#asking-an-agent) and [docs/plugins.md](docs/plugins.md#agent-plugins).
- **Fix with agent**: `f` on a thread, or `space` then `&` on selected lines with a note you write first, starts your own `claude`, `codex`, `pi` or `amp` in a new terminal tab, pointed at the thread, to change what it asks and reply in it. `space` then `^` sends every open thread of yours the same way.
- **Apply suggestion**: `s` on a thread puts its suggestion in the working tree as an unstaged change, refused when the lines changed since; `s` again puts the old lines back. Also `dffy ctl apply-suggestion`, the control API's `comments/applySuggestion` and the MCP tool `apply_suggestion`.
- **Checkpoints**: `dffy checkpoint`, or `space` then `;`, saves the working tree, and `dffy --since-checkpoint` (`space` then `'`) shows only what changed since, such as an agent's turn. Fix with agent takes one before it starts. The MCP tools `changed_files` and `file_diff` take `since_checkpoint`. See [docs/git.md](docs/git.md#checkpoints).
- **`dffy agents setup`** installs a skill that teaches Claude Code, Codex, Pi and Amp to read changes and answer your threads with dffy's CLI; `dffy agents status` and `remove` check and undo it. See [docs/agents.md](docs/agents.md).
- **Copy as prompt**: `y` on a thread, or `space` then `"`, copies the thread or the selected lines as a prompt for a coding agent. `dffy comments prompt <id>` prints it, `dffy comments prompt --open` every open thread of yours, and the MCP tool `thread_prompt` returns it.
- **Open terminal here**: `space` then `.` opens a new tab at the working tree's root, in tmux, zellij, WezTerm, kitty, Ghostty, iTerm2, Rex, herdr, Terminal.app or Alacritty.
- **Delete resolved threads**: `space` then `-` deletes the resolved threads shown, after a y/n. On a code host's review it deletes only what isn't posted.
- The MCP tool `reply_to_thread` writes a reply in a thread under the MCP client's name, and `dffy comments apply --as` writes as a named agent.
- Threads say where their comments stand: `draft`, `private · A shares` or `branch draft`.

### Changed

- **The command panel** opens on `space` as a quick popup of what applies to what you're on; `space` or `tab` again shows the whole panel, in tabs (Here, View, Files, Review, Git, Copy), laid out like `?` help.
- On a focused thread, `a` asks an agent, `A` makes comments not posted yours (adopt, which was `a`), `s` applies a suggestion and `f` fixes with agent. There they no longer stage (`A`), switch the layout (`s`) or go to the next file (`f`); those keep working everywhere else.
- In the command panel, the theme moved from `a` to `~`.
- In the text box, `enter` sends the comment and `esc` still saves it. A new line is `shift+enter` where the terminal reports it, and `alt+enter` or `ctrl+j` everywhere.
- While you write a new thread, its lines stay marked with a rail in the gutter.
- Commented lines show a rail in the gutter, in their thread's color, instead of a mark on every line. A single line keeps its `◆`, `●` or `○`, and with color off the rail starts on it.
- Threads on files the diff doesn't change open from the comments panel, or with `m` past the diff's last thread: the whole file, as the working tree has it. See [docs/viewer.md](docs/viewer.md#files-outside-the-diff).
- `dffy doctor` runs its checks side by side, in about 0.4s instead of 1s, grouped into sections.

### Performance

- Stepping between search matches that are on most lines is about 7% faster, with up to 21% fewer allocations. Drawing and scrolling are unchanged against 0.3.0 on the reference Linux machine.

## 0.3.0 (2026-11-20)

### Added

- **Review comments** (experimental). Select lines and press `c` to start a thread under them, or `C` for the whole file. Threads take replies, resolves and suggestions, render Markdown, fold, and their text can be selected and copied. `i` opens a Comments panel beside the file tree, and a right-click menu runs the same actions. Comments are kept per branch in a file under the repository's git directory and follow their lines as the code moves. See [docs/comments.md](docs/comments.md).
- **`dffy comments`** lists and filters comments as text, Markdown or JSON, and `dffy comments apply` lets scripts and agents add their own, shown with their author. `--show-comments` adds them to printed output and `--json`, and the MCP server gained `list_comments`.
- **Code host reviews** through review plugins (experimental). With `dffy-review-github`, `dffy pr 123` opens a GitHub pull request with its threads and a Conversation page. Plain `dffy` on a branch with an open PR attaches its comments to your range, and `p` brings in new pushes and comments. Your drafts post as a review, each comment once, even after a retry or a crash. Needs [`gh`](https://cli.github.com), logged in. See [docs/plugins.md](docs/plugins.md).
- **A control API** for a running viewer: `dffy ctl` and the MCP tools `open_in_viewer`, `focus_thread` and `viewer_selection`, limited to your own user. See [docs/control.md](docs/control.md).
- **Staging and discarding lines** from the viewer. A discard refuses to overwrite edits the view hasn't shown yet.
- **Resolving conflicts** in the viewer: keep the current, incoming or both sides, or take the base, then write the file.
- **A sticky scope line** that names the function or block the top of the screen is in, for 10 languages.
- **`paging = always`** (or `--paging=always`) opens the viewer as git's pager even for a diff that fits one screen, without waiting to see whether it fits.

### Changed

- Conflict keys moved to their own `conflict:` table, active only in a conflicted file: `n`/`N` next and previous conflict, `o` current, `t` incoming, `b` both, `a` base, `w` write. In the main table, `O` now opens a review, `R` shows changes since your last review and `E` writes a comment in `$EDITOR`. Rebinds of conflict actions in your config need the `conflict:` prefix.
- Thread actions (reply, edit, delete, resolve, adopt, open on the host) are a remappable `thread:` table.
- The command panel was re-lettered so a letter never means two things. `w` watch, `W` wrap, `I` whitespace, `B` status bar, `f`/`F` next and previous file; search moved to `/`. [docs/keys.md](docs/keys.md) lists them all.
- `--json` annotations carry a `source`.

### Performance

- Drawing, scrolling, search and the file tree are 1–5% faster than 0.2.1 on the reference Linux machine.
- `m` between comment threads is 25–36% faster, and comments add nothing to the first frame.
- The pager's peak memory is about 0.6MB higher, from the bigger binary, at the same speed.

## 0.2.1 (2026-11-17)

### Changed

- The MCP server's docs explain each tool's arguments and paging.

## 0.2.0 (2026-11-16)

### Added

- **`--json`**: the diff as JSON Lines, with each line's kind and whether it moved or was only reformatted.
- **`dffy mcp`**: an MCP server that lets coding agents list a change's files and read its diffs a page at a time.
- **The Mermaid renderer plugin** (experimental), drawing flowcharts and sequence diagrams in the terminal.
- Syntax highlighting for 12 more languages, 30 in all.
- Conflicted files from a merge, rebase or cherry-pick, with their conflict markers highlighted.
- `opt`/`alt`+`left` goes to the previous file.

### Changed

- The diff model moved into the `dffy-core` library, which the viewer, printed output, JSON and the MCP server share.

### Performance

- Scrolling a line is about 55% faster and full frames 14–19% faster, with a cache of line counts and terminal-side scrolling.

## 0.1.0 (2026-11-15)

The first release.

- A full-screen viewer with a file tree, split or unified by terminal width, that opens the Linux v6.0..v6.1 diff in under 10ms and loads the rest in the background.
- Syntax highlighting for 18 languages, with changed words emphasized, and a syntax-aware diff (`d`) that marks reformatted and moved code.
- Renames detected the way git detects them.
- A fuzzy file picker, search across the diff, and `n`/`N` between changes.
- Staged, unstaged and untracked changes in one view, or any revision.
- `--watch` repaints as you edit, stage and commit.
- Works as git's pager, `git add -p` filter and difftool, and compares files and folders outside a repository.
- Plain-letter keys and a frameless layout for phones over SSH, mouse selection that copies over SSH, 16 themes and a config file.
- Renderer plugins (experimental), starting with Markdown diffed as rendered text.
