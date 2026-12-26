# The viewer

The viewer is dffy's full-screen view of a diff: a file tree on the left and one file's diff on the right. `dffy` opens it whenever its output is a terminal. When the output is piped, dffy prints instead ([usage.md](usage.md#viewer-or-printed-output)).

```sh
dffy              # everything you haven't committed
dffy main..       # main against HEAD
dffy pr 123       # a code host's review, with a review plugin
```

Plain `dffy` shows everything you haven't committed: staged, unstaged and untracked ([git.md](git.md#staged-unstaged-and-untracked)). [usage.md](usage.md#what-to-compare) has every way to pick what to compare.

Nearly every action has a key that needs no ctrl or symbol, so the viewer works from a phone keyboard too. Press `space` for the command panel and `?` for every key in effect, your remaps included. [keys.md](keys.md) lists every action with its default keys and how to rebind them. The status bar names the keys to start from.

The first run shows a one-time tip. To turn it off, set `tips = false`.

## Reading a diff

These keys change what the diff shows:

| Key | Does |
|---|---|
| `s` | Cycles the layout: split, unified, auto. In file view, flips the version read |
| `W` | Wraps long lines |
| `x` | Opens the first fold on screen, whose row says so ([skimming](#skimming)). With none, shows 20 more lines of the highlighted `⋯ N unchanged lines` gap. In file view, opens a change in place, or closes it |
| `X` | Shows every file whole, or changes only |
| `l` | Turns [file view](#file-view) on or off |
| `d` | Turns the syntax diff on or off |
| `3` | Shows less of it, for [skimming](#skimming) |
| `r` | Switches a file with a renderer plugin to its rendered view (experimental, [plugins.md](plugins.md)) |

The top edge names the file and the definitions around the top line on screen, such as `impl Error › fn fatal`. The bottom edge is the status bar; `status-bar = top` moves it to the top. Colors come from the theme, which you pick in the command panel's Theme row ([themes.md](themes.md)).

With watch mode (`--watch` or `w`), the view refreshes as files, the index or refs change ([watch.md](watch.md)).

### Skimming

`3` goes through how much of the code shows:

| Level | What folds |
|---|---|
| Everything | Nothing |
| No tests | Tests. A test in a file of code folds to a row, and a file of tests folds whole |
| Declarations | The bodies of new functions too. Their signatures and comments stay |

Edits to a function that was there always show, and so does a new body of under five lines. Where a language's grammar doesn't tell a function's body apart, the function shows whole.

A row says what's folded, such as `── 59 lines · x shows them ──` or `── 24 test lines ──`. A click opens it, and again folds it. `x` does the same to the first one on screen, whose row has the key. `n` goes past such a row, except the one that stands for a whole file.

The status bar names the level unless it's everything. dffy remembers the level, and `shows` sets it in the [config](config.md). A piped diff shows everything, since it has only its hunks.

With a [part of a walkthrough](#a-walkthrough) open, the part says which lines show, its tests among them. `3` folds the bodies of new functions in it, but not the lines the part names one by one.

### Where a file opens

The first time you visit a file, the view starts three rows above its first change. On later visits it's where you left it, and watch mode's refreshes never move it.

### File view

`l` shows each file whole at one version, the newer one first. `s` flips to the other version. `file-view = true` starts in it.

Changed lines carry a bar, `┃`, in the gutter: green for added, blue for modified, red for removed. The other version's lines are hidden. Lines removed or added outright collapse into a rule such as `── 2 lines removed · x shows them ──`.

| Key | Does |
|---|---|
| `x` | Opens a change in place, or closes it: the one last tapped, else the first on screen |
| `n` / `N` | Next / previous change or rule |
| `s` | Flips the version, closing opened changes |

In file view:

- Search, comments, suggestions and copies use the version you're reading. Matches in hidden lines are counted but skipped.
- `A`, `U` and `D` with nothing selected act on the whole hunk. To stage selected lines, open the change with `x` first.
- An added or deleted file shows the version it exists in.
- With a [part of a walkthrough](#a-walkthrough) open, it starts at the part's first change in the file, and the bars of changes in other parts are dim.
- A piped diff has no file view, since it holds only hunks.

### Modified lines

A removed line and the added line it was edited into show as one modified change. Both lines are in the theme's blue, and only the edited words are red on the old line and green on the new. Lines wholly removed or added stay red and green.

To draw edited lines red and green like the rest, set `modified-lines = added-removed`, or press `%` in the command panel.

## Navigating

| Key | Moves |
|---|---|
| `j` `k` | A line. `ctrl+d` and `ctrl+u` move half a screen |
| `g` `G` | To the top or bottom of the file |
| `n` `N` | To the next or previous change, on into the next or previous file |
| `f` `F` | To the next or previous file |
| `m` `M` | To the next or previous comment thread |
| `o` | To a file found by name ([Opening files](#opening-files)) |
| `K` | To where a name is defined, in a peek under the line ([Go to definition](#go-to-definition)) |
| `backspace` `\` | Back to where the last jump left, or forward again ([Jumping back](#jumping-back)) |
| `tab` | The keys, between the left panel and the diff |
| `esc` | One step back: closes a panel, ends a search or filter, cancels a selection, leaves a thread or the left panel |

`t` shows or hides the left panel. `e` opens `$VISUAL` or `$EDITOR` at the line last tapped, else at the top line. `q` quits.

### Jumping back

A jump opens a file from somewhere else: a definition from a peek, a file from the picker or the tree, or a control API request that shows a file. `n`, `f`, `g`, threads and search are moves, not jumps.

Each jump keeps the place it leaves. Press `backspace` to go back there, with the same line at the top, and `\` to go forward again. The last 100 places are kept. A place whose file isn't shown any more is skipped.

### Go to definition

`K` lists the names on the line last tapped, else on the top line of code. Type to narrow the list, and press `enter` to peek at the name you picked. A ctrl+click or an alt+click on a name peeks at it at once.

It works in the version of the diff the line is in, old or new, in files of these languages: Bash, C, C++, C#, Elixir, Go, Java, JavaScript (with JSX), Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift, TypeScript (with TSX) and Zig.

The peek hangs under the line. It lists the name's definitions, nearest first, then the lines using it. `j` and `k` go through them, `enter` opens one at its line, `s` shows the definitions in the diff's other version, and `esc` closes the peek.

Go to definition needs git's versions of the files and the disk cache, so a piped diff, two paths compared outside git and `cache = false` turn it off.

## Search

`/` searches where the keys are. In the diff, it searches the diff's text across files and the comments shown in it. It's case-insensitive unless the search has a capital letter.

Press `enter` to go to the first match. Then `n` and `N` go between matches instead of between changes, and `esc` ends the search.

In the tree, `/` filters the tree fuzzily.

## Selection and copy

Drag over code to select it. It's copied when you let go, and `y` copies it again. A double click selects a word, a triple click the line, and a drag over line numbers whole lines. A drag over a comment copies the Markdown its text was drawn from.

From the keyboard, `v` starts a selection at the top line and `j`/`k` extend it. `s` picks the side of a split, and `y` copies. `Y` copies the file's path.

Copies hold the code only, unless `copy-decorations = true`.

Copies go through the terminal (OSC 52), so they work over SSH. Under tmux that needs `set -g set-clipboard on`, which `dffy doctor` checks. If your terminal blocks copies, see [troubleshooting.md](troubleshooting.md#copying-clipboard-and-osc-52).

To use the terminal's own selection while dffy has the mouse, hold `shift` while dragging, or press `space` then `$` to hand the mouse back.

## Comments

Review comments live in a comments file in the git directory ([comments.md](comments.md)). The viewer shows the current branch's threads and those on no branch. A piped diff has no comments.

| Key | Does |
|---|---|
| `c` | Comments on the selected lines, or the line `v` would start on |
| `C` | Comments on the whole file |
| `S` | Suggests a change: the box holds the lines, for you to edit into what they should be |
| `m` `M` | Goes to the next or previous thread |
| `z` `Z` | Folds the focused thread, or every thread |
| `i` | Lists every thread by file in the left panel ([The comments panel](#the-comments-panel)) |

In the text box every key types but `enter`, which saves. `alt+enter` or `ctrl+j` starts a new line. `ctrl+g` continues in `$VISUAL` or `$EDITOR`, and `E` does the same without ctrl.

`esc` keeps the text, so leaving the box never loses it. A new comment kept this way stays focused, and `d` `d` deletes it. `ctrl+c` saves the text and quits.

A thread you go to with `m`, `M` or a tap is focused. These keys act on it, or on the thread selected in the comments panel:

| Key | Does |
|---|---|
| `r` | Replies |
| `e` | Edits your last draft in it |
| `x` | Resolves the thread, or reopens it |
| `d` `d` | Deletes your last draft in it. When that's its first comment, the whole thread goes |
| `o` | Opens it on its host, when it's posted |
| `a` | [Asks an agent](#asking-an-agent) about it |
| `s` | [Applies its suggestion](#applying-a-suggestion), or takes it back |
| `f` | Hands it to [your agent to fix](#fixing-with-an-agent) |
| `y` | Copies it as a prompt for a coding agent |
| `A` | Makes its comments that aren't posted yours, as drafts that `P` posts |
| `V` | Moves it to the current branch, when it's on another |

When the lines of a comment changed since it was written, as after a fix, it sits under what's there now. Its heading says so, as `lines 8–9 changed since then`, or `removed since then`, and the box starts with the code it was written on. A comment whose lines aren't found sits under the file's last row, with that code too ([how lines are found](comments.md#anchors)). dffy watches the comments file and shows changes from other programs as they're written.

To delete every resolved thread shown, press `space` then `-`. It asks first.

## Working with an agent

dffy can hand a thread to a coding agent in three ways:

- [Ask it a question](#asking-an-agent).
- [Have it fix](#fixing-with-an-agent) what the thread asks.
- [Send it to an agent session](#sending-to-a-running-session) you already have open.

Asking and starting a new agent go through the agent plugin, `dffy-agent`, which comes with dffy ([plugins.md](plugins.md#agent-plugins)). Without the plugin, `a` and `f` say so. The `agent` setting picks which agent.

`ctrl+x` stops the agent at work: on a thread, its ask; else a run that reads the change; else every ask running. While you wait for a session's [walkthrough](#a-walkthrough), it stops the wait. Quitting stops them too.

### Asking an agent

Experimental. `a` on a focused thread opens a reply for your question. Then:

- `enter` saves it as your reply, kept [private](comments.md#drafts), and asks with the whole thread.
- `enter` on the empty box asks about the thread as it is.
- `esc` keeps your question without asking.

Elsewhere, `a` opens the text box for a question on the selected lines, which becomes a new thread.

The plugin asks Claude Code, Codex, Pi or a command of yours. It runs the agent read-only, and neither it nor dffy edits a file. The answer comes as the agent's reply in the thread, with a suggestion when the agent proposes a change.

A comment you write in the viewer that starts with `@<name>`, as `@codex is this safe?`, asks that agent. Comments that come any other way never ask: imported from a host, or added by `dffy comments apply`, the control API or MCP.

A question or a mention stays private, so `P` leaves it out until `A` on its thread makes it a draft.

### Applying a suggestion

`s` on a focused thread puts a suggestion of the thread in place of the lines it's on, in the working tree. It takes the suggestion of the comment last clicked, when that has one. Otherwise it takes the thread's last comment with one, whoever wrote it.

It writes the file on disk, never the index or a commit. The result is an unstaged change, which `D` discards. The thread stays open, and resolving it is yours.

It writes nothing, and says why, when the lines changed since the suggestion was written, or when the file's new side is neither the working tree nor HEAD's version, as on `dffy v1..v2`. On someone else's review it works only once the review is checked out.

To take a suggestion back, press `s` on it again. The lines it replaced go back in place of the suggested ones. A suggestion that deleted its lines can't be taken back this way, and `D` brings them back.

MCP's `apply_suggestion` applies through the viewer too ([mcp.md](mcp.md#apply_suggestion)), but never takes one back.

### Fixing with an agent

`f` on a focused thread hands it to your own coding agent. On selected lines, press `space` then `&`, and write what should change there first.

If a session of your agent listens in this working tree, it gets the thread ([Sending to a running session](#sending-to-a-running-session)).

Otherwise dffy starts the agent interactively, as you'd start it, with none of its own flags, so it asks before it edits as it always does. It starts on one line that points at the thread, never the thread's text. It can start Claude Code, Codex, Pi or Amp, whichever are on `PATH`.

The agent starts in a new tab of your terminal, as `open_terminal` opens one, or else here, with the viewer suspended until it exits.

Its edits are unstaged changes like yours, which `A`, `U` and `D` keep or undo per hunk. On someone else's review, fixing works only once the review is checked out.

To hand over every open thread of yours at once, press `h`. Yours are the open threads you started or replied in. It asks first, and `enter` sends. Afterwards, `'` shows the agent's turn ([Checkpoints](#checkpoints)).

### Sending to a running session

A coding agent's session can listen for threads with `dffy comments listen` ([comments.md](comments.md#listening-dffy-comments-listen)), as every Claude Code session does with dffy's plugin ([agents.md](agents.md#claude-code)).

While one listens in the viewer's working tree, `f` and `h` send to it, and dffy starts a new agent only when none listens. The session works in its own terminal, under its own permissions, and the agent plugin isn't needed.

You can see where threads go before you press the key: the command panel and the menu say `Send to claude` in place of `Fix with agent`.

If several sessions listen, the threads go to:

- The one you picked before.
- Else the only one that edited files.
- Else the one you pick from a list.

Only sessions in the viewer's own working tree count, since one in another worktree would change the wrong files.

## Understanding a large change

Find out what a change is before you read its lines. A [walkthrough](#a-walkthrough) explains it in plain words and splits it into parts, which you read one at a time with the rest folded away.

[The overview](#the-overview) opens on that. It also says what there's to decide before the change can go in, and what dffy is sure of: tests removed, a new host the code talks to, whether CI passes. [The outline](#the-outline) lists each function and type the change adds, changes or removes, with what uses it.

### The overview

`:` shows the change as a whole, for you to decide whether it can go in. Press `:` again for [the outline](#the-outline), and again for the files.

Under `WHAT'S THIS` is what the change is, and whose words those are: a [walkthrough's](#a-walkthrough), or an agent's that [read the change](#decisions-by-an-agent), or else its authors', from the review's title and description or the commits' messages. When nobody described the change, it says so. The row under it has the key that gets the change explained, and `enter` there does the same.

While an agent is at it, `IN PARTS` stands there instead. It says what's still to come, for how long the agent has been at it, about how long such a run takes, and the key that stops it:

```
IN PARTS  decisions, then parts · 48s of about 4m   x  stops it
```

What the change is comes first, the decisions as they're found, and the parts at the end. The row stays selected, and the first part is once it's in, unless you moved on meanwhile. Elsewhere in the viewer the status bar says that an agent reads, and when it's done.

A run you stop, or quit, keeps what it said. The page then says `stopped before the parts were written`, with the key that reads the change again.

At the top is whether it can go in, in a word:

| It says | When |
|---|---|
| `NOT READ YET` | No agent read the change, whether its comments are resolved or not. `R` has one read it |
| `NOT REVIEWED YET` | It has a walkthrough, but no agent said what there's to decide. `R` has one do that |
| `READING` | [An agent reads it](#decisions-by-an-agent) |
| `HOLD` | Something is left to decide. A question you asked the author on a decision doesn't hold it while it waits, but it isn't `READY` then |
| `FAILING` | A check of the review's CI fails |
| `READY` | All of the conditions below hold |
| `YOUR CALL` | Nothing is left to decide, but dffy can't say it's ready, such as when no CI ran on it, or when [a comment you posted isn't resolved](#your-open-comments) |
| `OUT OF DATE` | The review has newer commits on its host than the code shown. `p` updates it |

`READY` needs all of these:

- An agent had in its prompt or opened every file but docs, lock files and binary ones.
- Nothing is left to decide, to fix or to be answered.
- What your agent says it fixed was read again since: by `R` for a decision, by `C` for something you asked for.
- [Every comment you posted is resolved](#your-open-comments).
- All of the review's comments were fetched, and the review plugin hasn't said since that the review changed. `p` fetches them again, and dffy does by itself when the change comes after you posted.
- No problem that's `wrong` or `unsafe` is open, and nothing you asked for is missing. [Other problems](#checking-a-change) don't hold it.
- The review's CI passes.
- Its host doesn't say it can't be merged, unless all it waits for is your approval.

Before an agent reads the change, the list has what dffy finds itself, in four groups:

- `SURE`, such as a table dropped or a dependency added.
- `NEW POWERS`, such as a host the code talks to or a program it runs.
- `WORTH A LOOK`, such as tests that look removed.
- `NOT KNOWN`.

Each fact comes from what the files say, their syntax and the rules of the languages and tools they're for, never from a word in a name.

`tab` turns the page to the details:

- What the change is.
- [What you asked your coding agent for](asked.md). The first time prompts show in a repository, a line says how they're kept.
- The files to look at yourself.
- What could break.
- The size.
- A map of the parts that change. `y` copies the [walkthrough](#a-walkthrough) as Markdown for a pull request's description, or without one the map.

`j` and `k` go through the list, and `n` and `N` through the places of the fact or decision selected, or on a part to the next one and the one before. `enter` opens the code of what's selected in the diff, where `esc` goes back to the overview. `R` has an agent read the change. [keys.md](keys.md#on-the-overview) has the rest of the overview's keys. A piped diff has no overview and no outline.

### Where a review stands

After you posted a review, the overview says what came of it:

```
SINCE YOUR LAST REVIEW
3 commits · 84 lines to read

CODE YOU MARKED READ
changed since in 2 files

YOUR 9 COMMENTS         open comments: 9 → 3
6 resolved
1 code changed, check it
1 replied, code unchanged
1 no answer

OTHERS' COMMENTS
1 open
```

Each row is a count of what git, the comments and your marks say. No agent is asked. `n` and `N` go through the comments of a row, with their code beside it, and `enter` opens the one shown. On the commits it shows [what changed since your last review](#reviews), and on the files you marked read, those alone. In plain `dffy`, on your own changes, none of this shows.

**`SINCE YOUR LAST REVIEW`** counts what's between the commit you last reviewed and the review's head. That commit is the one the review plugin keeps: with GitHub, the head of what you last posted from dffy, a pending review too, or without any, of your last review there.

- Lines added and removed are to read, but for those in generated files and lock files, and those only reformatted. The row says how many those are. Moved lines are to read, since their order can matter, and the row says how many of the lines they are. Vendored code is to read, since somebody may have edited the copy. Code in a language dffy has no grammar for, or in a file over 256KB, counts whole.
- Over 1,000 files, it says how many files there are and no lines.
- `commits rewritten` stands in place of their number after a rebase or an amend.
- `the base's changes included` says that the review is from another commit of its base since, as after a rebase or a merge. What changed between those is in the count too.
- `files without lines to count` are binary or too large to diff.
- A last reviewed commit that isn't in the clone is said to be missing.

**`CODE YOU MARKED READ`** counts the files with code that isn't as it was when you [marked it read](#marking-what-you-read), whenever that was.

**`YOUR … COMMENTS`** has each comment you started a thread with on a file once:

| It says | When |
|---|---|
| `resolved` | The thread is resolved |
| `code changed, check it` | Its lines aren't what they were when you wrote it, whether anyone replied or not |
| `not found in the code, check it` | dffy doesn't find its lines, or finds them more than once, so it can't say whether they changed |
| `replied, code unchanged` | Somebody else wrote last, and its lines are as they were |
| `replied, no lines to compare` | Somebody else wrote last, on a whole file or on lines the host couldn't give |
| `no answer` | Nobody wrote after you |
| `on code not shown here` | Its file isn't in the diff shown, or it's on removed code while you see only what's new since your last review |
| `not looked up yet` | Its lines are still being found, which dffy does for every file with comments, on screen or not |

A comment on a [decision](#decisions-by-an-agent) or a [problem](#checking-a-change) that keeps the change from being `READY` is listed there and not here. Drafts, and comments of a review you didn't submit yet, aren't counted.

`open comments: 9 → 3` is how many of yours were open right after each time you posted from dffy, the last three that differ, and now, those listed with a decision too. The counts are kept in the repository's git directory, in `dffy/rounds.json`, for the last 20 reviews you posted on.

#### Your open comments

While a comment of yours isn't resolved, the change is `YOUR CALL` and not `READY`, and the page says how many there are. A reply or a change to the code doesn't settle one, since neither says that what you asked for was done. You can still approve. No comment makes it `HOLD`, and those of others don't count.

A piece of a change that's read in pieces counts the comments on its own files. While one of yours outside it isn't resolved, it's `YOUR CALL` too.

### A walkthrough

A [walkthrough](walkthrough.md) explains the change in parts, to read in order. Two keys on the overview get one ([walkthrough.md](walkthrough.md#getting-one)):

| Key | Does |
|---|---|
| `` ` `` | Asks the session that made the change to explain it. In the diff too |
| `R` | Has an agent that didn't make it read the change, explain it, and list [what to decide](#decisions-by-an-agent) |

With one, the overview lists its parts before anything there is to decide. Beside the list is the part selected: what it says, its diagram, and how much it's about. On a narrow screen that's under the list. On one that's short too, `l` shows it in the list's place.

| Key | Does |
|---|---|
| `enter` | Opens the part in the diff, with everything else folded away |
| `v` | Marks the part read, or takes the mark back |
| `n` `N` | In the diff, `n` goes on to the part's next changed lines you haven't seen, and `N` back through where you were, up to the part's words. At its end, `n` again goes on to the next part |
| `esc` | In the diff, goes back to the overview, on the part that's open |
| `l` | Goes into the part's diagram, where the arrow keys move and `enter` opens the change a box is of. Below it is what there's to decide in the part |

In the diff, what the walkthrough says of a part is at the top of its first file. A row such as `── 44 other changed lines · x shows them ──` is what's folded: a click or `x` opens it, and again folds it. Going to a comment thread in a file that the part has nothing of shows the whole diff again, and says so.

`NOT COVERED` counts the files with changes in no part, code first, and opens like a part. dffy works it out, line by line. Until every file is read it says how far it is. Where only imports and blank lines are left, it's `COVERED`, `everything but imports in 3 files`.

The outline lists the parts in the files' place, and `` ` `` there goes between the parts and the files. A part opens like a folder:

| Key | Does |
|---|---|
| `enter`, `l` or a click on a part | Opens it to its changes, and folds every other change away in the diff, which shows what the walkthrough says of it. Again folds the row, and the diff stays |
| A click on `▶` or `▼` | Opens or folds that row, and neither the selection nor the diff moves |
| `j` `k` | Go through its changes, each showing in the diff. Back on the part's row, the diff shows what's said of it |
| `enter`, `l` or a click on a change | Goes into the diff at it |
| `enter` on `unchanged` code | Shows those lines whole. `esc` goes back to the part |
| A right click on a row | Opens the menu for that row, and nothing else moves |
| `v` | Marks the part or the change selected read, or takes the mark back. From a part it goes on to the next one that isn't read |
| `esc` in the panel | Goes to the diff, the other changes still folded |
| `esc` in the diff | Shows the whole diff again |

#### Marking what you read

Read a whole walkthrough with `n` alone. Each press shows changed lines you haven't seen since the part opened, about a screen of them, with the last two rows kept at the top where a change goes on. Lines you scrolled over count as seen, and what you passed over comes before the end. The status bar says which change that is and how far into it, as `1/3 · 40%`.

Once all of the part's lines were on screen, `n` stays, and the status bar says what's next:

```
that's all of it · n again marks it read and opens 3 Turning plugins off
```

When you [skim](#skimming) the part, that says how much stayed folded too, as `6 bodies folded`. The mark is the same.

Press `n` again to do that. Any other key forgets it, and holding `n` down stops there. After the last part it goes back to the overview.

Nothing is marked by only being shown. Once you mark something, the list says how many parts are left, as `IN 6 PARTS  3 left`. What you read has a `✓` in place of its number and is dimmed. `NOT COVERED` isn't one of the parts, and has a `✓` of its own.

After an edit, a part with other code than you read isn't read any more. It says so, as `1 changed since you read it`, and opens on the line that changed. With nothing marked yet, the list says when the code is newer than the words, as `some changed since claude wrote this`, and each part says how much of it is.

When all parts are read and `NOT COVERED` isn't, the list says `all 6 read · not covered left`. When nothing is left, it says `all read`, and beside it what's still open, such as `not reviewed yet`: marks never count towards `READY`. The part you read last stays selected, and `enter` opens it again.

The same marks are on files in [the tree](#the-file-tree) and on the files to look at. A file is viewed once every change in it is read. For a change that's read in pieces, the list says how many of each piece's files you read. [walkthrough.md](walkthrough.md#what-you-read) has how long a mark lasts.

### Decisions by an agent

Experimental. `R` on the overview has a coding agent read the whole change and say what a person must decide before it goes in, at most seven things. It writes a [walkthrough](#a-walkthrough) too, unless the change has one that your agent gave. It goes through the agent plugin, as [asking an agent](#asking-an-agent) does. The `agent` setting picks the agent, which runs read-only.

A run costs what the agent charges and sends it your code, so it asks first and says what leaves your machine. The change is read twice, by agents that know nothing of each other, so a run costs about twice what one read would.

With the code go ([what it's sent](plugins.md#summing-up-a-change)):

- What the review's CI says.
- What you asked for.
- The project's `AGENTS.md` or `CLAUDE.md`.

Files a tool keeps credentials in, such as `.npmrc` or an SSH key, aren't in the copy the agent reads. Where the agent reads your working tree, it's asked not to open them. Be careful: that doesn't stop it ([what stays possible](plugins.md#the-agents-and-their-recipes)).

To use a model that's faster or costs less, set `agent-model` or `agent-effort` in the [config](config.md).

Decisions show as the agent finds them. Select one to see, in this order:

- What happens, and what's at stake.
- Whether the agent found it in both of its readings or in one, and whether its code changed since.
- What goes wrong if it goes in as it is. `with no way back` means that the harm can't be reversed once the change is out, such as deleted data or money spent. You can still change what you decided. The list marks such a decision with `!`.
- `WHERE IT SHOWS`: the code, with a sentence on what each place does. `n` and `N` go through the places. It's the code the agent read. When that changed since, dffy says `Its code changed since` and shows what's there now. Where the lines were removed or can't be found it says that instead, and shows no code.

You decide each one:

| Key | Does |
|---|---|
| `a` | Accepts it |
| `f` | Makes it a fix: a thread on its code, kept local. `enter` at once has it fixed as the decision says, or type what you want your agent to do first. Fixes go to your agent once you're done here, or when `S` sends them |
| `c` | On a review, drafts your question to the author, which posts with your review. On your own work, or a review that's yours as its plugin says, keeps a comment. Once you commented, it adds another to the same thread |
| `A` | Asks your agent about it, in a thread on its code. It answers there and edits nothing. The start of the answer shows with the decision, with the key that opens the thread |
| `u` | Undoes what you decided about it. Of several comments, it takes back the last. A comment from before a fix stays when the fix is taken back |

What you decided has a mark:

| Mark | Means |
|---|---|
| `○` | It waits for you to send or post it |
| `●` | It's sent, and your agent didn't answer yet or its reply doesn't start as below. `a` accepts it as it is |
| `✓` | It's settled: `accepted`, or as your agent answered, `fixed, with a test` or `fixed`. A problem is settled by `not so` too |
| `?` | Your agent changed nothing, and it's left for you: it `couldn't tell`, or it says `not so` of a decision or of something you asked for. It isn't dimmed as what's settled is. `a` accepts it as it is |

dffy tells what came of a fix by how your agent's reply in its thread starts, whether it's for a decision, something you asked for or a problem. It asks your agent to start it with one of those. The code that the fix changes doesn't open a decision again. A decision, or something you asked for, is open again when an agent reads or checks the change after a reply, however that starts, and raises it again. Once `R` reads its code again and doesn't raise it, a decision you accepted isn't listed any more, and one that was fixed stays with its mark.

With no decision selected, as at the top of the page, `f` has all that's left fixed. It asks once, as `have claude fix all 5? enter sends · esc: no`, and they go to your agent together, with the fixes that wait. What you accepted, commented on or asked about stays as it is. `u` right after takes back the ones that weren't handed over yet. On a review that isn't checked out, `f` says why it can't.

On a page with [a walkthrough](#a-walkthrough), a part with something to decide in its changes says so after its title, as `1 to decide, 2 problems`, or as `3 issues` where there's less room, until you settle them. `NOT COVERED` does too. A decision that's about two parts is counted in both. Select the part to see its decisions beside the list. `l` goes to them, and so does a click. With a decision selected, its part is marked with `▹`.

When nothing is left, `enter` at the top of the page does what's next: it sends what's to fix to [a session that listens or your agent](#sending-to-a-running-session), posts your questions, or opens the dialog that posts a review.

`x` stops a run and keeps what it found until then. Leaving the page lets it go on. Quitting stops it too, so dffy asks for a second `q`.

The answers for the last 20 diffs are kept in the repository's git directory (`dffy/summaries.json`), and what you decided beside them (`dffy/decided.json`).

### Checking a change

Experimental. `R` says what a person must decide. `C` on the overview has an agent look for problems instead, and opens a list of what to look for:

| Check | Looks for |
|---|---|
| `everything` | All of the below |
| `wrong` | Whether it does what was asked, in every case that can happen |
| `unsafe` | What someone can reach, change or lose that they shouldn't |
| `slow` | Work that grows with the data, or a wait that needn't be there |
| `untested` | What could break with no test noticing |
| `simpler` | What can go |

Under them are your own, from `review-with` in the [config](config.md): a skill, a command or a sentence, sent to your agent as it is. `something else…` takes one for this once, and `tab` there keeps it. One named `everything`, or as one of the checks, is used in its place.

| Key | Does |
|---|---|
| `enter` | Has the agent read the change, with what you asked for, and report. It's read-only, and works on a review that isn't checked out |
| `s` | Hands the check to a session that listens, or your agent in a new tab, which can run things. The change has to be checked out |
| `p` | With a part of the [walkthrough](#a-walkthrough) selected, checks only that part, or all of the change again |
| `esc` | Sends nothing |

While you type one, `s` and `p` are `ctrl+s` and `ctrl+p`. Under the list is what `enter` would check, for what, and how long that took last time. After a check, the same one again reads only the files that changed since, or that it didn't read, as when an agent that was to read some of them failed. The page says how many of each there are. Docs, lock files, binary files and files that may hold credentials aren't given to the agent: the page says how many of them were left out.

While it runs, the page says who checks what, and `x` stops it. Then each problem is in the list under `PROBLEMS`, as a [comment thread](comments.md) on its lines, with who found it and how they know: they `ran it`, `traced it` through the code, or only `suspected` it. Problems are for you to settle as [decisions](#decisions-by-an-agent) are: `a` accepts one, `f` has it fixed, `c` notes something in its thread, and `f` with nothing selected has all of them fixed with the decisions.

An agent that's to fix one makes it happen first, with a failing test where there are tests, and changes nothing when it can't. Its reply says which, and so does the list. `prove-fixes = false` asks for the fix alone.

When dffy knows what the change was asked to do, the agent says what of it is done, under `YOU ASKED FOR`:

| Mark | Means |
|---|---|
| `✗ not found` | Nothing in the change does it |
| `~ in part` | Some of it is missing, and it says what |
| `+ not asked` | Something large that nobody asked for |
| `✓` | It's done |

A check of one part, or of a piece of a larger change, doesn't say this. It's from [your prompts](asked.md) and what the session that wrote the walkthrough says you asked. Without either it's held to what its description or its commits say, under `IT SET OUT TO`.

Once every file is read, dffy suggests a check by what it's sure of, such as `new host it talks to, no test calls some of it · check: unsafe`. The list opens on that one. `a` on the row turns it down until there's another reason. No agent is asked for this.

Other reviewers can put what they found here too: [findings.md](findings.md).

### The outline

The outline turns the tree into the functions, types and other definitions the change adds, changes or removes. Press `:` in the overview, or `1` from anywhere, to show it. The code comes first, then three folded groups: `Tests`, `Docs` and `Other files`.

Each code file counts the definitions it changes in place of its lines: `A2  M1  D1` is two new, one changed and one removed. `l` or `enter` opens a file to what it changes.

Each row starts with a mark:

| Mark | Means |
|---|---|
| `A` | New |
| `D` | Removed |
| `M` | Its declaration changed |
| `b` | Only its body changed |
| `m` | Changed, where the language doesn't tell a body apart |
| `»` | Moved |

A row also says how much of the changed code uses the definition, as in `A early_flags ← 2 uses: main, Config::load`. A use is told by its language's rules, as [go to definition](#go-to-definition) reads them, and else matched by name and marked with `?`.

Moving onto a row shows it in the diff, and `K` lists the lines using it in the whole repository.

## Staging

On uncommitted changes, you can stage, unstage and discard lines from the viewer, as `git add -p`, `git reset -p` and `git checkout -p` do.

| Key | Does |
|---|---|
| `A` | Stages |
| `U` | Unstages |
| `D` | Discards, after asking |

They act on the selection's lines. With nothing selected, they act on the hunk of the line last tapped, else the first hunk on screen. In a split, `s` while selecting picks the side.

Each changes only the lines you picked, also where the file has others that read the same. `U` takes back what `A` staged, and a second press of the same key finds nothing left to do.

dffy remembers which lines it staged until you quit. Of what git or another dffy staged it has only the text, where a `}` or a blank line may be one or another. When that makes a difference to the lines you picked, `D` does nothing and says so. `A` and `U` take what's likeliest and say it, as `staged 12 lines, as best as can be told · U takes them back`: the other key right after puts what's staged back exactly as it was. Lines edited since they were staged go only with the whole change around them.

With a [part of a walkthrough](#a-walkthrough) open, they take the part's lines of the hunk and leave the rest. Where lines replaced others and the part has any of them, they take all of those, so nothing goes in without what it replaced going out.

None of the three takes a line you can't see. When some are folded, by [skimming](#skimming) or as they're in no part that's open, the first press unfolds them and says so, as `13 more lines go with this, shown now · A again stages all 24`. Press the key again to go on. A selection ends at folded lines, so it has none.

Be careful with `D`. It asks first, and `y` discards the lines' unstaged changes. Discarding an untracked file deletes it, with what's in other parts, which shows first. A discard never takes working-tree lines edited after the diff was shown, and `y` takes just what the question said: when the file or what's staged of it changed in between, it does nothing.

`D` also leaves a file alone when git wouldn't write it back as it is on disk, as with a filter that strips a notebook's output, or line endings that are mixed. Edit such a file directly.

Renamed, binary and conflicted files, a file whose mode or type changed, symbolic links and submodules can't be staged by line. Use `git add -p` or `git add` for those. `git apply` writes the index, so git must be on `PATH`.

## Merge conflicts

A file a merge, rebase or cherry-pick stopped on shows as its working-tree file against `HEAD`, with the conflict markers highlighted. You resolve each conflict in the viewer. [git.md](git.md#merge-conflicts) has how the conflicts are read and the file written.

While the file at the cursor has conflicts to resolve, these keys take over ([keys.md](keys.md#in-a-conflicted-file)):

| Key | Does |
|---|---|
| `n` `N` | Next or previous conflict |
| `o` | Keeps the current side (ours, what `HEAD` has) |
| `t` | Takes the incoming side (theirs) |
| `b` | Keeps both, the current side first |
| `a` | Takes the base, when git wrote it (`merge.conflictStyle` `diff3` or `zdiff3`) |
| `w` | Writes the file |

A choice applies to the conflict of the line last tapped, else the one `n`/`N` went to, else the first on screen. The same key again takes it back.

Choices live until written or until you quit, so press `w` before you leave. With conflicts left without a choice, `w` asks first, and those keep their markers. Once every conflict is resolved, it offers to `git add` the file.

## Checkpoints

A checkpoint is a snapshot of your working tree as plain `dffy` shows it. The diff can then show only what changed after it, such as what a coding agent did in its turn. [git.md](git.md#checkpoints) has what a checkpoint holds and where it's kept.

`'` shows the latest checkpoint against the working tree, and `'` again the diff from before. To take one by hand, press `space` then `;`, or run `dffy checkpoint` from a shell. Fix with agent and sending your open threads take one for you.

## Code host reviews

Experimental. A review plugin brings a code host's reviews into the viewer: a pull request, a merge request, a change. [plugins.md](plugins.md#review-plugins) has `dffy-review-github`.

dffy uses the only one installed, unless `review = <name>` or `--review <name>` names one. To turn reviews off, set `review = none`.

The command and the words are the plugin's. The examples here are dffy-review-github's:

```sh
dffy pr 6064   # open pull request 6064
dffy pr        # the current branch's
```

Plain `dffy` on a branch asks the plugin in the background for the branch's review. When there is one, you still see your uncommitted changes, with the review's comments and keys.

| Key | Does |
|---|---|
| `p` | Fetches the review's new commits and threads |
| `P` | Opens the dialog that posts your review |
| `O` | Opens another review |
| `R` | Shows only what changed since your last review, or the whole review again |

Your comments not posted yet are drafts, and `P` posts them. A comment kept here, such as an agent's answer, shows `private` until `A` on its thread makes it yours. The status bar says when the plugin has news. dffy never asks on a timer.

Be careful when quitting during a post. The first `q` only warns, since stopping halfway leaves the review half sent until the next post. The second stops it.

### Conversation

A review's [general comments](comments.md#general-comments), those on the review rather than a file, show on its Conversation, first in the tree as `≡ Conversation`.

dffy-review-github brings a pull request's description, the comments in its conversation, and the summaries submitted with reviews. The page is read-only for now. `o` opens a comment on its host.

## Panels

The left panel shows the file tree or the comments, and the command panel holds everything else.

### The command panel

`space` opens a small popup with what applies here. Press `space` again or `tab` for the full panel, which holds every setting and action in tabs. A row's key runs it from any tab, and `/` searches every tab.

A right click opens a menu of what the keys do to what was clicked, each entry with its key. Nothing is only in the menu.

### The file tree

In the tree, `enter` or `l` opens, `h` collapses, and `u` goes to the parent folder. `v` marks a file viewed, which dims it until its code changes ([what that does](#marking-what-you-read)), `c` keeps only the files with comments, and `+`/`-` resize the tree.

### All files

`a` in the tree lists every file of the repository instead, in one tree whose title names the version, such as `All files · v6.1`. The diff's files keep their status letter and counts.

- `enter` on another file shows it whole, as the [picker](#opening-files) does.
- `s` shows the repository at the other version of the diff.
- `a` again goes back to the diff's files.

### The comments panel

`i` turns the left panel into a list of every thread by file, including threads on files not in this diff. As you move through it, the diff opens each thread's file and shows the thread there. The thread keys act on the thread selected.

`c` steps through filters: All, Open, Drafts and Resolved. `/` keeps the threads whose path, author or text has what's typed. The other branches' threads come last, folded, and `b` shows them.

## Files outside the diff

You can open any file of the repository, not only the ones the diff changes.

### Opening files

`o` opens the picker. Type part of a path, fuzzily. The diff's files come first, then the repository's other files in the diff's newer version, and `tab` switches those to the older one.

`enter` on one of those shows it whole after the diff's files, as it is in that version. The tree lists it under `Not in this diff`. To close it, press `x` in the tree.

`dffy ctl open`, and the MCP tool `open_in_viewer`, open a file the same way ([control.md](control.md#dffy-ctl)).

`e` opens the working tree's copy of a file, even when the view shows another version of it.

### Files with comments

The comments panel lists threads on files this diff doesn't change. `enter` on one opens its file after the diff's files, whole, as the working tree has it. `m` past the diff's last thread does the same for the next such file.

Replying, asking, resolving, fixing and applying a suggestion work there as on any file in the working tree.

## Terminals

dffy can open a tab in the terminal it runs in, and works with Rex's command palette.

### Opening a terminal

`space` then `.` (`open_terminal`) opens a new tab at the working tree's root in the terminal dffy runs in, or a window where that's all it offers.

It works in Rex, herdr, tmux, zellij, WezTerm, kitty with remote control on, Ghostty, iTerm2, Terminal.app and Alacritty. In any other terminal, `cd <the working tree>` goes on the clipboard.

### Rex's command palette

`dffy rex install` puts dffy's actions in the command palette (`cmd+shift+p`) of the [Rex](https://www.superlogical.com/rex) terminal, under `Dffy`. Each works on the repository of the focused pane.

```sh
dffy rex install   # write the actions and load them in Rex
dffy rex status    # are they there, and current?
dffy rex remove    # take them out
```

`Dffy: Toggle`, for example, opens `dffy --watch` in a floating pane. The actions have no keys. To bind one, use `rex.bind` in Rex's config file. For example, to toggle dffy with `cmd+j`:

```lua
rex.bind("cmd+j", "dffy_toggle")
```

The other names are `dffy_review`, `dffy_review_branch`, `dffy_since_checkpoint`, `dffy_reviews`, `dffy_checkpoint`, `dffy_goto_file`, `dffy_goto_thread` and `dffy_threads`. If you move dffy or change the review plugin, run `install` again. `status` shows the block it wrote as outdated until you do.

### Program status

dffy tells the terminal what it's doing with the [Program Status Protocol](https://superlogical.com/rex/docs/build/program-status) (OSC 7501): working, done, error or idle. A terminal that supports it, such as Rex, can show it on a tab you aren't looking at. tmux drops these reports.

## Phones and small screens

Under 16 rows or 100 columns, as on a phone, a title row and a status row are the only chrome, and every other row shows code. Under 100 columns the title becomes a file switcher, `‹ 3/12 name.rs ›`. Tap an arrow to move between files, or the name to open the picker.

Taps arrive as clicks and swipes as the wheel. Under 100 columns, the left panel opens over the whole diff instead of beside it, and a remembered split layout shows unified, without forgetting the split.

## Settings that stick

The viewer remembers these settings in `$XDG_STATE_HOME/dffy/state`: your last layout, wrapping, tree, status bar, indicators, modified lines, syntax diff, rendered view, highlighting, theme, mouse, line numbers, hunk headers, copy decorations, whole files (`X`, saved as `context`), ignored whitespace and watch mode.

- A flag (`--split`, `-U5`, `-w`, `--watch`...) wins for one run and isn't saved. What was remembered beats the config file.
- Printed output, the pager and `--color-only` ignore the state, so scripts always get the same output.
- With watch mode remembered, `dffy` in a repository without changes opens and waits for some instead of printing that there are none.

To turn this off, set `remember = false`. `dffy config` prints every setting with where its value comes from, and [config.md](config.md) lists every setting.
