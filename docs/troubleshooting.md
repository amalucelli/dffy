# Troubleshooting

Start with `dffy doctor`. It checks everything dffy depends on and prints a hint for each problem it finds.

## `dffy doctor`

```sh
dffy doctor              # in a repository
dffy doctor -C ~/src/linux
dffy doctor --verbose    # every check on its own line
dffy doctor --json       # one JSON object, for bug reports and scripts
```

Each row is one thing dffy uses: git, the repository, file watching, speed, the terminal, multiplexer, copying, color, the config, theme, pager, cache, `dffyd`, plugins, agents and dffy's agent skill.

A `✓` passes, `!` is a warning, `✗` a failure and `·` information. Problems come with a `hint:` line.

dffy exits with 1 when a check fails, and 0 otherwise, warnings included.

In `--json` output, `checks` is a list. Each entry has `name`, `status` (`ok`, `warn`, `fail` or `info`), `detail`, `notes` and `hints`.

## Copying: clipboard and OSC 52

`y`, `Y` and mouse selections copy with an OSC 52 escape sequence. The terminal handles it, so copying works over SSH and needs no clipboard tool. The terminal, and anything between dffy and it, has to pass the sequence on.

tmux drops OSC 52 unless `set-clipboard` is `on`, which `dffy doctor` checks. To turn it on for the running server, run the command below, and add the same setting to `~/.tmux.conf`:

```sh
tmux set -g set-clipboard on
```

For other multiplexers, copy something with `y` and paste it to find out. Some terminals ask before letting a program write the clipboard, or turn it off by default. Look for a clipboard or OSC 52 setting.

dffy refuses copies over 75KB, with a note, instead of cutting them short.

## Mouse or native selection

While dffy takes mouse input, the terminal's own selection doesn't work. To get it back, hold `shift` while dragging, which many terminals treat as a native selection. You can also turn the mouse off from the command panel (`space`), or start with it off with `mouse = false`.

## Colors

| Symptom | Cause | Fix |
|---|---|---|
| No color at all | `NO_COLOR` is set, `--color never` or `color = never` is in effect, or stdout isn't a terminal. | Pass `--color always`. |
| Bars instead of tinted lines | `COLORTERM` isn't `truecolor` or `24bit`. Some terminals don't set it, and some SSH sessions and multiplexers drop it. | Set `COLORTERM=truecolor` in the environment, or `indicators = background` in the config. |
| Tints too dark on a light background | The viewer asks the terminal for its background color, and multiplexers often don't pass the question on, so dffy assumes dark. Printed output never asks and uses dark tints. | Set `background = light`, which also applies to printed output. |

[themes.md](themes.md) covers the colors themselves.

## Watch mode stops refreshing

On Linux the usual cause is the inotify limit. `dffy doctor` shows it, and [watch.md](watch.md#linux-the-inotify-limit) shows how to raise it.

If `dffyd` is stuck, or left over from an older build, run `dffy daemon stop`. Open viewers and listening sessions start it again from the `dffy` they run. After an upgrade, also reopen them ([watch.md](watch.md#dffyd)).

A broker that doesn't answer at all leaves a stale socket in `$XDG_RUNTIME_DIR/dffy`, which you can delete.

## Git shows `difftastic`'s output, or no diff

With `diff.external` set, git hands dffy the external tool's output, which dffy passes through untouched. Use `git diff --no-ext-diff`, or plain `dffy` ([git.md](git.md#diffexternal)).

## `git add -p` says "mismatched output"

git stops with `mismatched output from interactive.diffFilter` when the filter is plain `dffy`. Set `interactive.diffFilter` to `dffy --color-only` ([git.md](git.md#git-add--p)).

## A garbled terminal after a crash

dffy restores the terminal when it exits, panics or is interrupted. If it was killed outright, such as with `kill -9`, the terminal can stay in the viewer's mode: no echo, the mouse printing escape codes. Type `reset` and press enter, even if you can't see what you type.
