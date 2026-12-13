# Install

dffy is a binary for Linux and macOS, with its [plugins](#plugins) in a folder beside it. Install it with Homebrew or the install script:

```sh
brew install --cask amalucelli/tap/dffy
# or
curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | sh
```

## Install script

The script downloads the release archive for your OS and architecture, checks it against the release's `checksums.txt`, and puts `dffy` in `~/.local/bin` with its plugins in `~/.local/bin/dffy-plugins`. It removes the copies of those plugins that older versions of the script put in `~/.local/bin` itself. It needs `curl` or `wget`, and `sha256sum` or `shasum`. It never asks for root.

| Option or variable | Default | Sets |
|---|---|---|
| `DFFY_VERSION` | the latest release | A release tag such as `v0.1.0` |
| `DFFY_INSTALL_DIR` | `~/.local/bin` | Where `dffy` and its `dffy-plugins` folder go |

`--plugin <name>` and `DFFY_PLUGINS` are accepted and ignored, with a note: every plugin comes with dffy, and the [`plugins` setting](plugins.md#choosing-plugins) picks the ones it uses.

```sh
curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | DFFY_VERSION=v0.1.0 sh
```

The Linux binaries link glibc, so the script stops on musl systems such as Alpine. Build from source there.

## mise

```sh
mise use -g github:amalucelli/dffy
```

mise installs from the same GitHub release archives, the plugins with dffy.

## From source

dffy builds with stable Rust 1.90 or newer.

```sh
cargo install --locked --git https://github.com/amalucelli/dffy dffy
```

That puts `dffy` in `~/.cargo/bin`, without the plugins. Build them the same way, and they're found on `PATH`:

```sh
cargo install --locked --git https://github.com/amalucelli/dffy \
  dffy-render-markdown dffy-render-mermaid dffy-review-github dffy-agent
```

From a clone, `task install` puts `dffy` in `~/.local/bin` and the plugins in `~/.local/bin/dffy-plugins`, as a release does. Either directory must be on your `PATH`.

## Plugins

The experimental plugins come with dffy, in the `dffy-plugins` folder beside its binary: the renderers `dffy-render-markdown` and `dffy-render-mermaid`, the review plugin `dffy-review-github`, and the agent plugin `dffy-agent`. Each is a separate program released at dffy's version, so a plugin is never older than the dffy that runs it.

- dffy finds them beside itself first, then plugins of your own on your `PATH` ([plugins.md](plugins.md#where-dffy-finds-plugins)).
- The `plugins` setting picks the ones dffy uses. Unset, it uses all of them ([plugins.md](plugins.md#choosing-plugins)).
- `dffy-review-github` needs the GitHub CLI, [`gh`](https://cli.github.com), logged in with `gh auth login`. Install gh yourself, such as with `brew install gh`. `dffy doctor` checks both.
- `dffy-agent` needs Claude Code (`claude`), Codex (`codex`) or Pi (`pi`), logged in.
- The Homebrew casks `dffy-render-markdown`, `dffy-render-mermaid`, `dffy-review-github` and `dffy-agent` are deprecated. Remove them with `brew uninstall --cask <name>`. While installed, `dffy doctor` names their copies as not used.

[plugins.md](plugins.md) covers turning them on.

### Claude Code

dffy's plugin for Claude Code is a plugin of Claude Code's, installed with its CLI. It makes each session listen for the threads you send from the viewer ([agents.md](agents.md#claude-code)):

```sh
claude plugin marketplace add amalucelli/dffy
claude plugin install dffy@dffy
```

## Shell completions

`dffy completions <shell>` prints a completion script for `bash`, `zsh`, `fish`, `elvish` or `powershell`.

| Shell | Command |
|---|---|
| fish | `dffy completions fish > ~/.config/fish/completions/dffy.fish` |
| zsh | `dffy completions zsh > ~/.zfunc/_dffy`, with `fpath=(~/.zfunc $fpath)` before `compinit` in `~/.zshrc` |
| bash | `dffy completions bash > ~/.local/share/bash-completion/completions/dffy` (needs the bash-completion package) |

Regenerate the script after upgrading, and after setting a review plugin. The script includes the plugin's command, such as `dffy pr`, only when one is set.

## Man page

`task man` writes the man page to `target/dffy.1`. It's generated from the same definitions as `--help`, and leaves out review plugin commands.

```sh
task man
man target/dffy.1
```

To install it, copy it into a directory on your `MANPATH`, such as `~/.local/share/man/man1/`. `dffy man`, hidden from `--help`, prints the same page in roff.

## Platforms

| OS | Architectures | File watching |
|---|---|---|
| Linux | x86_64, aarch64 | inotify |
| macOS | x86_64, aarch64 (Apple silicon) | FSEvents |

Windows isn't supported. [watch.md](watch.md) covers file watching on each OS.

dffy reads repositories with its own code and doesn't need git to show diffs. Using it as git's pager needs git, and so do staging and resolving conflicts in the viewer ([git.md](git.md#when-dffy-runs-git)).

Next: [usage.md](usage.md).
