# Changelog

Plugins and features marked experimental can still change between releases.

## 0.13.0 (2026-12-26)

### Added

- The overview says where a review stands: what came since your last review, what became of each comment you posted, and how many were open after each round. See [viewer.md](docs/viewer.md#where-a-review-stands).

### Changed

- On the overview, a review is `YOUR CALL` and not `READY` while a comment you posted on it isn't resolved, or not all of its comments were fetched.
- After you post a review, dffy fetches its comments again once the host says that it changed, and the code shown stays.
- On the overview, your agent's reply that it fixed a decision or something you asked for settles it, as it does a problem, and the code that the fix changes doesn't open the decision again. When it replies `Not so` to one of those, it's yours to accept.
- A change with such a fix is `YOUR CALL` and not `READY` until an agent reads it again.
- `a` accepts a decision that was sent to your agent and that no reply settled.

## 0.12.0 (2026-12-24)

### Changed

- The MCP tools that read a change, its comments and definitions answer in text alone, with no `structuredContent` or `outputSchema`. For JSON, use `dffy --json`. See [mcp.md](docs/mcp.md#results).
- The lines in MCP's `file_diff` and `diff` start with their numbers.
- MCP's `file_diff` and `diff` results hold up to 40KB of text, down from 64KB, before the rest moves to the next page.
- MCP's `changed_files`, `definitions` and `list_comments` results hold up to 40KB of text before the rest moves to the next page.
- MCP results say when a file's mode changed, when whitespace is ignored, which type a definition is in, and which of a review session's comments are drafts or private.
- With `comments: true`, MCP's `file_diff` and `diff` show threads as `list_comments` does, those on the whole file too, and name those there's no room for.
- `dffy comments` and MCP's `list_comments` say when a suggestion is applied.

## 0.11.1 (2026-12-23)

### Changed

- Large files with many changed lines, very long lines or a few edits far apart diff and print faster.
- In a large file with edits all over it, a few lines can be matched differently than before, so others show as removed and added.

### Fixed

- Diffing a large file with edits all over it, such as every other line changed, no longer takes seconds or minutes.

## 0.11.0 (2026-12-22)

### Added

- dffy's own theme comes in four flavors, each with a dark and a light theme: Ember, Dusk (`dffy-dusk`, `dffy-dusk-light`), Matte (`dffy-matte`, `dffy-matte-light`) and Sunset (`dffy-sunset`, `dffy-sunset-light`). See [themes.md](docs/themes.md).

### Changed

- The themes `dffy-dark` and `dffy-light` are the Ember flavor: neutral dark gray and paper grounds in place of the warm charcoal and cream, with coral keywords, amber functions, gold types and teal strings.
- The logo is a left-facing honey badger, with a pale mantle over a dark coat and one honey eye.

## 0.10.0 (2026-12-22)

The Homebrew cask moved to `dffydev/tap`. To keep getting updates, run `brew uninstall --cask dffy`, then `brew install --cask dffydev/tap/dffy`.

### Added

- The themes `dffy-dark` and `dffy-light`, in the colors of dffy's logo and site. See [themes.md](docs/themes.md).
- Themes can set the background of changed lines under `indicators = background` with `added-tint`, `removed-tint`, `modified-tint` and `moved-tint`. See [themes.md](docs/themes.md#tints).

### Fixed

- Scrolling through a very long line with wrapping on, such as a minified JSON file's, no longer lags.

## 0.9.1 (2026-12-21)

### Added

- `.deb` and `.rpm` packages for Linux, with the plugins. See [install.md](docs/install.md#debian-ubuntu-and-fedora).
- Homebrew installs the man page and the completions for bash, zsh and fish, and the release archives include them.

### Removed

- The separate plugin archives and Homebrew casks. The plugins come with dffy since 0.8.0.

## 0.9.0 (2026-12-21)

After upgrading, run `claude plugin update dffy@dffy` and `dffy agents setup`, then start new agent sessions.

### Added

- **What a change is, in plain words** (experimental): the overview opens on a walkthrough, a sentence or two on what's different, then the change in 3 to 7 parts to read in order. See [walkthrough.md](docs/walkthrough.md).
- **A part by itself**: `enter` on one shows its code alone, with the rest folded into rows that `x` opens. `n` reads on to what you haven't seen of it.
- `Not covered` lists what no part mentions. dffy works it out, not the agent.
- `R` on the overview writes the walkthrough in the same run as the decisions.
- `` ` `` asks the Claude Code session that edited the files to explain its change.
- **What's left to read**: parts you've read get a `✓`, and one whose code changed since is unread again. Marks last when you close dffy and when you commit.
- **Skimming** (`3`): hides tests, then the bodies of new functions too, leaving their comments and signatures. `shows` in the config sets where it starts.
- `dffy walkthrough` prints, writes and deletes one, for scripts and agents. The MCP tools `walkthrough` and `write_walkthrough` read and write one without a shell.
- **Fix them all**: `f` on the overview, with the change itself selected, has your agent fix everything left to decide, in one go.
- A part with something to decide says so in the list.
- **Have a change checked** (experimental): `C` on the overview has your agent look for what's wrong, unsafe, slow, untested or could be simpler, in all of the change or one part. It changes nothing. See [findings.md](docs/findings.md).
- Problems it finds are threads on the code, with the same keys as decisions: `f` has one fixed, `a` accepts it.
- **Did it do what you asked?** A check also says which of the things you asked for are done, done in part or missing.
- The overview suggests a check when a change calls for one, such as a new dependency or removed tests. dffy works that out without an agent.
- `review-with` in the config adds checks of your own: a sentence, a skill or a command.
- Your agent makes a problem happen before it fixes it, and its reply says when it can't. `prove-fixes = false` turns that off.
- `dffy findings` lists problems and takes them from any reviewer, also over MCP with `add_findings`.

### Changed

- `y` on the overview copies the walkthrough as Markdown, or the map when there's none.
- Files marked viewed stay so until their code changes, also after closing dffy.
- Places marked as looked at in 0.8.0 start unmarked.
- `f` then `enter` on a decision has it fixed without typing anything.
- A decision whose harm can't be reversed says so, as `with no way back`, and has a `!` in the list. Each place it shows has a sentence on what its code does.
- Selecting something in the overview's list no longer moves the list while that's in view.
- Dim text is darker in the themes `catppuccin-latte`, `gruvbox-light` and `solarized-light`.
- Questions are answered only by a key pressed after they show, so a held or double `enter` never starts an agent.
- Narrowing the window no longer hides the left panel for good.
- The action `sort_outline` is now `explain_change`. A `keybind` line with the old name needs the new one.

### Removed

- Groups by an agent in the outline. The walkthrough's parts take their place.

### Fixed

- A comment or a problem stays with its code when a fix changes the lines it's on or those beside them, and says when its own lines changed. The overview no longer marks other code for a problem whose lines are gone.
- Staging, unstaging or discarding in a file that's partly staged no longer takes other lines that look the same.
- `D` discards exactly what it asked about, or nothing if the file or the index changed while it asked. It refuses when it can't be sure which lines are meant.
- `D` refuses a file where a git filter or line-ending setting would change more than the lines asked about, and keeps the file's permissions.

## 0.8.0 (2026-12-16)

### Added

- **The overview** (`:`): what dffy is sure of in a change, such as tests removed or a new host it talks to, what may be worth a look, and a map of its parts. See [viewer.md](docs/viewer.md#the-overview).
- **Decisions by an agent** (experimental): `R` on the overview has your agent list what you must decide before the change goes in, with keys to accept, fix, comment or ask on each. Large changes are read in pieces. Needs `dffy-agent`. See [viewer.md](docs/viewer.md#decisions-by-an-agent).
- **The outline** (`:` again, or `1`): each file's added, changed and removed functions and types, with what uses them, in 18 languages. See [viewer.md](docs/viewer.md#the-outline).
- **Groups by an agent** (experimental): `` ` `` in the outline has your agent group it by purpose, riskiest first. Needs `dffy-agent`.
- **CI on a pull request**: the overview shows the checks' state with `dffy-review-github`, and `READY` needs them to pass.
- **What you asked for**: with the Claude Code plugin, dffy keeps your prompts for 30 days to show beside the change. `keep-prompts = false` turns it off and `dffy asked rm --all` deletes them. See [asked.md](docs/asked.md).
- The plugins come with dffy, in a `dffy-plugins` folder beside the binary that dffy checks before `PATH`. See [plugins.md](docs/plugins.md#where-dffy-finds-plugins).
- `plugins` in the config limits which plugins dffy uses, such as `plugins = markdown mermaid`.
- `dffy doctor` lists every plugin it finds and where.
- `y` on the overview copies the change's map as Markdown with a Mermaid flowchart.
- `F` on a review that isn't checked out drafts a fix as a suggestion, and `f` on one that is has your agent fix it in the working tree.
- An agent reading a change gets the repository's `AGENTS.md` or `CLAUDE.md` as it was before the change.
- Files that may hold secrets, such as `.env` or files with a private key, aren't sent to an agent.
- What an agent's run took shows its time and tokens, and a dollar amount when it ran on an API key.
- `agent-model` and `agent-effort` in the config pick your agent's model and effort.
- The MCP tool `outline` and `dffy --json --outline`.

### Changed

- The `dffy-render-markdown`, `dffy-render-mermaid`, `dffy-review-github` and `dffy-agent` Homebrew casks are deprecated, since the `dffy` cask includes them. Remove them with `brew uninstall --cask <name>`. Install `gh` yourself for `dffy pr`.
- The install script puts the plugins in `~/.local/bin/dffy-plugins` and removes its old copies from `~/.local/bin`. It ignores `--plugin` and `DFFY_PLUGINS`. `task install:plugins` is gone, since `task install` includes them.
- With `review` unset, a review plugin on `PATH` is used before `dffy-review-github`. `review = github` picks the bundled one.
- `ctrl+x` stops an agent's ask. `esc` only backs out and leaves it running.
- `dffy daemon stop` and `status` name what keeps restarting dffyd, and `dffy daemon stop --all` ends listening sessions too.
- Tests, generated and vendored code are recognized by their tools' rules and by test-framework markers and imports, not by words in a path.
- When Codex reads a stranger's code, such as a pull request, it runs without your config, rules, hooks and apps.
- The MCP server stops a request its client cancels.
- For plugin authors: new capabilities in the agent and review plugin protocols, and a review session's optional `yours`. See [plugin-protocols.md](docs/plugin-protocols.md).

### Fixed

- `dffy pr` without `gh` says how to install it, on GitHub Enterprise too.
- Opening a terminal tab works in Rex panes.
- Finding a name's uses no longer crashes on a multi-line string with a line ending in a backslash.

## 0.7.0 (2026-12-09)

After upgrading, run `dffy rex install` again. If the new actions aren't in Rex's command palette, restart Rex.

### Added

- **dffy in a floating pane in Rex**: `Dffy: Toggle` floats one viewer per repository over the window and follows you between tabs. See [viewer.md](docs/viewer.md#rexs-command-palette).
- **Review threads from Rex's palette**: `Dffy: Open Threads…` shows, replies to or resolves a thread without opening the viewer.

### Changed

- Rex's `Go to File` and `Go to Thread` reuse an open viewer, even minimized or in another tab.

## 0.6.0 (2026-12-04)

### Added

- **Rex's command palette**: `dffy rex install` adds dffy's actions to [Rex](https://www.superlogical.com/rex). See [viewer.md](docs/viewer.md#rexs-command-palette).
- `--goto <path>[:<line>[:old]]` and `--thread <id>` start the viewer on a file or a thread. See [usage.md](docs/usage.md#output-options).

## 0.5.1 (2026-12-01)

### Fixed

- When a refresh leaves no files, the viewer moves to the conversation or the last commit instead of a file that's gone.

## 0.5.0 (2026-11-25)

After upgrading, run `dffy daemon stop` and reopen your viewers and agent sessions.

### Added

- **Go to definition** (`K`) at either version, with the lines using a name, in 18 languages and without a language server. See [viewer.md](docs/viewer.md#go-to-definition).
- **File view** (`l`): each file whole at one version, with its changes marked and opened in place. See [viewer.md](docs/viewer.md#file-view).
- **Files outside the diff**: `o` finds any file in the repository and `a` in the tree lists them all. See [viewer.md](docs/viewer.md#opening-files).
- **Back and forward**: `backspace` and `\` between the places you jumped from. See [viewer.md](docs/viewer.md#jumping-back).
- **Send threads to a running agent** (experimental): `f` and `h` send to a listening session. The Claude Code plugin makes its sessions listen, and other agents can with `dffy comments listen`. See [agents.md](docs/agents.md#claude-code).
- `h` sends all your open threads, after a confirm.
- The MCP tool `definitions`, and the control API's `comments/listen` and `comments/listening`.

### Changed

- Prompts and Markdown output tell your comments apart from other people's. See [comments.md](docs/comments.md#who-you-is).
- `dffy ctl open`, `comment` and the MCP tool `open_in_viewer` open files outside the diff.
- Files opened outside the diff are listed under `Not in this diff`, and `x` closes one.
- In the command panel, indicators moved from `K` to `,`, and the popup opens with no row highlighted.

### Fixed

- Comments on lines that no longer exist show at the end of their file.
- Emoji with a variation selector take the same width everywhere.

## 0.4.1 (2026-11-22)

### Changed

- A review plugin on `PATH` is used without setting `review` when it's the only one, and `review = none` turns it off.

## 0.4.0 (2026-11-22)

### Added

- **Ask** (experimental): `a` on a thread asks Claude Code, Codex or Pi about it, and the answer lands as a reply, with a suggestion when it proposes a change. Needs `dffy-agent`. See [viewer.md](docs/viewer.md#asking-an-agent).
- **Fix with agent**: `f` on a thread starts your agent in a new terminal tab, pointed at the thread.
- **Apply suggestion**: `s` on a thread applies its suggestion to the working tree, and `s` again undoes it.
- **Checkpoints**: `dffy checkpoint` saves the working tree, and `dffy --since-checkpoint` shows only what changed since. See [git.md](docs/git.md#checkpoints).
- `dffy agents setup` installs a skill for Claude Code, Codex, Pi and Amp. See [agents.md](docs/agents.md).
- `y` on a thread copies it as a prompt for an agent, and `dffy comments prompt` prints it.
- `space` then `.` opens a terminal tab at the working tree's root.
- `space` then `-` deletes the resolved threads shown.
- The MCP tool `reply_to_thread` and `dffy comments apply --as`.

### Changed

- `space` opens the command panel as a popup of what applies here, and `space` again shows all of it.
- On a focused thread, `a` asks an agent, `A` adopts comments, `s` applies a suggestion and `f` fixes with an agent.
- The theme moved from `a` to `~` in the command panel.
- In the text box, `enter` sends and `shift+enter`, `alt+enter` or `ctrl+j` adds a line.
- Commented lines show a rail in the gutter in their thread's color.
- `dffy doctor` is faster and grouped into sections.

## 0.3.0 (2026-11-20)

### Added

- **Review comments** (experimental): `c` starts a thread on the selected lines and `C` on the file, with replies, resolves and suggestions. `i` opens the Comments panel. See [comments.md](docs/comments.md).
- `dffy comments` lists comments as text, Markdown or JSON, and `dffy comments apply` adds them from scripts and agents.
- **Code host reviews** (experimental): `dffy pr 123` opens a GitHub pull request with `dffy-review-github`, and posts your drafts as a review. See [plugins.md](docs/plugins.md).
- **A control API** for a running viewer: `dffy ctl` and the MCP tools `open_in_viewer`, `focus_thread` and `viewer_selection`. See [control.md](docs/control.md).
- Staging and discarding lines from the viewer.
- Resolving conflicts in the viewer.
- A sticky scope line naming the function at the top of the screen, in 10 languages.
- `paging = always` opens the viewer as git's pager even for a short diff.

### Changed

- Conflict keys moved to a `conflict:` table, so rebinds of them need that prefix. `O` opens a review, `R` shows changes since your last review and `E` writes a comment in `$EDITOR`.
- Thread actions are a remappable `thread:` table.
- The command panel was re-lettered so a letter never means two things. See [keys.md](docs/keys.md).
- `--json` annotations carry a `source`.

## 0.2.1 (2026-11-17)

### Changed

- The MCP server documents each tool's arguments and paging.

## 0.2.0 (2026-11-16)

### Added

- `--json`: the diff as JSON Lines.
- `dffy mcp`: an MCP server for coding agents.
- The Mermaid renderer plugin (experimental).
- Syntax highlighting for 12 more languages, 30 in all.
- Conflicted files, with their conflict markers highlighted.
- `opt`/`alt`+`left` goes to the previous file.

### Changed

- The diff model moved into the `dffy-core` library.

### Performance

- Scrolling and drawing are faster.

## 0.1.0 (2026-11-15)

The first release: a full-screen diff viewer with a file tree, syntax highlighting, a syntax-aware diff, `--watch`, git pager and `git add -p` support, and themes.
