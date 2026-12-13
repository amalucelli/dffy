<p align="center"><img src="assets/logo.png" width="170" alt="dffy"></p>

<h1 align="center">dffy</h1>

<p align="center"><b>A fast terminal diff viewer for git, with a review loop for your coding agent.</b></p>

<p align="center">Opens a diff the size of a Linux kernel release in milliseconds.</p>

<p align="center">
  <a href="https://github.com/amalucelli/dffy/releases/latest"><img src="https://img.shields.io/github/v/release/amalucelli/dffy" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/amalucelli/dffy" alt="MIT license"></a>
</p>

<p align="center"><img src="assets/view.png" alt="dffy showing a split diff with the file tree on the left"></p>

```sh
brew install --cask amalucelli/tap/dffy
dffy            # in any git repository: everything you haven't committed
```

## Who it's for

- **You work in a large repository.** dffy shows the first files while it diffs the rest in the background, and it doesn't slow down at the scale of the Linux kernel.
- **You review what your coding agent wrote.** Leave comments on its lines, send them back to the agent with one key, then see only what it changed in response.
- **You review pull requests.** `dffy pr 123` opens a GitHub pull request with its threads inline, and posts your review without leaving the terminal.
- **You live in the terminal, sometimes over SSH from a phone.** dffy is a single native binary, with plain-letter keys and a layout that fits small screens.

## Install

dffy is a single binary for Linux and macOS, on x86_64 and arm64.

```sh
brew install --cask amalucelli/tap/dffy
# or
curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | sh
```

[install.md](docs/install.md) covers mise, building from source, shell completions and the [plugins](#plugins).

## Make it your default

```sh
git config --global core.pager dffy
git config --global interactive.diffFilter "dffy --color-only"
```

`git diff`, `git show` and `git log -p` then open in dffy's viewer, and `git add -p` gets dffy's colors. To try it once without changing your config: `git -c core.pager=dffy diff`.

## Usage

```sh
dffy                        # staged, unstaged and untracked changes
dffy main...feature         # any revision git understands
dffy show HEAD              # a commit with its message
dffy --watch                # refresh on every change
dffy a.txt b.txt            # two files or folders, no repository needed
```

[usage.md](docs/usage.md) has the rest: paths, `--staged`, `--syntax`, `--stat`, `--json` and more.

| Key | Does |
|---|---|
| `n` / `N` | next / previous change |
| `f` / `F` | next / previous file |
| `/` | search the diff |
| `o` | find any file in the repository |
| `l` | show files whole, with their changes marked |
| `K` | go to a definition, no language server needed |
| `c` | comment on a line |
| `space` | list every command |
| `?` / `q` | help / quit |

[keys.md](docs/keys.md) lists every key and how to rebind it. Settings go in `~/.config/dffy/config` as `key = value` lines, and `dffy config --default` lists them all.

## Review your agent's work

```sh
dffy agents setup    # a skill for Claude Code, Codex, Pi and Amp
```

The skill teaches your agent to read changes with dffy a file at a time, and to answer the review threads you leave it under its own name. It never resolves or posts them. Agents without a shell use [`dffy mcp`](docs/mcp.md) instead.

With Claude Code, install dffy's plugin so a session you already have open takes the threads you send:

```sh
claude plugin marketplace add amalucelli/dffy
claude plugin install dffy@dffy
```

Then, with `claude` and `dffy` open in the same working tree:

1. `c` on a line leaves a comment for the agent.
2. `h` sends all your open threads to the session, after a confirm, and takes a checkpoint of the working tree first. `f` sends only the thread in focus.
3. The session makes each change and replies in its thread.
4. `'` shows only what changed since the checkpoint, the agent's turn. `x` on a thread resolves it once you're happy.

### Ask or start an agent from the viewer

The `dffy-agent` plugin (experimental) runs Claude Code, Codex, Pi or Amp for you, with no session open:

```sh
brew install --cask amalucelli/tap/dffy-agent
```

- `a` on a thread asks an agent about it. The answer comes as a reply in the thread, read-only, with a suggestion when it proposes a change, and `s` applies the suggestion to the working tree.
- `f` and `h` with no session listening start your agent in a new tab, pointed at the threads.

It needs `claude`, `codex` or `pi` logged in. [agents.md](docs/agents.md) and [viewer.md](docs/viewer.md#fixing-with-an-agent) have the details.

<p align="center"><img src="assets/ai.png" alt="Claude Code answering a review thread inline in dffy"></p>

## Review pull requests

The `dffy-review-github` plugin (experimental) brings GitHub pull requests into the viewer. It needs [`gh`](https://cli.github.com), logged in.

```sh
brew install --cask amalucelli/tap/dffy-review-github
dffy pr 123
```

- The pull request opens with its threads under their lines. You reply, resolve and suggest changes as on your own comments.
- `P` posts your drafts, replies and resolves as one review, and `p` fetches new pushes and threads in place.
- `R` shows only what changed since your last review, and `O` lists the reviews waiting on you.
- Plain `dffy` on a branch with an open pull request brings in its comments too. `review = none` in the config turns that off.

[viewer.md](docs/viewer.md#code-host-reviews) and [review-github.md](docs/review-github.md) have the details.

## Benchmarks

Opening Linux v6.0..v6.1 (13,168 changed files, a 48MB patch) in a viewer, time until the first changed line is on screen:

| | `dffy` | `lumen` 2.32.0 | `hunk` 0.25.0 |
|---|--:|--:|--:|
| The v6.0..v6.1 range | 8.1ms | 12.5s | 18.1s |
| The working tree (5 files changed) | 77ms | 1.11s | 733ms |
| As a pager, `git diff v6.0 v6.1 \| …` | 210ms | n/a | 15.2s |
| Memory, opening the range | 99MB | 676MB | 4.39GB |

As git's pager, `dffy` streams the whole 48MB patch in 3.1MB of its own memory, about as fast as plain `git diff`. [benchmarks.md](docs/benchmarks.md) has the method.

## Comparison

| | `dffy` | `hunk` | `lumen` | `difftastic` | `delta` | `diff-so-fancy` | `diff` |
|---|:-:|:-:|:-:|:-:|:-:|:-:|:-:|
| Interactive viewer with a file tree | ✅ | ✅ | ✅ | ❌ | ❌ | ❌ | ❌ |
| Watch mode | ✅ | ✅ | ✅ | ❌ | ❌ | ❌ | ❌ |
| git's pager (reads a diff on stdin) | ✅ | ✅ | ❌ | ❌ | ✅ | ✅ | ❌ |
| `git add -p` filter | ✅ | ❌ | ❌ | ❌ | ✅ | ✅ | ❌ |
| Syntax highlighting | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | ❌ |
| Changed-word emphasis | ✅ | ✅ | ✅ | ✅ | ✅ | 🟡 | ❌ |
| Syntax-aware diff | ✅ | ❌ | ❌ | ✅ | ❌ | ❌ | ❌ |
| Split and unified, picked by width | ✅ | ✅ | ❌ | 🟡 | 🟡 | ❌ | 🟡 |
| Mouse | ✅ | ✅ | ✅ | ❌ | ❌ | ❌ | ❌ |
| Compares files outside a repository | ✅ | 🟡 | ❌ | ✅ | ✅ | 🟡 | ✅ |
| Plugins or extensions | 🟡 | 🟡 | ❌ | ❌ | ❌ | ❌ | ❌ |
| Single native binary | ✅ | 🟡 | ✅ | ✅ | ✅ | ❌ | ✅ |
| Your own line comments | ✅ | 🟡 | ✅ | ❌ | ❌ | ❌ | ❌ |
| GitHub pull request review | 🟡 | 🟡 | 🟡 | ❌ | ❌ | ❌ | ❌ |
| AI or agent annotations | ✅ | ✅ | 🟡 | ❌ | ❌ | ❌ | ❌ |
| Other VCSs (Jujutsu, Mercurial, Sapling) | ❌ | ✅ | ✅ | ✅ | ✅ | 🟡 | — |

🟡 means partial support. All seven are open source. GNU diff is GPL-3.0-or-later and the rest are MIT. Checked against `hunk` 0.25.0, `lumen` 2.32.0, `difftastic` 0.72.0, `delta` 0.20.1, `diff-so-fancy` 1.4.14 and GNU diffutils 3.10, with [a source for every cell](docs/benchmarks.md#feature-comparison-sources).

## Features

**Fast**
- ⚡ [Opens a Linux kernel release diff in milliseconds](docs/benchmarks.md) and loads the rest in the background.
- 👀 [`--watch`](docs/watch.md) repaints as you edit, stage and commit.

**Reading diffs**
- 🪟 [Split or unified](docs/config.md#settings), picked by terminal width.
- 🌈 Syntax highlighting for 30 languages and Astro components' scripts, with [changed words emphasized](docs/viewer.md#modified-lines).
- 🌳 [A syntax-aware diff](docs/architecture.md#the-engine) (`d`) that marks reformatted (`~`) and moved (`»`) code.
- 🔁 Renames detected the way git detects them.

**Reading code**
- 📖 [File view](docs/viewer.md#file-view) (`l`) shows each file whole at either version, with its changes marked and opened in place.
- 🔎 [Go to definition](docs/viewer.md#go-to-definition) (`K`) at either version, with the lines using a name, in 18 languages and Astro components' scripts, without a language server.
- 🗃️ [Any file of the repository](docs/viewer.md#opening-files), from the picker or [a tree of all files](docs/viewer.md#all-files), at either version.

**Navigation**
- 🗂️ [A file tree](docs/viewer.md#panels), a fuzzy file picker and [search across the diff](docs/viewer.md#search).
- ↩️ [Back and forward](docs/viewer.md#jumping-back) (`backspace`, `\`) between the places you jumped from.
- 🎯 [Each file opens at its first change](docs/viewer.md#where-a-file-opens), and `n`/`N` jump between changes.

**Reviewing**
- 🧭 [An overview of the change](docs/viewer.md#the-overview) (`:`) to decide whether it can go in: what dffy is sure of, such as tests removed or a new host it talks to, whether [checks](docs/checks.md) pass, a map of its parts, and when you ask, [what's left to decide](docs/viewer.md#decisions-by-an-agent) as your coding agent found it, a key on each.
- 🪜 [An outline](docs/viewer.md#the-outline) (`:` again) by function and type, with what uses each, and [groups by your coding agent](docs/viewer.md#groups-by-an-agent) when you ask.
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
- 🎨 [16 themes](docs/themes.md) and a [config file](docs/config.md) for your dotfiles.

**Scripts and agents**
- 🧱 [`--json`](docs/json.md): the diff as JSON Lines, with each line's kind and whether it moved or was only reformatted.
- 🤖 [`dffy mcp`](docs/mcp.md): an MCP server. Coding agents list a change's files, read its diffs a page at a time, find where a name is defined and used, read your review comments, and reply in a thread or apply its suggestion.
- ✍️ [`dffy comments`](docs/comments.md): review comments as JSON. Scripts and agents add their own with `dffy comments apply`, shown inline with their author.

## Plugins

Plugins are separate programs that dffy runs. All are experimental.

| Plugin | What it adds |
|---|---|
| `dffy-render-markdown` | Markdown files diffed as rendered text, with Mermaid fences drawn |
| `dffy-render-mermaid` | `.mmd` and `.mermaid` flowcharts and sequence diagrams drawn in the terminal |
| `dffy-review-github` | [GitHub pull request reviews](#review-pull-requests) |
| `dffy-agent` | [Asking and starting coding agents](#ask-or-start-an-agent-from-the-viewer) |

All four at once:

```sh
brew install --cask \
  amalucelli/tap/dffy-render-markdown \
  amalucelli/tap/dffy-render-mermaid \
  amalucelli/tap/dffy-review-github \
  amalucelli/tap/dffy-agent
# or
curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | sh -s -- \
  --plugin markdown \
  --plugin mermaid \
  --plugin review-github \
  --plugin agent
```

The renderers need one line in `~/.config/dffy/config`, then `r` switches a file between its lines and its rendered form:

```
render = md:markdown mmd:mermaid mermaid:mermaid
```

`dffy-review-github` and `dffy-agent` work once they're on `PATH`. `dffy doctor` checks that each plugin is found, and that `gh` and the agents are logged in. [plugins.md](docs/plugins.md) has the details.

## Docs

The [documentation](docs/README.md) covers every key, flag and setting: [installation](docs/install.md), [usage](docs/usage.md), [the viewer](docs/viewer.md), [keys](docs/keys.md), [configuration](docs/config.md), [themes](docs/themes.md), [git integration](docs/git.md), [watch mode](docs/watch.md), [review comments](docs/comments.md), [plugins](docs/plugins.md), [JSON output](docs/json.md), [coding agents](docs/agents.md), [the MCP server](docs/mcp.md) and [troubleshooting](docs/troubleshooting.md). [CHANGELOG.md](CHANGELOG.md) lists what each release changed.

To contribute, start with [design.md](docs/design.md) and [architecture.md](docs/architecture.md): dffy is a library, `dffy-core`, with its own diff engine and terminal renderer, and the viewer, printed output, JSON and MCP server are thin frontends over it.

## Credits

dffy builds on ideas from tools I like: the terminal review flow of [`lumen`](https://github.com/jnsahaj/lumen), the review UX of [`hunk`](https://hunk.dev), and the rendering of [diffs.com](https://diffs.com) (Pierre's `@pierre/diffs`).

## License

MIT
