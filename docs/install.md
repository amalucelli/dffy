# Install

dffy runs on Linux and macOS. You can install it with Homebrew or the install script:

```sh
brew install --cask amalucelli/tap/dffy
# or
curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | sh
```

## Install script

The script checks the download against the release's `checksums.txt`, then puts `dffy` in `~/.local/bin` and its plugins in `~/.local/bin/dffy-plugins`. It needs `curl` or `wget`, and `sha256sum` or `shasum`. It never asks for root.

`DFFY_INSTALL_DIR` changes the directory, and `DFFY_VERSION` picks a release. For example, to install v0.1.0:

```sh
curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | DFFY_VERSION=v0.1.0 sh
```

The Linux binaries link glibc, so the script stops on musl systems such as Alpine. Build from source there.

## Debian, Ubuntu and Fedora

Each release has `.deb` and `.rpm` packages for x86_64 (`amd64`) and aarch64 (`arm64`):

```sh
# Debian, Ubuntu
curl -fsSLO https://github.com/amalucelli/dffy/releases/latest/download/dffy_amd64.deb
sudo apt install ./dffy_amd64.deb

# Fedora, RHEL
sudo dnf install https://github.com/amalucelli/dffy/releases/latest/download/dffy_amd64.rpm
```

They put dffy and its plugins in `/usr/lib/dffy`, with `dffy` linked into `/usr/bin`, and install the man page and the completions for bash, zsh and fish. There's no package repository yet, so upgrade by installing the new release's package the same way.

## mise

```sh
mise use -g github:amalucelli/dffy
```

mise installs from the same release archives, with the plugins.

## From source

You need stable Rust 1.90 or newer.

```sh
cargo install --locked --git https://github.com/amalucelli/dffy dffy
```

That puts `dffy` in `~/.cargo/bin`, without the plugins. To build them too:

```sh
cargo install --locked --git https://github.com/amalucelli/dffy \
  dffy-render-markdown dffy-render-mermaid dffy-review-github dffy-agent
```

From a clone, `task dffy:install` installs both the way a release does, in `~/.local/bin`.

## Plugins

The experimental plugins come with dffy, in the `dffy-plugins` folder beside its binary: `dffy-render-markdown`, `dffy-render-mermaid`, `dffy-review-github` and `dffy-agent`. dffy uses all of them unless the [`plugins` setting](plugins.md#choosing-plugins) picks some.

- `dffy-review-github` needs the GitHub CLI, [`gh`](https://cli.github.com), logged in with `gh auth login`.
- `dffy-agent` needs Claude Code (`claude`), Codex (`codex`) or Pi (`pi`), logged in.

`dffy doctor` checks both. If you installed the old Homebrew casks for the plugins, remove them with `brew uninstall --cask <name>`.

### Claude Code

dffy's Claude Code plugin makes each session listen for the threads you send from the viewer ([agents.md](agents.md#claude-code)):

```sh
claude plugin marketplace add amalucelli/dffy
claude plugin install dffy@dffy
```

## Shell completions

Homebrew and the `.deb` and `.rpm` packages install them, and each release archive has them in `completions`. Otherwise, `dffy completions <shell>` prints a completion script for `bash`, `zsh`, `fish`, `elvish` or `powershell`:

```sh
dffy completions fish > ~/.config/fish/completions/dffy.fish
dffy completions zsh > ~/.zfunc/_dffy    # with fpath=(~/.zfunc $fpath) before compinit
dffy completions bash > ~/.local/share/bash-completion/completions/dffy
```

Regenerate the script after you upgrade or set a review plugin, so it includes the plugin's command, such as `dffy pr`.

## Man page

`task dffy:man` writes the man page to `target/dffy.1`. To install it, copy it into a directory on your `MANPATH`, such as `~/.local/share/man/man1/`.

## Platforms

dffy runs on Linux and macOS, on x86_64 and aarch64. Windows isn't supported.

dffy doesn't need git to show diffs. Using it as git's pager does, and so do staging and resolving conflicts in the viewer ([git.md](git.md#when-dffy-runs-git)).
