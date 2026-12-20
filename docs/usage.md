# Usage

`dffy` shows the changes in a git repository. Run it with no arguments to see everything you haven't committed, or give it revisions the way you would to `git diff`:

```sh
dffy                        # staged, unstaged and untracked changes
dffy main..                 # main against HEAD
dffy show HEAD~2            # a commit with its message
dffy main.. -- src/         # only files under src/
dffy a.txt b.txt            # two files, no repository needed
```

On a terminal it opens the [viewer](viewer.md). In a pipe it prints the diff.

```
dffy [options] [--show-comments] [<rev>...] [-- <path>...]
dffy [options] --since-checkpoint[=<n>] [-- <path>...]
dffy [options] [--no-index] <path> <path>
dffy --json [--show-comments] [options] [<rev>...] [-- <path>...]
dffy show [<rev>] [-- <path>...]
dffy config [--default]
dffy comments [--json | --markdown] [--session] [--open | --resolved] [--path <path>] [--branch <name> | --all-branches]
dffy comments apply [--as <name>] | comments import <file> | comments rm --resolved [--branch <name> | --all-branches]
dffy comments prompt [<id> | --open [--json]]
dffy comments listen --as <name> [--key <key>] [--takes walkthrough] | comments listening --key <key> [--edited]
dffy walkthrough [show] [--json | --changes] [<rev>...] | walkthrough apply --as <name> [<rev>...] | walkthrough rm [<rev>...]
dffy asked | asked rm <id>... | asked rm --all | asked add --as <name>
dffy <review-command> [<number>]    # e.g. dffy pr, with a review plugin set
dffy mcp
dffy ctl views | open <path>[:<line>[:old]] | focus <id> | selection | state | comment <path>:<line> <text> | apply-suggestion <id> | schema
dffy agents setup [--agent <agent>] [--project] [--dry-run] [--force] | agents status|remove [--agent <agent>] [--project] | agents show
dffy rex install|status|remove
dffy checkpoint
dffy themes | doctor [--json | --verbose] | daemon status|stop [--all] | completions <shell>
```

Without a subcommand dffy runs `diff`, so `dffy main..HEAD` is `dffy diff main..HEAD`. A revision named like a subcommand needs the explicit form: `dffy diff config`.

## What to compare

Revisions use git's syntax: branch and tag names, short ids, `HEAD~3`, `@{u}` and so on. An empty side of a range means `HEAD`.

| Command | Compares |
|---|---|
| `dffy` | `HEAD` with the working tree: staged, unstaged and untracked changes |
| `dffy --staged` (`--cached`) | `HEAD` with the index, as `git diff --cached` |
| `dffy --unstaged` | The index with the working tree, as plain `git diff` |
| `dffy --all` | Everything uncommitted, when `default-diff = unstaged` is set |
| `dffy <rev>` | `<rev>` with the working tree |
| `dffy --staged <rev>` | `<rev>` with the index |
| `dffy <a> <b>`, `dffy <a>..<b>` | `<a>` with `<b>` |
| `dffy <a>...<b>` | The merge base of `<a>` and `<b>` with `<b>` |
| `dffy <rev>^!` | The first parent of `<rev>` with `<rev>` |
| `dffy show <rev>` | Same as `<rev>^!`, plus the commit header |
| `dffy --since-checkpoint[=<n>]` | The latest checkpoint, or checkpoint `<n>`, with the working tree ([git.md](git.md#checkpoints)) |

`--merge-base` makes the old side the merge base of the revision and `HEAD`, or of both revisions. `-R` swaps the two sides.

An unknown revision exits with the closest ref or subcommand name as a hint.

### Paths

Paths go after `--` and limit the diff to files under them:

```sh
dffy main.. -- src/ tests/
```

A path is relative to the current directory and matches whole path components, so `src/li` doesn't match `src/lib.rs`. Globs aren't supported.

`--focus <path>` limits printed output to files under that path. The viewer still lists every file and opens at the first one under it.

## Comparing files and folders

You can compare two files or two folders without a repository:

```sh
dffy a.txt b.txt                    # two files
dffy old/ new/                      # two folders, file by file
dffy notes.md backup/               # notes.md with backup/notes.md, as diff does
curl -s "$URL" | dffy - local.json  # stdin as one side
dffy --no-index main dev            # files named like revisions
```

Highlighting, `--syntax`, `--stat`, `--watch`, themes and keys all work. `/dev/null` stands for a missing file, so the other side shows as added or deleted.

Inside a working tree, two paths that are both also revisions are compared as revisions, as git prefers. If only one of them is, dffy stops with an error. To compare them as files, use `--no-index`.

Folders are compared the way `diff -r` does. Nothing is left out by default: dot files, `.git` and what `.gitignore` lists are all compared, and symlinks are followed. To leave paths out:

- `--exclude <glob>` leaves out paths matching a gitignore-style pattern, relative to the folders. Repeatable.
- `--gitignore` leaves out what each folder's `.gitignore` files list, and `.git` directories.

To use dffy as `git difftool`, see [git.md](git.md#git-difftool).

## A diff on stdin

```sh
git diff | dffy
dffy < change.patch
dffy - < change.patch
```

With no revisions, dffy reads a pipe or a file on stdin as a diff. `-` alone reads stdin explicitly and can't be combined with revisions. It never reads a terminal, `/dev/null` or a socket on stdin, so it doesn't hang in scripts and CI.

A diff read this way has only its hunks, so the viewer can't show more context, diff by syntax or highlight code. [git.md](git.md#piped-input) covers piped input on a terminal.

### `--color-only`

```sh
git diff | dffy --color-only
```

`--color-only` colors a diff read from stdin and changes nothing else: one output line per input line, with the same text. It's for git's `interactive.diffFilter` ([git.md](git.md#git-add--p)).

## Viewer or printed output

dffy opens the viewer when stdout is a terminal. It prints instead when:

- `--stat`, `--name-only`, `--name-status`, `--exit-code` or `--json` is given.
- `--paging=never` is given, or `paging = never` is set.
- There's nothing to show and the viewer wouldn't be watching. dffy prints `no changes` and exits.

Printed output on a terminal goes through a pager: `$DFFY_PAGER`, then the `pager` setting, then `$PAGER`, then `less -RFX`. A pager of `cat`, or an empty one, means no pager. To a pipe or a file, dffy writes the plain diff.

## Output options

These work in the viewer and in printed output. Each has a setting in [config.md](config.md), and the flag wins for that run.

| Option | Effect |
|---|---|
| `--split`, `--unified` | Side-by-side or unified layout. By default the layout splits on terminals at least 140 columns wide. |
| `-U <n>`, `--unified=<n>` | Lines of context around each change. `full` shows the whole file with the changes inline. Bare `--unified` only picks the layout. |
| `-w`, `--ignore-all-space` | Ignore whitespace when comparing lines. |
| `-b`, `--ignore-space-change` | Ignore changes in the amount of whitespace. |
| `--no-renames` | Don't pair deleted and added files as renames. |
| `--syntax`, `--no-syntax` | Diff code by syntax: emphasize only changed tokens, dim reformatted code (`~`) and mark moved code (`»`). |
| `--highlight`, `--no-highlight` | Syntax highlighting on or off. Files over 512KB are never highlighted. |
| `--wrap`, `--no-wrap` | Wrap long lines, or cut them at the edge. |
| `--watch` | `diff` only. Refresh as files, the index or refs change ([watch.md](watch.md)). |
| `--goto <path>[:<line>[:old]]` | `diff` only. Start the viewer on that file, at a line of its new side, or of its old side with `:old`. |
| `--thread <id>` | `diff` only. Start the viewer on the review thread holding comment `<id>`. `dffy comments --json` lists ids. |

Binary files, and files of 64MB or more, get a one-line summary instead of a diff.

## Summaries and exit status

| Option | Prints |
|---|---|
| `--stat` | A diffstat, as `git diff --stat` |
| `--name-only` | Changed paths |
| `--name-status` | Changed paths with a status letter: `A` added, `D` deleted, `M` modified, `R` renamed, `T` type changed, `U` unmerged, `?` untracked |
| `--exit-code` | The diff, then exits with 1 if there were differences and 0 if not |

You can give only one of the three summaries. `--exit-code` combines with them. For example, to print the stat and exit 1 if `main..` has changes:

```sh
dffy --exit-code --stat main..
```

## JSON output

```sh
dffy --json main..
```

`--json` writes the diff as JSON Lines: a header, an object per file with its hunks and lines, then an end object. It's never colored or paged. [json.md](json.md) has the schema.

- `--syntax` adds moved and reformatted marks.
- `--outline` adds the functions, types and other definitions each file adds, changes or removes.
- `--highlight-spans` adds each line's syntax highlighting.
- With `--stat`, `--name-only` or `--name-status`, file objects have no hunks.

## Review comments in printed output

```sh
dffy --show-comments main..
dffy --json --show-comments main..
```

The viewer always shows review comments. Printed output and `--json` show them only with `--show-comments`, each thread as a box under the line it's on. On a terminal the viewer still opens, so add `--paging=never` to print.

The threads come from `--comments <file>`, or with `--session` from the review session the viewer has open, else from the repository's local file ([comments.md](comments.md)).

`--show-comments` doesn't combine with `--stat`, `--name-only` or `--name-status`. It doesn't read stdin, so it doesn't work in git's pager setup.

## Subcommands

| Command | What it does |
|---|---|
| `diff` | Changes between the working tree, the index and revisions. The default. |
| `show [<rev>]` | A commit against its first parent, with the commit header. `<rev>` defaults to `HEAD`. |
| `comments` | Lists, prints and changes review comments, and hands them to coding agents ([comments.md](comments.md#reading-dffy-comments)). |
| `asked` | Lists or deletes what you asked your coding agent for in this working tree ([asked.md](asked.md)). |
| `<review command> [<id>]` | Experimental. Opens a code host's review, such as `dffy pr 123` with `dffy-review-github` ([plugins.md](plugins.md#the-review-command)). |
| `config` | The effective settings and where each comes from. `--default` prints every key with its default ([config.md](config.md)). |
| `themes` | The available themes, with a preview. `--dump <name>` prints a built-in theme as a file ([themes.md](themes.md)). |
| `checkpoint` | Takes a checkpoint of the working tree and prints its number ([git.md](git.md#checkpoints)). |
| `doctor` | Checks what dffy depends on. `--verbose` prints every check, `--json` one object ([troubleshooting.md](troubleshooting.md#dffy-doctor)). |
| `mcp` | A Model Context Protocol server for coding agents ([mcp.md](mcp.md)). |
| `ctl` | Drives the running viewer in this working tree, or the one `--view <id>` names ([control.md](control.md)). |
| `agents` | Installs, checks or removes the skill that teaches coding agents to use dffy ([agents.md](agents.md)). |
| `rex` | Puts dffy's actions in the Rex terminal's command palette ([viewer.md](viewer.md#rexs-command-palette)). |
| `daemon status`, `daemon stop` | Inspect or stop the watch broker, and with `--all` the listening sessions too ([watch.md](watch.md#dffyd)). |
| `completions <shell>` | A shell completion script ([install.md](install.md#shell-completions)). |

## Global options

These go before or after the subcommand.

| Option | Effect |
|---|---|
| `-C <path>` | Run as if dffy started in `<path>`. |
| `--color auto\|always\|never` | When to color output. `auto` follows `NO_COLOR` and `CLICOLOR_FORCE`. |
| `--paging auto\|always\|never` | `never` prints and keeps the viewer from opening. `always` opens the viewer even for a piped diff that fits one screen. |
| `--theme <name>` | A built-in theme or a file in the config's `themes/` directory ([themes.md](themes.md)). |
| `--comments <file>` | The review comments file ([comments.md](comments.md#where-the-file-is)). |
| `--review <name>` | The review plugin `dffy-review-<name>` for this run. `auto` uses the only one found, `none` uses none ([plugins.md](plugins.md#review-plugins)). |
| `-h`, `--help` | Help. `dffy diff --help` lists the diff options. |
| `-V`, `--version` | The version. |

## Exit codes

| Code | When |
|---|---|
| 0 | Success, including when the reader of the output goes away (`dffy main.. \| head`). |
| 1 | `--exit-code` found differences, or `dffy doctor` found a failing check. |
| 128 | Usage errors, unknown revisions, not a repository, and other errors, as git uses. |
| 130 | Ctrl-C while a pager was showing the output. |

## Environment

| Variable | Effect |
|---|---|
| `NO_COLOR` | With `--color auto`, turns color off. |
| `CLICOLOR_FORCE` | With `--color auto`, turns color on even when stdout isn't a terminal, unless it's `0`. |
| `COLORTERM` | `truecolor` or `24bit` makes `indicators = auto` tint changed lines. Otherwise they get a bar. |
| `DFFY_PAGER`, `PAGER` | The pager for printed output ([above](#viewer-or-printed-output)). |
| `VISUAL`, `EDITOR` | The editor `e` opens, in that order, then `vi`. |
| `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME`, `XDG_RUNTIME_DIR` | Where the config, remembered state, cache and dffyd's sockets live ([config.md](config.md#other-files)). |
| `COLUMNS` | The width for printed output when neither stdout nor stderr is a terminal. |
