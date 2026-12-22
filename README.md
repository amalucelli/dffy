<p align="center"><img src="assets/logo.png" width="170" alt="dffy"></p>

<h1 align="center">dffy</h1>

<p align="center"><b>A fast terminal diff viewer for git, with a review loop for your coding agent.</b></p>

<p align="center">Opens a diff the size of a Linux kernel release in milliseconds.</p>

<p align="center">
  <a href="https://github.com/amalucelli/dffy/releases/latest"><img src="https://img.shields.io/github/v/release/amalucelli/dffy" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/amalucelli/dffy" alt="MIT license"></a>
</p>

<p align="center"><img src="assets/view.png" alt="dffy showing a split diff with the file tree on the left"></p>

## Install

```sh
# Homebrew
brew install --cask amalucelli/tap/dffy

# macOS or Linux
curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | sh
```

A native binary for Linux and macOS, x86_64 and arm64, with its plugins. [install.md](docs/install.md) covers the `.deb` and `.rpm` packages, mise, building from source and shell completions.

## Usage

```sh
# staged, unstaged and untracked changes
dffy

# any revision git understands
dffy main...feature

# a commit with its message
dffy show HEAD

# refresh on every change
dffy --watch

# two files or folders, no repository needed
dffy a.txt b.txt

# a GitHub pull request, with its threads
dffy pr 123

# teach your coding agent to read diffs and answer threads
dffy agents setup

# an MCP server for agents
dffy mcp

# the diff as JSON Lines
dffy --json
```

`space` lists every command and `?` every key. `n`/`N` move between changes, `f`/`F` between files, `/` searches, `c` comments on a line. [usage.md](docs/usage.md) has every flag and [keys.md](docs/keys.md) every key.

To make dffy git's pager:

```sh
git config --global core.pager dffy
git config --global interactive.diffFilter "dffy --color-only"
```

## See the shape of a change before its lines

The overview (`:`) says what dffy is sure of: tests removed, a new host the code talks to, whether CI passes. The outline (`:` again) lists each function and type a change adds, changes or removes, with what uses it. See [viewer.md](docs/viewer.md#the-overview).

## Review your agent's work

Comment on a line, and Claude answers in the thread. Install dffy's Claude Code plugin once:

```sh
claude plugin marketplace add amalucelli/dffy
claude plugin install dffy@dffy
```

With Claude Code and dffy open in the same working tree, `c` leaves a comment and `h` sends your open threads to the running session. It makes each change and replies under your comment, as `claude`. `'` then shows only what changed since, and resolving is yours.

`dffy agents setup` teaches Codex, Pi and Amp to read diffs and your threads with dffy instead of `git diff`. From the viewer, `R` on the overview has your agent list what you must decide before the change goes in, and `a` asks it about a thread. See [agents.md](docs/agents.md).

<p align="center"><img src="assets/ai.png" alt="Claude Code answering a review thread inline in dffy"></p>

## Review pull requests

`dffy pr 123` opens a GitHub pull request with its threads under their lines. `P` posts your review, `p` fetches new pushes and `R` shows what changed since your last review. It needs [`gh`](https://cli.github.com), logged in. See [review-github.md](docs/review-github.md).

## Plugins that come with it

Every plugin is a program of its own, in a folder beside dffy or on your `PATH`, speaking JSON over its standard input and output. Code-host logic lives only in them, so dffy itself never touches the network.

| Plugin | What it does |
|---|---|
| `dffy-render-markdown` | Shows a Markdown file rendered, and diffs it block by block. |
| `dffy-render-mermaid` | Draws Mermaid flowcharts and sequence diagrams in the terminal, in Markdown too. |
| `dffy-review-github` | `dffy pr`: a pull request with its threads, CI on the overview, and `P` to post. |
| `dffy-agent` | Runs Claude Code, Codex or Pi to answer a thread, fix it, group a change or list decisions. |

See [plugins.md](docs/plugins.md), and to write your own, [plugin-protocols.md](docs/plugin-protocols.md).

## Benchmarks

Opening Linux v6.0..v6.1 (13,168 changed files, a 48MB patch), time until the first changed line is on screen:

| | `dffy` | `lumen` 2.32.0 | `hunk` 0.25.0 |
|---|--:|--:|--:|
| The v6.0..v6.1 range | 8.1ms | 12.5s | 18.1s |
| The working tree (5 files changed) | 77ms | 1.11s | 733ms |
| As a pager, `git diff v6.0 v6.1 \| …` | 210ms | n/a | 15.2s |
| Memory, opening the range | 99MB | 676MB | 4.39GB |

[benchmarks.md](docs/benchmarks.md) has the method and a [feature comparison](docs/benchmarks.md#feature-comparison) with `hunk`, `lumen`, `difftastic`, `delta` and `diff-so-fancy`.

## Features

**Fast**
- ⚡ [Opens a Linux kernel release diff in milliseconds](docs/benchmarks.md) and loads the rest in the background.
- 👀 [`--watch`](docs/watch.md) repaints as you edit, stage and commit.

**Reading diffs**
- 🪟 [Split or unified](docs/config.md#settings), picked by terminal width.
- 🌈 Syntax highlighting for 30 languages, with [changed words emphasized](docs/viewer.md#modified-lines).
- 🌳 [A syntax-aware diff](docs/architecture.md#the-engine) (`d`) that marks reformatted (`~`) and moved (`»`) code.
- 🔁 Renames detected the way git detects them.

**Reading code**
- 📖 [File view](docs/viewer.md#file-view) (`l`) shows each file whole at either version, with its changes marked and opened in place.
- 🔎 [Go to definition](docs/viewer.md#go-to-definition) (`K`) at either version, with the lines using a name, in 18 languages and without a language server.
- 🗃️ [Any file of the repository](docs/viewer.md#opening-files), from the picker or [a tree of all files](docs/viewer.md#all-files), at either version.

**Navigation**
- 🗂️ [A file tree](docs/viewer.md#panels), a fuzzy file picker and [search across the diff](docs/viewer.md#search).
- ↩️ [Back and forward](docs/viewer.md#jumping-back) (`backspace`, `\`) between the places you jumped from.
- 🎯 [Each file opens at its first change](docs/viewer.md#where-a-file-opens), and `n`/`N` jump between changes.

**Reviewing**
- 🧭 [An overview of the change](docs/viewer.md#the-overview) (`:`): what dffy is sure of, a map of its parts, and when you ask, [your coding agent's walkthrough](docs/viewer.md#a-walkthrough) and [what's left to decide](docs/viewer.md#decisions-by-an-agent), with a key on each.
- 🪜 [An outline](docs/viewer.md#the-outline) (`:` again) by function and type, with what uses each.
- 💬 [Review comments](docs/comments.md) on lines and files, drawn under their code, with replies, resolve and suggestions. They're kept in a plain file in the repository's git directory.
- 🗒️ A [Comments panel](docs/viewer.md#the-comments-panel) beside the file tree. Picking a thread takes the diff to it.
- 📍 [Checkpoints](docs/git.md#checkpoints) save the working tree, so the next diff shows only what changed since, such as your agent's last turn.
- 🤝 [Coding agents](#review-your-agents-work) and [GitHub pull requests](#review-pull-requests), above.

**Git**
- 🧾 [Staged, unstaged and untracked](docs/git.md#staged-unstaged-and-untracked) changes in one view, or [any revision](docs/usage.md#what-to-compare).
- ✂️ [Stage, unstage and discard](docs/keys.md#stage-discard--resolve) lines or hunks from the viewer.
- ⚔️ [Conflicted files](docs/git.md#staged-unstaged-and-untracked) from a merge, rebase or cherry-pick, with their conflict markers highlighted and resolved in place.
- 📟 Works as [git's pager](docs/git.md#as-gits-pager), [`git add -p` filter](docs/git.md#git-add--p) and [difftool](docs/git.md#git-difftool).
- 📁 [Compares files and folders](docs/usage.md#comparing-files-and-folders) outside a repository too.

**Anywhere**
- 📱 [Works on phones over SSH](docs/viewer.md#phones-and-small-screens), with plain-letter keys and a frameless layout.
- 🖱️ [Mouse selection](docs/viewer.md#selection-and-copy) that copies over SSH.
- 🎨 [18 themes](docs/themes.md) and a [config file](docs/config.md) for your dotfiles.

**Scripts and agents**
- 🧱 [`--json`](docs/json.md): the diff as JSON Lines, with each line's kind and whether it moved or was only reformatted.
- 🤖 [`dffy mcp`](docs/mcp.md): an MCP server agents page through: a change's files and diffs, where a name is defined and used, and your threads, which they can reply to.
- ✍️ [`dffy comments`](docs/comments.md): review comments as JSON. Scripts and agents add their own with `dffy comments apply`, shown inline with their author.

## Documentation

- [Install](docs/install.md), [usage](docs/usage.md) and [troubleshooting](docs/troubleshooting.md)
- [The viewer](docs/viewer.md), [keys](docs/keys.md), [configuration](docs/config.md) and [themes](docs/themes.md)
- [Git integration](docs/git.md) and [watch mode](docs/watch.md)
- [Review comments](docs/comments.md), [GitHub pull requests](docs/review-github.md) and [plugins](docs/plugins.md)
- [Coding agents](docs/agents.md), [MCP](docs/mcp.md), [JSON output](docs/json.md) and [the control API](docs/control.md)
- [Changelog](CHANGELOG.md)

To contribute, start with [design.md](docs/design.md) and [architecture.md](docs/architecture.md).

## Why a honey badger

It's small, it takes on animals many times its size, and it doesn't back off. It digs out what's buried. And it wears a diff on its back: two tones, one clean line between them. dffy opens a kernel-sized diff in milliseconds and helps you find the one change that matters in everything your agent wrote.

## Credits

dffy builds on ideas from tools I like: the terminal review flow of [`lumen`](https://github.com/jnsahaj/lumen), the review UX of [`hunk`](https://hunk.dev), and the rendering of [diffs.com](https://diffs.com) (Pierre's `@pierre/diffs`).

## License

MIT
