# Benchmarks and comparison

These are dffy's times and memory next to other diff tools on the Linux kernel's `v6.0..v6.1` range: 13,168 files changed and 48MB of patch. Every value is a median. [Setup](#setup) has the machine, the versions and the exact commands.

## Interactive viewers

First screen is when the first changed line is on screen, in a 200×60 terminal. Settled is the last output before a second of silence.

### The v6.0..v6.1 range

| Viewer | First screen | Settled | Memory |
|---|---|---|---|
| dffy | 8.1ms | 560ms | 99MB |
| lumen | 12.5s | 12.5s | 676MB |
| hunk | 18.1s | 18.1s | 4.39GB |

### The working tree

Five files changed, in a clone that tracks 97,371 files.

| Viewer | First screen | Settled | Memory |
|---|---|---|---|
| dffy | 77ms | 171ms | 22MB |
| lumen | 1.11s | still drawing 5s later | 40MB |
| hunk | 733ms | 1.27s | 172MB |

### As a pager

The viewer reads `git diff v6.0 v6.1` on stdin. lumen isn't a pager.

| Viewer | First screen | Settled | Memory |
|---|---|---|---|
| dffy | 210ms | 227ms | 2.1MB |
| hunk | 15.2s | 15.2s | 4.19GB |

Both wait for git's first byte, which comes after git's rename detection.

## Printing the range

The pagers read what git writes for a terminal. Total is with output to `/dev/null`, first byte with output to a pipe.

| Tool | First byte | Total | Memory |
|---|---|---|---|
| git diff | 208ms | 4.20s | 126MB |
| dffy (pager) | 209ms | 4.40s | 3.1MB |
| dffy, no highlighting | 6.4ms | 778ms | 46.5MB |
| dffy | 7.2ms | 16.1s | 79.1MB |
| delta, no highlighting | 202ms | 8.58s | 21.6MB |
| delta | 191ms | 38.9s | 29.6MB |
| diff-so-fancy | 211ms | 14.8s | 33.4MB |
| difftastic (one run) | 245ms | 935s | 917MB |

dffy as a pager doesn't highlight code. dffy on the repository highlights every file it prints.

## More results

### The file list, with rename detection

| Tool | First byte | Total | Memory |
|---|---|---|---|
| git diff --name-status | 197ms | 211ms | 19.0MB |
| dffy --name-status | 2.4ms | 78.5ms | 19.3MB |

Both lists are identical: 12,914 entries, 254 of them renames.

### One large file, printed

`kernel/sched/fair.c`, 321KB, 283 lines added and 119 removed.

| Tool | First byte | Total | Memory |
|---|---|---|---|
| GNU diff | 5.7ms | 4.2ms | 1.7MB |
| git diff --no-index | 9.5ms | 7.9ms | 2.6MB |
| dffy | 52.5ms | 43.4ms | 13.5MB |
| delta | 16.2ms | 55.1ms | 3.7MB |
| diff-so-fancy | 31.3ms | 43.9ms | 4.5MB |
| dffy --syntax | 66.9ms | 76.4ms | 34.4MB |
| difftastic | 258ms | 264ms | 45.0MB |

### One large file in the viewers

| File | dffy | lumen | hunk |
|---|---|---|---|
| `kernel/sched/fair.c` | 21.0ms | 851ms | 427ms |
| `rtw8852c_table.c`, 1,076KB | 49.2ms | 7.13s | n/a, "File too large to render automatically." |

### Syntax-aware diffs of five large files

| File | dffy --syntax | difftastic |
|---|---|---|
| `kernel/sched/fair.c` | 66.7ms | 272ms |
| `kernel/exit.c` | 22.8ms | 66.3ms |
| `mm/mmap.c` | 32.8ms | 121ms |
| `mm/vmscan.c` | 42.3ms | 150ms |
| `rtw8852c_table.c` | 327ms | 233ms |

dffy gave a syntax diff for all five. difftastic fell back to a text diff for all five: four went over `DFT_PARSE_ERROR_LIMIT` and `rtw8852c_table.c` over `DFT_BYTE_LIMIT`.

## Setup

- **Date:** one run of `cargo xtask compare`, started on 2026-11-17 at 01:56 UTC, on a release build.
- **Machine:** a VM with 4 vCPUs of an AMD EPYC 9554P, 15.6GiB of RAM, Ubuntu 24.04.5 LTS, Linux 6.12.115, with nothing else running.
- **Versions:** dffy 0.2.0 (commit `126c8cf`, built with rustc 1.100.0), `delta` 0.20.1, `difftastic` 0.72.0, `diff-so-fancy` 1.4.14 on Perl 5.38.2, `hunk` 0.25.0, `lumen` 2.32.0, git 2.43.0, GNU diffutils 3.10, hyperfine 2.0.0.
- **Runs:** 10 per measurement after a warmup run, 3 for commands over about ten seconds, and one for `difftastic` on the whole range.
- **Memory:** the peak memory the program allocated itself. git's memory beside a pager, and pages of mapped files, aren't counted.
- **Environment:** only `PATH`, an empty `HOME` and XDG directories, and git with no global or system config. Each tool runs with its defaults, on a warm page cache.

### Method

The single-file rows compare the file at each tag, extracted to `old/` and `new/`. These are the commands, by table:

```sh
# Interactive viewers
dffy v6.0..v6.1                                   # the range
lumen diff v6.0..v6.1
hunk diff v6.0 v6.1
dffy; lumen diff; hunk diff                       # the working tree
git diff --no-ext-diff v6.0 v6.1 | dffy           # as a pager
git diff --no-ext-diff v6.0 v6.1 | hunk pager

# Printing the range
git diff --no-ext-diff --color=always v6.0 v6.1                                       # git diff
git diff --no-ext-diff --color=always v6.0 v6.1 | dffy --paging=never --color=always   # dffy (pager)
dffy v6.0..v6.1 --paging=never --color=always --no-highlight                          # dffy, no highlighting
dffy v6.0..v6.1 --paging=never --color=always                                         # dffy
git diff --no-ext-diff --color=always v6.0 v6.1 | delta --paging=never --syntax-theme=none
git diff --no-ext-diff --color=always v6.0 v6.1 | delta --paging=never
git diff --no-ext-diff --color=always v6.0 v6.1 | diff-so-fancy
DFT_COLOR=always GIT_EXTERNAL_DIFF=difft git diff v6.0 v6.1                           # difftastic

# The file list
git diff --no-ext-diff --name-status v6.0 v6.1
dffy --name-status --color=never v6.0..v6.1

# One large file, printed, with OLD=old/kernel/sched/fair.c NEW=new/kernel/sched/fair.c
diff -u $OLD $NEW
git diff --no-index --color=always $OLD $NEW
dffy --paging=never --color=always $OLD $NEW
delta --paging=never $OLD $NEW
git diff --no-index --color=always $OLD $NEW | diff-so-fancy
dffy --syntax --paging=never --color=always $OLD $NEW
DFT_COLOR=always difft $OLD $NEW

# One large file in the viewers, and the same for rtw8852c_table.c
dffy v6.0..v6.1 -- kernel/sched/fair.c
lumen diff v6.0..v6.1 --file kernel/sched/fair.c
hunk diff v6.0 v6.1 -- kernel/sched/fair.c

# Syntax-aware diffs
dffy --syntax --paging=never --color=never $OLD $NEW
DFT_COLOR=never difft $OLD $NEW
```

## Feature comparison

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

🟡 means partial support. All seven are open source. GNU diff is GPL-3.0-or-later and the rest are MIT.

### Sources

Checked on 2026-11-15 against the versions benchmarked. dffy's column is checked against this repository's code and docs.

#### hunk

- [README](https://github.com/modem-dev/hunk#readme) and [highlightRenderOptions.ts](https://github.com/modem-dev/hunk/blob/v0.25.0/packages/hunk/src/ui/diff/highlightRenderOptions.ts).
- Watch mode, and split and unified picked by width: [config reference](https://github.com/modem-dev/hunk/blob/main/website/src/content/docs/docs/reference/config.md).
- git's pager: [git pager and difftool](https://github.com/modem-dev/hunk/blob/main/website/src/content/docs/docs/workflows/git-pager-and-difftool.md).
- `git add -p` filter: [comparisons.ts](https://github.com/modem-dev/hunk/blob/main/website/src/data/comparisons.ts) says it "does not filter interactive staging".
- Compares files outside a repository: two files, not two folders ([files and patches](https://github.com/modem-dev/hunk/blob/main/website/src/content/docs/docs/workflows/files-and-patches.md)).
- Single native binary: built with `bun build --compile` ([build-bin.ts](https://github.com/modem-dev/hunk/blob/main/scripts/build/build-bin.ts)).
- Your own line comments: line notes are in its browser review, not the terminal viewer.
- GitHub pull request review: the README describes no pull request threads or posting.

#### lumen

- [README](https://github.com/jnsahaj/lumen#readme).
- Changed-word emphasis: [diff_algo.rs](https://github.com/jnsahaj/lumen/blob/main/src/command/diff/diff_algo.rs).
- Other VCSs: [src/vcs/jj.rs](https://github.com/jnsahaj/lumen/blob/main/src/vcs/jj.rs).
- git's pager: its `-` reads a commit id, not a diff ([main.rs](https://github.com/jnsahaj/lumen/blob/main/src/main.rs)).
- Split and unified, picked by width: side by side only.
- AI or agent annotations: agent-written notes aren't shown.

#### difftastic

- [README](https://github.com/Wilfred/difftastic#readme), [manual](https://difftastic.wilfred.me.uk/), [git](https://difftastic.wilfred.me.uk/git.html) and [usage](https://difftastic.wilfred.me.uk/usage.html).
- Split and unified, picked by width: no layout switch by width in [options.rs at 0.72.0](https://github.com/Wilfred/difftastic/blob/0.72.0/src/options.rs).
- Other VCSs: [Jujutsu](https://difftastic.wilfred.me.uk/jj.html) and [Mercurial](https://difftastic.wilfred.me.uk/mercurial.html).

#### delta

- [README](https://github.com/dandavison/delta#readme), [manual](https://dandavison.github.io/delta/), [usage](https://dandavison.github.io/delta/usage.html) and [configuration](https://dandavison.github.io/delta/configuration.html).
- [Navigation](https://dandavison.github.io/delta/navigation-keybindings-for-large-diffs.html) and [mouse scrolling](https://dandavison.github.io/delta/tips-and-tricks/mouse-scrolling.html) are inside `less`.
- Split and unified, picked by width: [side-by-side view at 0.20.1](https://github.com/dandavison/delta/blob/0.20.1/manual/src/side-by-side-view.md).
- [On main](https://github.com/dandavison/delta/blob/main/manual/src/side-by-side-view.md), the side-by-side view switches by width.

#### diff-so-fancy

- [README](https://github.com/so-fancy/diff-so-fancy#readme).
- Changed-word emphasis: between the common prefix and suffix ([DiffHighlight.pm](https://github.com/so-fancy/diff-so-fancy/blob/master/lib/DiffHighlight.pm)).
- Single native binary: a Perl script ([diff-so-fancy](https://github.com/so-fancy/diff-so-fancy/blob/master/diff-so-fancy)).

#### GNU diff

`diff --help` and `diff --version` of diffutils 3.10.

#### dffy

- [viewer.md](viewer.md), [git.md](git.md), [watch.md](watch.md), [usage.md](usage.md#comparing-files-and-folders), [themes.md](themes.md), [plugins.md](plugins.md), [config.md](config.md) and [comments.md](comments.md).
- GitHub pull request review: partial, because it needs the experimental plugin and the GitHub CLI.

## Running the benchmarks

Both the perf gate and the comparison need `DFFY_BENCH_REPO` set to a clone of the Linux kernel with tags `v6.0` and `v6.1`. A shallow clone is enough:

```sh
git clone --depth 1 --branch v6.1 https://github.com/torvalds/linux <dir>
git -C <dir> fetch --depth 1 origin tag v6.0
export DFFY_BENCH_REPO=<dir>
```

Every run saves its tables in `target/perf/runs/<time>/`. The tasks never change a tracked file.

### Checking a change for regressions

`task dffy:perf` measures the checkout, uncommitted changes included, against a baseline commit, `HEAD~1` unless you pass `--rev`. It fails when the checkout does more work, allocates more, is slower or uses more memory.

```sh
task dffy:perf:quick -- --rev main                # instruction and allocation counts (Linux), on every change
task dffy:perf -- --rev main --only frame,print   # timings too, of those groups
task dffy:perf:full -- --rev main                 # every group, with fresh layout bands, before a release
```

Both sides are built once for their sources: a set of their programs is kept in `target/perf/sets/` and found again by any run with the same files, toolchain and flags. The checkout's set is the baseline's once its changes are committed.

A run measures the groups its changes can affect, and prints which and why. A change to dffy's code runs `frame`, `pty`, `count`, `print`, `pager` and `comments`; one to dffy-core's or to the workspace's build files runs every group; one to a group's own program, such as `benches/frame.rs`, runs that group. Docs, `www/`, tests and plugins run nothing, and the run passes. A file the table doesn't place runs every group. `--only` names the groups instead, and `--full` runs all of them.

#### What fails

- **A timing or a peak memory** fails when the checkout was slower in enough rounds for a one-sided sign test to give p < 0.05, all 6 of `task dffy:perf`'s or 9 of `task dffy:perf:full`'s 10, and its median is more than 1% or the metric's layout band above the baseline's. Every metric gets the first 2 rounds; each round after runs only the metrics that can still fail, so the verdicts are those of every round. The 1% is Criterion's default noise threshold.
- **A building block's timing doesn't fail.** A whole action, what a user does and waits for, gates as above. A building block is one step of actions that are timed too, and its timing is reported under "building blocks". A block no action benchmark times gates as an action does. Counts gate in both.
- **An instruction count** fails when its median is more than 0.5% above the baseline's and every round of it above every round of the baseline's, which a count that holds still is when it grows and one with a helper process's background work in it must be.
- **An allocation count or size** of a divan benchmark fails when it's above the baseline's largest of a round, and by more than 2 allocations and 0.1%, or 128 bytes and 0.2%.
- `count_pass` fails on any file whose line count differs from its diff.

`dffy:perf:quick` measures one round of counts. A metric that fails it gets two more rounds on both sides and is judged on all three. A divan suite runs once, every benchmark's instructions counted as it runs; against a baseline whose benches don't count that way, both sides run each benchmark alone. A side's first round is kept with its set and reused while the machine, the clone and its uncommitted changes, and xtask are the same; the summary says which side's was, and when it was measured.

Layout bands hold only for the machine that measured them. dffy's own budgets are in [architecture.md](architecture.md#performance).

| Group | Runs |
|---|---|
| `frame` | the divan benchmarks in `crates/dffy/benches/frame.rs`: drawing, scrolling and searching in the viewer |
| `engine` | the divan benchmarks in `crates/dffy-core/benches/engine.rs`: line diffs, enumerating changes, and the rows of a file whole and with lines chosen |
| `pty` | dffy's first frame in a pseudo-terminal |
| `count` | the file tree's line counts over the range, checked against each file's diff |
| `paint` | the first and last change found in the range and the working tree |
| `print` | dffy printing the range, highlighted and not, one file, and the file list |
| `pager` | dffy reading the range's patch as a pager |
| `comments` | the viewer with 300 review threads, and with 2,000 ([below](#the-comments-group)) |

### The comments group

The `comments` group times `dffy --comments <file> v6.0..v6.1` with a review of 300 threads and with a large pull request's 2,000. The checkout's `dffy comments apply` writes both files from the range at the start of a run, with the first thread on `.clang-format`'s changed line.

It measures the first frame, the first thread's text on screen, the settled screen, and the median frame time of 16 presses of `m` and of page down.

A baseline from before `--comments` fails the run. Leave the group out with `--only`, or pass `--allow-missing-baseline` to run it on the checkout alone.

### Comparing with other tools

```sh
task dffy:bench:compare
cargo xtask report target/perf/runs/<time>
```

`task dffy:bench:compare` needs git, GNU diff and hyperfine. Each other tool is found on `PATH` or through `DELTA`, `DIFFT`, `DIFF_SO_FANCY`, `HUNK` or `LUMEN`, and skipped if it's missing.

dffy's rows are measured on every run. Another tool's row is measured once and reused while its command, the versions of the programs in it, the machine, the clone and the runs are the same; the report lists the reused rows with the date they were measured. `task dffy:bench:compare -- --fresh` measures every row again, which takes about an hour. To update this page, run it with `--fresh` on a quiet machine and copy the medians from the report.
