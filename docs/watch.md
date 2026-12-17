# Watch mode

Watch mode keeps the viewer current as you edit, stage and commit. To turn it on, pass `--watch`, press `w` in the viewer, or set `watch = true` in the config:

```sh
dffy --watch
dffy --watch main        # main against the working tree, kept current
```

The status bar shows `watch` while it's on. Watching needs the viewer, so printed output warns and prints once.

## What is watched

When a file in the working tree changes, dffy diffs that file again. When the index, `HEAD` or a ref changes, it rebuilds the file list. Directories git ignores that hold no tracked files, such as `node_modules` or `target/`, never cause a refresh.

If watch mode misses a change, press `w` twice. Starting to watch always rescans.

Files and folders compared outside git ([usage.md](usage.md#comparing-files-and-folders)) are watched by the viewer itself, with no git rules.

## dffyd

Every viewer watching the same repository shares one watcher, held by a per-user process called `dffyd`. dffyd also serves the [control API](control.md).

You don't set it up. The first viewer or `dffy comments listen` starts it, and it exits a minute after the last viewer or listening session leaves. It's detached, so closing a terminal leaves it running. If it can't be started or reached, each viewer watches by itself and the status bar says so.

Its socket is in `$XDG_RUNTIME_DIR/dffy/`, or under `$TMPDIR/dffy-<uid>/` when `XDG_RUNTIME_DIR` isn't set. The directory must belong to you, with mode `0700`.

```sh
dffy daemon status        # the broker, its viewers, sessions and repositories
dffy daemon stop          # stop it; open viewers and sessions start it again
dffy daemon stop --all    # also end the listening sessions
```

After you upgrade dffy, stop dffyd and reopen your viewers and sessions, so they all run the new build. `dffy doctor` reports whether the broker is from the same build as the `dffy` asking.

## Linux: the inotify limit

On Linux dffy watches with inotify, which needs one watch per directory. Every process you run draws from the same per-user limit. A kernel-sized tree needs about 6,400 watches, and `dffy doctor` shows how many the current repository needs next to the limit.

To raise the limit:

```sh
sudo sysctl fs.inotify.max_user_watches=524288
echo fs.inotify.max_user_watches=524288 | sudo tee /etc/sysctl.d/90-inotify.conf   # keep it after a reboot
```

When dffy runs out of watches, it polls that repository once a second instead, and the status bar notes it.

## macOS

On macOS dffy watches with FSEvents, which has no per-user limit.
