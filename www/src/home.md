# dffy

> dffy is a fast git diff viewer for the terminal, built for reviewing the code your coding agent writes. It runs on Linux and macOS, x86_64 and arm64.

The viewer opens a Linux kernel release diff, 13,168 files and a 48MB patch, in 8.1ms ([benchmarks](docs/benchmarks.md)). It also works as git's pager, as the `git add -p` filter and as a difftool ([git integration](docs/git.md)).

## Install

```sh
brew install --cask amalucelli/tap/dffy
curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | sh
mise use -g github:amalucelli/dffy
```

The GitHub, Markdown, Mermaid and agent plugins come with it. Other ways: [install](docs/install.md).

## Reviewing an agent's change

- A [walkthrough](docs/walkthrough.md) explains a change in parts to read in order. The agent that made the change writes it, with `dffy walkthrough apply --as <name>`.
- A check has an agent look for what's wrong, unsafe, slow or untested, and fix a problem after proving it with a failing test ([checking a change](docs/viewer.md#checking-a-change), [findings](docs/findings.md)).
- [Review comments](docs/comments.md) are threads on lines. An agent reads them with `dffy comments --open` and replies with `dffy comments apply --as <name>`. It never resolves a thread and never posts to a code host.
- `dffy pr` reviews a GitHub pull request ([GitHub pull requests](docs/review-github.md)).

## Setting up an agent

| Agent | Setup |
|---|---|
| Claude Code | `claude plugin marketplace add amalucelli/dffy`, then `claude plugin install dffy@dffy` |
| Codex, Pi, Amp | `dffy agents setup` |
| Agents without a shell | `dffy mcp`, a Model Context Protocol server over stdio |

`dffy agents show` prints the guide the skill points agents to ([coding agents](docs/agents.md)). With it, an agent reads changes with `dffy --json --stat` and `dffy --json -- <path>` instead of `git diff` ([JSON output](docs/json.md)), and its own last turn with `--since-checkpoint`. The [MCP server](docs/mcp.md) has the same reads, replies, walkthroughs and findings as tools.

## Docs

- [Usage](docs/usage.md): every subcommand and flag.
- [Viewer](docs/viewer.md): layout, search, the overview, the outline, small screens.
- [Keys](docs/keys.md): every action with its default keys.
- [Configuration](docs/config.md) and [themes](docs/themes.md).
- [Plugins](docs/plugins.md) and [plugin protocols](docs/plugin-protocols.md).
- [llms.txt](/llms.txt): every docs page, in Markdown.
