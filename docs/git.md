# dffy with git

dffy works alongside git. You can make it git's pager, its `git add -p` filter and its difftool, so the git commands you already use open in dffy.

## As git's pager

To have `git diff`, `git show` and `git log -p` open in dffy's viewer, set it as git's pager:

```sh
git config --global core.pager dffy
```

To try it once without changing your config, run `git -c core.pager=dffy diff`.

## `git add -p`

To get dffy's colors while you stage with `git add -p`, set it as git's diff filter:

```sh
git config --global interactive.diffFilter "dffy --color-only"
```

Use `--color-only` here, not plain `dffy`. git needs the filter to give back exactly the lines it was given, and it stops with `mismatched output from interactive.diffFilter` if they don't match.

After `git add -p`, the viewer stages and unstages more of the file as best as can be told, says when that's what it did, and discards nothing it can't tell for certain ([viewer.md](viewer.md#staging)).

## `git difftool`

To use dffy as git's difftool:

```sh
git config --global difftool.dffy.cmd 'MERGED="$MERGED" dffy "$LOCAL" "$REMOTE"'
git config --global difftool.prompt false
```

Then run `git difftool --tool=dffy`. git opens one file at a time, and `q` moves on to the next. With `-d`, as in `git difftool --tool=dffy -d main`, you get every file at once in one viewer.

Passing `MERGED` lets dffy name each file by its path in the repository, instead of by git's temporary copy.

## `diff.external`

If you've set `diff.external`, for example to `difftastic`, git writes that tool's output instead of a diff, and dffy passes it through unchanged. To see a diff in dffy, run `git diff --no-ext-diff`, or plain `dffy`, which reads the repository itself.

## Piped input

When you pipe something into dffy on a terminal, it looks at the input first:

- If it isn't a diff, such as the output of `git log` or `git blame`, dffy passes it through unchanged.
- If it's a diff that fits on one screen, dffy prints it. Set `paging = always` to open the viewer anyway.
- If it's a longer diff, dffy opens the viewer. With `git log -p`, each commit gets its own entry in the tree.

A piped diff holds only the lines git wrote, so there's no file view, syntax diff, highlighting or extra context. To print it instead, use `--paging=never`.

## Staged, unstaged and untracked

Plain `dffy` shows your staged, unstaged and untracked changes together, so running `git add` never hides a change from you. Each file's title says where it stands, such as `modified · partly staged`.

To see one side only:

```sh
dffy --staged      # like git diff --cached
dffy --unstaged    # like git diff
```

If you'd rather plain `dffy` act like `git diff`, set `default-diff = unstaged` in the [config](config.md). `dffy --all` then shows everything for one run.

In the viewer, `A`, `U` and `D` stage, unstage and discard a hunk, or just the lines you selected. A discard asks before it changes anything.

## Checkpoints

A checkpoint is a snapshot of your working tree. After you take one, dffy can show only what changed since, such as your agent's last turn.

```sh
dffy checkpoint             # take one; prints its number
dffy --since-checkpoint     # changes since the latest one
dffy --since-checkpoint=3   # changes since checkpoint 3
```

When you send threads to an agent, dffy takes a checkpoint for you first.

Taking a checkpoint doesn't touch your files, the index or `HEAD`. dffy keeps them under `refs/worktree/dffy/checkpoints/`, which git doesn't fetch or push by default, and keeps only the last 5. Files of 64 MiB or more aren't saved in a checkpoint.

## Merge conflicts

When a merge, rebase or cherry-pick stops on conflicts, you can resolve them in the viewer. For each conflict, keep one side, both, or the base, then write the file. [viewer.md](viewer.md#merge-conflicts) has the keys. Once no conflict markers are left, dffy offers to `git add` the file for you.

dffy reads git's standard seven-character markers, including the `diff3` and `zdiff3` styles. It can't resolve a binary file, a symbolic link, a submodule, or a file deleted on one side. Use git for those.

## Repositories without commits

Before your first commit, every file shows as added. Anything that needs `HEAD`, such as `dffy show`, fails just as it does in git.

## Line endings and filters

dffy compares your files the way git would store them, after line-ending conversion and clean filters such as Git LFS. If a filter's program isn't installed, dffy shows the file as it is on disk, with a note saying so.

## When dffy runs git

dffy reads the repository with its own code. It runs `git` only to stage and unstage (`git apply`), to mark a conflict resolved (`git add`), and to count new commits on a code host's review.
