# Checks

Checks are your own commands for a repository, such as its linter and its tests. dffy runs them on the code a diff shows, when you press `r` on [the overview](viewer.md#the-overview), and says there whether the change passes them.

```sh
git config --add dffy.check 'lint: task lint'
git config --add dffy.check 'test: cargo nextest run -p dffy'
dffy doctor    # lists them, without running any
```

## Naming them

Each `dffy.check` value in git's config is one check. Use `git config --add`, which quotes the value as git's config needs.

- **Where**: git's own files, in git's order: the system's, yours (`--global`), the repository's, then the worktree's (`--worktree`). They add up, and an empty value drops those before it, so `git config --add dffy.check ''` in a repository leaves out your global ones.
- **Name**: `lint: task lint` names the check `lint`. A name is letters, digits, `-` and `_`, then a colon and a space. Without one, the command is its name.
- **Words**: the command is split at spaces and run without a shell. Quotes and backslashes work as in a shell. A pipe, `&&`, a redirection or a `$` needs one.
- **Shell**: a command that starts with `!` runs in `sh`, as a git alias does: `fmt: !cargo fmt --check && taplo fmt --check`.
- **Once**: the same command twice is one check, with the last one's name.

A file in the working tree never names a check, not even one git's config includes (`include.path = ../.gitconfig`), as a pull request could change it. Neither does any file that such a one includes, wherever that is, nor the config of a repository another user owns. `dffy doctor` says so when it leaves one out.

## Running them

Checks run one after another, at the working tree's root, in your environment. They have no stdin and no terminal, so one that asks for a password fails. There's no time limit.

Stopping them (`esc` on the overview) ends the one running, with everything it started, and leaves out the rest. So does closing dffy, or dffy being killed. What a check leaves running when it ends is ended too. dffy asks first (`SIGTERM`, to the check's process group), and kills what's there two seconds later. A process that left the group, as a daemon does, goes on unless the check ends it when it's asked to, as test runners do with their tests.

Running the checks runs the change's own code: its build scripts, its tests. So dffy asks first, listing the commands, and asks again when a command or the repository is new to you. `enter` runs them once the last of them was on screen. What you agreed to is kept in `$XDG_STATE_HOME/dffy/checks.json`.

They run only when the working tree is what the diff shows:

| Diff | They run when |
|---|---|
| Uncommitted changes, or a revision or a checkpoint against the working tree | Always |
| `--staged` | Nothing is unstaged or untracked |
| A range, a commit or a review | Its newer side is checked out, with nothing uncommitted or untracked |
| Two paths outside git | Never |

One dffy at a time runs them in a working tree.

## Results

| Result | When |
|---|---|
| passed | It exited with 0 |
| failed | It exited with another status, or a signal ended it |
| stopped | You stopped it |
| couldn't start | The program isn't there, or the command can't be read |

The last 64KB a check printed is kept, stdout and stderr together. `enter` on the check shows it.

A result is of the code it ran on: the path, mode and content of every file git doesn't ignore. After an edit the check hasn't run since the code changed, and once the edit is undone its result holds again. While dffy reads what the code is now, it says that it's checking. Staging or committing the same files changes nothing. When the code changed while a check ran, its result holds for neither, so run it again. What isn't seen:

- a submodule's files;
- ignored files and your environment;
- an edit made and undone while a check ran.

Results are kept in `dffy/checks.json` of the git directory, for every worktree, the last 40. A check you stopped leaves the result before it. Only results of your own dffy count: `$XDG_STATE_HOME/dffy/made.json` tells them from those that came with a repository somebody gave you. With a repository that moved, run the checks again.
