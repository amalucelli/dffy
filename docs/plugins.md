# Plugins

Every plugin is a program of its own, in a folder beside dffy or on your `PATH`, speaking JSON over its standard input and output. Code-host logic lives only in them, so dffy itself never touches the network.

There are three kinds:

| Kind | Program | Does |
|---|---|---|
| [Renderer](#renderer-plugins) | `dffy-render-<name>` | Draws a file in its rendered form. |
| [Review](#review-plugins) | `dffy-review-<name>` | Keeps review comments in step with a code host. |
| [Agent](#agent-plugins) | `dffy-agent` | Asks a coding agent about a review thread. |

Plugins are experimental, and their protocols and settings may change. To write your own, see [plugin-protocols.md](plugin-protocols.md).

## Where dffy finds plugins

dffy comes with four plugins:

| Plugin | Does |
|---|---|
| `dffy-render-markdown` | Shows a Markdown file rendered, and diffs it block by block. |
| `dffy-render-mermaid` | Draws Mermaid flowcharts and sequence diagrams in the terminal, in Markdown too. |
| `dffy-review-github` | `dffy pr`: a pull request with its threads, CI on the overview, and `P` to post. |
| `dffy-agent` | Runs Claude Code, Codex or Pi to answer a thread, fix it, group a change or list decisions. |

A release puts them in the `dffy-plugins` folder beside the `dffy` binary, and every way to [install](install.md) dffy from a release installs them.

dffy looks in two places, in order, and runs the first copy it finds:

1. The `dffy-plugins` folder beside its own executable. When `dffy` is a link, as Homebrew's is, that's the folder beside the file the link leads to.
2. Each absolute directory of `PATH`. Empty and relative entries are skipped, so the repository you're viewing can't supply a plugin.

Put plugins of your own on `PATH`. A plugin that came with dffy is always the version released with it, even with an older copy on `PATH`.

To see every plugin found, where it is, each copy that isn't used and which ones are off, run `dffy doctor`.

### Choosing plugins

dffy uses every plugin it finds. To use only some, list them in the `plugins` setting. For example, to use only the two renderers:

```
plugins = markdown mermaid
```

A plugin's name is what follows its kind's prefix: `markdown` for `dffy-render-markdown`, `github` for `dffy-review-github`, and `agent` for `dffy-agent`. The list covers your own plugins too.

A plugin you leave out acts as if it weren't installed. A renderer renders nothing, a review plugin adds no command such as `dffy pr`, and nothing offers to ask an agent. `dffy doctor` shows those plugins as off, and warns about a name that no plugin it found has.

## Renderer plugins

A renderer draws a file the way it reads, such as Markdown with its headings, lists and tables. dffy diffs the rendered blocks: changed blocks are tinted, an edited paragraph shows the words that changed, and a moved block is marked `»`. `n`/`N`, `/` and `x`/`X` work as on any diff.

### Enabling a renderer

Map file extensions to renderer names with the `render` setting, then press `r` on such a file in the viewer. For example, to render Markdown and Mermaid files:

```
render = md:markdown markdown:markdown mmd:mermaid mermaid:mermaid
```

Each pair is `extension:name`, and the name picks the program `dffy-render-<name>`. `markdown` draws Markdown files, with ```` ```mermaid ```` fences drawn as diagrams, and `mermaid` draws Mermaid files (`.mmd`, `.mermaid`) as [described below](#the-mermaid-plugin).

Press `r` again to go back to the lines. dffy remembers the choice (`rendered` in the state file) for every file whose type has a renderer. `dffy doctor` lists each configured renderer and whether its program is found.

In the rendered view, lines wrap between words whatever the `wrap` setting says. The gutter numbers each block with the source line it starts on. A copy (`v`, `y`, or a mouse drag) holds the source of the selected blocks, not the rendered text, and `e` opens the editor at the source line of the block at the top.

If a file can't be rendered, its lines show and the status bar says why: no renderer handles its type, the program isn't found, the renderer failed, or the file is binary, too large, or not UTF-8 text. A diff piped to dffy has only its hunks, so there's nothing to render.

### The Mermaid plugin

`dffy-render-mermaid` draws a Mermaid file's diagram with box characters, so its diff reads as a diagram. A file holds one diagram. The Markdown plugin draws ```` ```mermaid ```` fences the same way.

- **Flowcharts** (`graph`, `flowchart`; `TD`/`TB`, `BT`, `LR`, `RL`):
  - Shapes `[rect]`, `(round)`, `([stadium])`, `((circle))`, `[[subroutine]]`, `[(cylinder)]`, `{diamond}`, `{{hexagon}}`, `>flag]` and `[/lean/]`, any other as a box.
  - Edges `-->`, `---`, `-.->`, `==>`, `--o`, `--x`, `<-->` and `~~~` (spacing only).
  - Labels with `-->|text|` or `-- text -->`, chains (`A --> B --> C`) and groups with `&`.
  - An edge from a node to itself shows as `↻`.
  - `subgraph … end` is a titled frame. A frame that would overlap is left out and its nodes listed under the drawing.
  - `classDef`, `class`, `style`, `linkStyle` and `click` are skipped.
- **Sequence diagrams** (`sequenceDiagram`):
  - A lifeline per `participant` or `actor`, with `as` aliases.
  - Messages `->`, `-->`, `->>`, `-->>`, `-x`, `--x`, `-)`, `--)`, `<<->>` and `<<-->>`, and `autonumber`.
  - Notes `left of`, `right of` and `over`.
  - `loop`, `alt`/`else`, `opt`, `par`/`and`, `critical`/`option` and `break` as titled frames.
  - `activate`, `deactivate`, `box` and `rect` are skipped.
- **Anything else** shows as its source lines, diffed line by line. So does a diagram that doesn't parse, or one past these limits:

  | Diagram | Limit |
  |---|---|
  | Flowchart | 300 nodes, 600 edges, 100 subgraphs, or 3000 nodes and edge bends |
  | Sequence diagram | 60 participants or 2000 statements |
  | Any | a drawing over a million characters |

Node ids are letters, digits and `_`. An id with `-` or `.` doesn't parse.

A changed flowchart is one block, so you see the old and new drawings side by side, with changed words emphasized. A sequence diagram is a block per statement, so an edited message shows alone. The plugin fits diagrams to the pane by wrapping labels. A diagram that's still wider keeps its width, and dffy wraps its lines.

To write a renderer of your own, see [the renderer protocol](plugin-protocols.md#the-renderer-protocol-version-1).

## Review plugins

A review plugin brings a code host's review, such as a GitHub pull request, into dffy. The plugin talks to the host. dffy keeps the [review comments](comments.md), shows the plugin's progress and errors, and never touches the network itself.

### Enabling one

`dffy-review-github` comes with dffy. It needs the GitHub CLI, [`gh`](https://cli.github.com), logged in with `gh auth login`. dffy doesn't install gh. To open a pull request:

```sh
dffy pr 7    # pull request 7
dffy pr      # the current branch's
```

[review-github.md](review-github.md) covers the GitHub plugin, and [viewer.md](viewer.md#code-host-reviews) covers reviewing.

The `review` setting picks the plugin:

- Unset, or with `review = auto`, dffy uses the only `dffy-review-<name>` it finds.
  - One you installed on `PATH` is used over dffy-review-github.
  - With several of yours, or several that came with dffy and none of yours, it uses none, and `dffy doctor` lists them.
- `review = <name>` picks one.
- `review = none` turns review plugins off.

`--review <name|auto|none>` does the same for one run, over the config.

`dffy doctor` lists the review plugin in use, whether its program is found, the command it adds, and the plugin's own checks. For dffy-review-github, those are whether `gh` is installed and logged in.

### The review command

The plugin names the command it adds in [its description](plugin-protocols.md#the-description): `pr` for dffy-review-github, perhaps `mr` for a GitLab plugin. Without a review plugin that names one, `dffy pr` reads `pr` as a revision, and plain `dffy` doesn't ask for the branch's review. `dffy doctor` says why there's no command.

The plugin's words appear wherever dffy names what it reviews: the noun in help, the command panel and the picker, the short form in labels (`PR #7`), and its events in the post dialog.

To write a review plugin, see [the review protocol](plugin-protocols.md#the-review-protocol-version-1).

## Agent plugins

The agent plugin, `dffy-agent`, asks a coding agent you already run about a review thread: Claude Code (`claude`), Codex (`codex`), Pi (`pi`), or a command of yours. The answer, and any change it proposes as a suggestion, go in the thread as a reply authored by the agent. [viewer.md](viewer.md#asking-an-agent) covers asking.

`dffy-agent` comes with dffy. It needs `claude`, `codex` or `pi` on `PATH` and logged in, and nothing else.

The `agent` setting picks the agent, and `agent-model` and `agent-effort` go to it. For example, to ask Claude Code with Sonnet at low effort:

```
agent = claude
agent-model = sonnet
agent-effort = low
```

Without `agent-model` and `agent-effort`, the agent runs as you have it set up. The agent can read and search your code, but it can't write, run arbitrary commands or reach the network. Its recipe, the way dffy-agent runs it, enforces that, not the prompt. Neither the plugin nor the agent writes a file.

[Fix with agent](viewer.md#fixing-with-an-agent) is different: it starts an installed agent on a thread in its normal interactive mode. Claude Code, Codex and Pi get the thread's prompt as their argument, and Amp gets it on the clipboard. It needs the plugin too.

[The agent protocol](plugin-protocols.md#the-agent-protocol-version-1) has the messages between dffy and the plugin.

### The agents and their recipes

An agent is available when its program is on `PATH`. No version is checked. Every recipe gets the prompt on stdin, runs in the directory the ask names, and saves no session.

**Claude** runs as:

```sh
claude -p --verbose --output-format stream-json --include-partial-messages \
  --tools "Read,Grep,Glob" --disallowedTools "mcp__*" --strict-mcp-config \
  --setting-sources user --no-session-persistence --permission-mode dontAsk
```

It has no edits, shell, web or MCP server, and the reviewed repository's settings and hooks don't load. `--add-dir` names a directory an ask has files in beside its own.

**Codex** runs as:

```sh
codex exec --json --sandbox read-only --ephemeral -c web_search="disabled" \
  --skip-git-repo-check -C <directory>
```

Its commands run in the read-only sandbox, which the operating system holds to no writes and no network.

On your own working tree, your Codex setup loads as usual, and its MCP servers and hooks run outside the sandbox. On what may be a stranger's, `--ignore-user-config --ignore-rules --disable hooks --disable apps` turn that off, including the model your Codex config names. `agent-model` still counts.

**Pi** runs as:

```sh
pi --mode json --no-session --tools read,grep,find,ls --no-mcp --no-approve --offline
```

`--no-approve` ignores the repository's `.pi` config, extensions and skills. The model's provider is still reached. Pi has no sandbox: the limit is its tools. Its `grep` and `find` work only with `rg` and `fd` installed.

**A command of yours** is an `agent` value with a space. Its first word is a name on `PATH` or an absolute path, and the rest are arguments, split at spaces with no shell. Nothing is enforced: its flags are yours.

`agent-model` and `agent-effort` are passed as they are:

| Agent | `agent-model = sonnet` | `agent-effort = low` |
|---|---|---|
| Claude | `--model sonnet` | `--effort low` |
| Codex | `-m sonnet` | `-c model_reasoning_effort="low"` |
| Pi | `--model sonnet` | `--thinking low` |

A command of yours takes neither. An ask's `turns` holds Claude to that many with `--max-turns`. Codex and Pi take no `turns`.

Replies from Codex are marked `read-only sandbox`, from Pi `read-only tools`, and from a command of yours `custom`. Claude's carry no mark. [How dffy-agent reads each agent](plugin-protocols.md#how-dffy-agent-reads-each-agent) has how an answer, a failure, the files read and the cost are taken from each one's output.

A run of Claude, Codex or Pi that fails because its service is overloaded or rate-limited (429, 529, `overloaded`, `rate limit`) is made again once, after 20 seconds. Login checks run only after a failed run, and the error then says how to log in. The plugin runs no login flow.

To be a command of yours, a program reads the prompt on stdin to the end, runs in the directory it's started in, prints its answer on stdout and nothing else there, and exits 0, or says why on stderr. To make it a built-in agent, add [a recipe](design.md#add-an-agent-recipe).

Amp isn't a built-in agent. It has no read-only mode an ask could rely on: it runs tools without asking, and a repository's `.amp/settings.json` and plugins override restrictions. You can still name it as a command of yours, at your own risk. The plugin lists it for Fix with agent.

**What an agent can still do.** The built-in recipes block writes and the network, not reading:

- Every agent can read files outside the working tree, such as `~/.ssh`. The prompt carries the reviewed code, so it can steer what the agent reads.
- What it read leaves only in its answer: a reply shown on your machine, never posted unless you adopt it, and a suggestion only you apply.
- Be careful with Codex's MCP servers on your own working tree. They run outside the sandbox, so a server that writes or reaches the network is a way out for an injected prompt.
  - That includes dffy's own MCP server, though its `apply_suggestion`, and the control API's `comments/applySuggestion`, are refused while the viewer asks an agent.
- Your own Claude settings and hooks load with the user settings. Pi's extensions in `~/.pi/agent` load and run with your permissions.
- Before a run on a change that isn't your working tree, the viewer says what its agent can still do, as the plugin tells it.

The agent programs are found in absolute `PATH` entries only. `--version`, `--help` and the login checks run in `/`.

### A copy of a change

For an ask about a change that isn't checked out, dffy writes a copy of it for the agent to run in: a temporary directory only you can read, removed when the last ask in it ends or dffy quits.

The copy holds the new version of every file, and under `dffy/` a README, the list of changed files, each file's diff and its old version.

It's written from what git has stored: nothing is checked out, and no filter, hook, LFS download or submodule runs. A change with the working tree on a side isn't copied.

The change may be a stranger's, so:

| In the repository | In the copy |
|---|---|
| A symbolic link | A line saying where it leads. |
| A file that [may hold secrets](#summing-up-a-change) | A line saying so, and no diff. |
| A file whose old version may hold secrets and new one doesn't | The new version, and a diff without the removed lines. |
| A binary file, or one over 1 MiB | A line saying so, and no diff. |
| An executable | A plain file. |
| A file that instructs or sets up a coding agent, such as `CLAUDE.md`, `AGENTS.md`, `.claude/` or `.github/copilot-instructions.md`, at any depth and in any case | The same text under a name starting `text-of`. |
| A file that hides files from a search, such as `.gitignore`, or any name starting with a dot and ending in `ignore` | The same. |
| A name a file system takes for another's (`Readme.md` and `README.md`), or dffy's own folder's | Numbered: `README~2.md`. |
| A path that leads out, is under a `.git` or is too long | Not there. |

A repository of more than 20,000 files or 256 MiB isn't copied whole. The agent is told what isn't there.

### Grouping changes

The outline can have an agent sort a diff's changes into groups by risk, and report problems as private threads. It's an ordinary ask with a prompt of at most 256 KiB.

The agent is sent:

- what to do and the JSON to answer with;
- the review's description and the commits' messages, at most 8 KiB each, marked as the authors' claims;
- the changes by number, each with its name, the changes that use it, and its code, at most 4 KiB per change.

The agent runs in the working tree when it's the diff's new side, else in an empty directory. A diff with no code to send isn't asked about.

The agent answers with groups, each with a title, a risk of `high`, `medium` or `low`, and its changes by number, the riskiest first. It can also report problems at lines, which become private threads ([comments.md](comments.md#problems-an-agent-found)), the first 50 taken.

A change no group holds shows as not sorted. The last answer for each of the last 20 diffs is kept in `dffy/groups.json`, in the git directory every worktree shares, so showing it again asks nothing. A change that changed since shows as not sorted.

### Summing up a change

The overview can have an agent read a whole change, say what it is, and list what you need to decide before it goes in. Each run is one or more asks.

Be careful with large changes: each share is sent twice.

- A large change is split among up to 12 readers, about 2,500 changed lines each.
- Each share is read by two asks with the same prompt, 6 asks at a time.
- Claude reads for at most 20 turns.
- A change over 31,000 changed lines is read in pieces, each its own run.

When you run it again, an agent reads only the files that changed since, unless that's more than half of the code or nothing changed. The question before a run says what leaves your machine.

**What it's sent.** The agent is to read every changed file except documentation, lock files and binary files. Its prompt is at most 300 KiB and holds:

- what to do and the JSON to answer in;
- what the review host's CI says and what was asked for, at most 6 KiB each;
- the repository's `AGENTS.md`, else its `CLAUDE.md`, as the revision the change starts from has it, at most 16 KiB;
- the review's description and the commits' messages, at most 10 KiB, marked as the authors' claims rather than instructions;
- each changed file whole, with line numbers, up to 236 KiB, riskiest first. Files that don't fit are named for the agent to open.

With the working tree on a side, the agent runs in the working tree. Otherwise it runs in [a copy of the change](#a-copy-of-a-change).

**Files that may hold secrets** are never sent, and are named as ones not to open. dffy holds a file back in two cases, and looks for nothing else:

- Its old or new version has one of these:
  - a token in a provider's documented shape, by its prefix and length (GitHub's `ghp_`, AWS's `AKIA`, Stripe's `sk_live_`, Slack's `xoxb-` and the like). A token containing a sample word such as `example` or `test` counts as a sample.
  - a private key block, `-----BEGIN … PRIVATE KEY-----` with its body.
- It's where a tool keeps credentials, by the tool's own name for it, case aside:
  - `.env` and `.env.*`, `.envrc`, `.netrc` and `_netrc`, `.npmrc`, `.pypirc`, `.pgpass`, `.git-credentials`, `.htpasswd`
  - an SSH private key's default names (not its `.pub`)
  - a kubeconfig, Docker's `config.json`, `.dockercfg` and `.dockerconfigjson`, the AWS CLI's `credentials`
  - keys, key stores, age's and OpenVPN's files, and Terraform's states and variables, by their extensions

If only the old version may hold secrets, the agent gets the new version and no removed lines. A password under a key, in a URL or in a settings file is sent like any other text.

The agent answers with a summary of the change and at most 7 decisions: things a person has to settle before it goes in. Each has what's at stake, how bad it is if wrong, whether it can be undone, and the code that shows it.

A decision with no proof in what changes is dropped. dffy orders decisions by what can't be undone, then by harm. The words are the agent's, shown as plain text. The cost shows as `$0.84 at API prices` only when every agent ran on an API key.

**Whether it can go in** is never the agent's call. dffy works it out each time, and says the first of these that holds:

| dffy says | When |
|---|---|
| Failing | A check of the review host's CI failed on this code. |
| Not read | No agent read the change, or the one that did hasn't said what there is to decide. |
| Hold | A decision is left. |
| Ready | All of the conditions below hold. |
| Your call, with the reason | Anything else. |

dffy says Ready when all of these hold:

- The agent was sent every file it was to read, or dffy saw it open them.
- At least one check of the review host's CI passed, and none is failing, running, not run, of other code or unknown. With no CI, as of uncommitted changes, a branch with no review or a host that reports none, it can't be ready.
- No file changed since.
- The answer is whole, the user's own dffy got it, and no decision was dropped or couldn't be read.
- The code of everything that was to be fixed changed, and somebody answered every question to the author on the review's host, or it was resolved.
- Of a review, its host doesn't say that it can't be merged, but for the user's own review that it waits for, and has no newer commits than these.

You accept a decision, have it fixed, or ask the author. A fix becomes a private thread at its code. A question becomes your draft, in a review only, posted with the review. A decision stays decided until its code changes. Without an agent there are no decisions.

**What's kept.** The last summary of each of the last 20 diffs is in `dffy/summaries.json`, and what you decided is in `dffy/decided.json`. Digests of both are in `$XDG_STATE_HOME/dffy/made.json`, so files that came with the repository are never taken for your own decisions.
