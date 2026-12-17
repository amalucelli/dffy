# The viewer

The viewer is dffy's full-screen view of a diff: a file tree on the left and one file's diff on the right. `dffy` opens it whenever its output is a terminal. When the output is piped, dffy prints instead ([usage.md](usage.md#viewer-or-printed-output)).

```sh
dffy              # everything you haven't committed
dffy main..       # main against HEAD
dffy pr 123       # a code host's review, with a review plugin
```

Plain `dffy` shows everything you haven't committed: staged, unstaged and untracked. Each file's title says where it stands (`modified · partly staged`). `--staged` and `--unstaged` show one side each. [git.md](git.md#staged-unstaged-and-untracked) has the details, and [usage.md](usage.md#what-to-compare) every way to pick what to compare.

Nearly every action has a key that needs no ctrl or symbol, so the viewer works from a phone keyboard too. Mouse clicks and taps are shortcuts. `space` opens the [command panel](#panels), `?` lists every key in effect with your remaps, and [keys.md](keys.md) lists every action with its default keys and how to rebind them with `keybind` lines.

The status bar names the keys to start from in the pane that has the keys. On a narrow screen it shortens them.

| Pane | Status bar |
|---|---|
| The diff | `/ search · tab tree · space commands`, with `tab comments` while the left panel shows them |
| The tree | `/ filter · tab diff · space commands` |
| The comments panel | `/ search · c filter · tab diff · space commands` |

The first run shows a one-time tip. `tips = false` turns it off.

## Reading a diff

One frame goes around the tree and the diff. Its top and bottom edges are the only chrome, two rows in total.

The top edge names the file, as in `modified · staged · src/tui/app.rs · +3 -1`. At its right it shows where you are: the [scope line](#the-scope-line) or the hunk's heading. Short of room, that goes first, then the folder, cut from the left. The name and counts stay.

The bottom edge is the status bar. It shows what's compared (`uncommitted`, `v6.0..v6.1`, `stdin`), the position (`3/269 · 1/4 hunk`), the modes and the keys. A note such as `copied 3 lines` takes the modes' place for a moment. `status-bar = top`, or `B` in the command panel, moves the status bar to the top edge.

Under 16 rows or 100 columns there's no frame ([Phones and small screens](#phones-and-small-screens)).

These keys change what the diff shows:

| Key | Does |
|---|---|
| `s` | Cycles the layout: split, unified, auto. In file view, flips the version read |
| `W` | Wraps long lines |
| `x` | Shows 20 more lines of the highlighted `⋯ N unchanged lines` gap. In file view, opens a change in place, or closes it |
| `X` | Shows every file whole, or changes only |
| `l` | Turns [file view](#file-view) on or off |
| `d` | Turns the syntax diff on or off |
| `r` | Switches a file with a renderer plugin to its rendered view (experimental, [plugins.md](plugins.md)) |

### File view

`l` shows each file whole at one version, the newer one first. `s` flips to the other version. `file-view = true` starts in it.

Changed lines carry a bar, `┃`, in the gutter: green for added, blue for modified, red for removed. The other version's lines are hidden. Lines removed or added outright collapse into a rule such as `── 2 lines removed · x shows them ──`.

| Key | Does |
|---|---|
| `x` | Opens the change under the cursor in place, or closes it |
| `n` / `N` | Next / previous change or rule |
| `s` | Flips the version, closing opened changes |

In file view:

- Search, comments, suggestions and copies use the version you're reading. Matches in hidden lines are counted but skipped.
- `A`, `U` and `D` with nothing selected act on the whole hunk. To stage selected lines, open the change with `x` first.
- An added or deleted file shows the version it exists in.
- A piped diff has no file view, since it holds only hunks.

### The scope line

The top edge shows the definitions around the top line of code on screen, outermost first: `impl Error › fn fatal`, `class Store › add()`. It follows the top line as you scroll, not the hunk. It reads the new side, or the old one on a removed line.

Each definition shows as its keyword and name. One without a keyword, such as a method or a C function, shows as `name()`. Closures and lambdas don't count. Cut short, the outer definitions go first. At the top level there's no scope, so in a hunk its numbers show (`@@ -5,7 +5,7 @@`), unless `hunk-headers = false`.

The scope line is there for Rust, Go, Python, JavaScript, TypeScript, C, C++, Java, Kotlin and Swift, once the file's syntax highlighting is ready. Otherwise the top edge shows the hunk's heading as git finds it, the nearest unindented line above the hunk: `@@ fn render()`, or the line alone with `hunk-headers = false`. That's the case for other languages, with syntax highlighting off, in a rendered view, and until the highlighting is ready. The `@@` rows in the diff, printed output and `--json` always show that heading.

### Change marks

Changed lines get a tinted background on truecolor terminals and a colored bar elsewhere (`indicators`). Output without color always uses classic `+` and `-` signs.

The tints are green, red and, for moved code, purple, mixed into the theme's background. The default theme mixes them into the terminal's own background, which dffy asks the terminal for. `background = dark` or `light` skips the question.

Colors come from the theme, which the command panel's Theme row picks. [themes.md](themes.md) lists the built-in themes and covers writing your own.

### Modified lines

A removed line and the added line it was edited into show as one modified change, as in JetBrains IDEs. These are the pairs whose changed words are emphasized.

- Both lines of an edited pair are in the theme's blue. Only the edited words are red on the old line and green on the new. The overview column marks them in blue too.
- Lines wholly removed or added stay red and green. Moved (`»`) and reformatted (`~`) code keep their own looks.
- `modified-lines = added-removed`, or `%` in the command panel, draws edited lines red and green like the rest.
- Printed output follows the config file. `--color-only` always uses red and green.

### Where a file opens

The first time you visit a file, the view starts three rows above its first change. A whole file (`X`, `context = full`) then doesn't open at line 1 with the change far below. This holds however you got there: `f`, `n` past the last change of the file before, the tree, the picker, a tap, `--focus`, or the first file at startup.

When the first change already shows on the first screen from the top, as it usually does with changes only, the file opens at its top.

On later visits the view is where you left it. Watch mode's refreshes never move it.

`g` goes to the top. `n` into a file seen before puts its first change at the top, and `N` into any file puts its last change there.

### Hidden characters

Code and paths never reach the terminal raw. Control characters show in caret notation (`^[`) and invalid UTF-8 as `�`. Bidirectional overrides and isolates (U+202A–U+202E, U+2066–U+2069) would reorder the text around them, so they show by their code point: `<U+202E>`. A line reads in the order its bytes are in, in the viewer and in printed output.

## Navigating

| Key | Moves |
|---|---|
| `j` `k` | A line. `ctrl+d` and `ctrl+u` move half a screen. |
| `g` `G` | To the top or bottom of the file |
| `n` `N` | To the next or previous change, on into the next or previous file |
| `f` `F` | To the next or previous file |
| `m` `M` | To the next or previous comment thread ([Finding](#finding)) |
| `o` | To a file found by name ([The file picker](#the-file-picker)) |
| `K` | To where a name is defined, in a peek under the line ([Go to definition](#go-to-definition)) |
| `backspace` `\` | Back to where the last jump left, or forward again ([Jumping back](#jumping-back)) |
| `tab` | The keys, between the left panel and the diff |
| `esc` | One step back: closes a panel, ends a search or filter, cancels a selection, leaves a thread or the left panel |

`t` shows or hides the left panel ([The file tree](#the-file-tree)). `:` shows the change as a whole ([The overview](#the-overview)), and again turns the tree into its functions and types ([The outline](#the-outline)). `` ` `` has an agent sort those into groups ([Groups by an agent](#groups-by-an-agent)), and `R` in the overview has one read the change ([Decisions by an agent](#decisions-by-an-agent)). `e` opens `$VISUAL` or `$EDITOR` at the line last tapped, else at the top line. `q` quits.

### Jumping back

A jump opens a file from somewhere else. These are jumps:

- opening a definition from a peek;
- opening a file from the picker, the tree or the all-files tree;
- a control API request that shows a file (`view/open`, MCP's `open_in_viewer`, `comments/add`).

`n`, `f`, `g`, threads and search are moves, not jumps. Opening the file already shown isn't a jump either, unless it goes to a line in it.

Each jump keeps the place it leaves: the file and the line at the top of the screen. `backspace` goes back there with that line at the top again, and `\` goes forward again. The status bar says where you landed and how many places are left that way: `back to fs/namei.c:120 · 3 more`.

- Moving through the tree shows the files it passes. A file opened from the tree goes back to where you entered the tree from. So does leaving the tree for the diff on another file than that.
- A place whose file isn't shown any more, such as a file opened outside the diff and closed since, or whose version is another one now, is skipped and counted: `skipped 1 no longer shown`.
- A place is its file's path and version, so it holds when the diff's list is read again.
- The last 100 places are kept. A commit's page and the conversation have no path, so jumps from them aren't kept.
- After [the overview](#the-overview) opened something, `backspace` goes back over the jumps made since and then to the overview. In the outline's panel it goes there at once.
- The command panel lists `Back` and `Forward` under Go while there's somewhere to go.

A jump that lands on a line marks it: the row is in the theme's `landed` style with `❯` in its gutter, on every row of a wrapped line. A definition, a use and a `view/open` line show a quarter of the screen down, with the lines before it above. Back and forward show the screen as it was. They mark the line that was marked when you left, else the top line. The mark stays until the view moves: a key that scrolls or goes elsewhere, a click or the wheel, or the next jump.

### Go to definition

`K` lists the names on the line last tapped, else on the top line of code, in a small list under it. A name used more than once is listed at each use (`next`, `next (2)`). Type to narrow the list, move with the arrows, and press `enter` to peek at the name you picked.

A ctrl+click or an alt+click on a name peeks at it at once. The right-click menu on a line of code has `Go to definition`.

It works in the version of the diff the line is in, old or new, in files of these languages: Bash, C, C++, C#, Elixir, Go, Java, JavaScript (with JSX), Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift, TypeScript (with TSX) and Zig.

- TypeScript, TSX and JavaScript files see each other's definitions, and so do C and C++ files.
- A `.h` header is read as C, unless its first 16 KB show what only C++ writes, such as a `namespace`, a `template`, a `class` with a body or `std::`, outside an `#ifdef __cplusplus`. Then it's C++, for its highlighting and its definitions.

Go to definition needs git's versions of the files and the disk cache. A piped diff, two paths compared outside git and `cache = false` say why it's off.

#### The peek

The peek hangs under the line, as a comment thread does. It has the keys until you click the code above it, and a click on the peek gives them back. While the code above has the keys and the peek is on screen, `j`, `k`, `enter`, `d`, `s` and `r` also give them back and do their work in the peek, unless a comment thread is focused. A focused thread keeps them.

Its top edge reads `kmalloc_array · 3 definitions · include/linux/slab.h:612 · v6.1`, with `changed in this diff` when this diff changes the definition's lines.

- The left side shows the code of the line the cursor is on, highlighted: a few lines above it and the rest of the body below.
- The right side lists the name's definitions, grouped by file, each with its line, and a module that's a file, as Rust's `mod name;` declares, as `the whole file  module`. Below them are the lines using it ([References](#references)).
- On a narrow screen the list goes above the code.

Each group shows as soon as what it holds is known, and fills in as more comes. The cursor stays where it is. When you ask from the line defining the name, the peek opens on its uses.

| Key in the peek | Does |
|---|---|
| `j` `k` | The next or previous definition or use |
| `enter` | Opens the definition's or the use's file at its line: its entry in the diff when the diff changes it, else the whole file, listed under not in this diff |
| `d` | Shows the definition in the diff, when the diff changes its file |
| `s` | The name's definitions in the diff's other version |
| `r` | From the definitions to the uses, or back, each group keeping its place |
| `c` | Only the uses calling the name, or every use again |
| `i` | Only the uses in files the diff changes, or those in every file again |
| `m` | The uses past the first 200 files, counted |
| `esc` `q` | Closes the peek |

#### What counts as a definition

Names are matched, then resolved where the asking file's imports say what they mean. The asking file is the one you asked from.

The definitions are functions, types, constants and module-level variables, and the members a reader jumps to: methods, fields and properties, enum members, and the members of interfaces, traits and protocols. Each member shows the type it's in. A method call lists every method of that name with the type each is on. A Python module's name finds its file.

The use itself is read too. A ctrl+click or an alt+click knows the name's place on its line, and so does the use picked from `K`'s list. So a local variable, a parameter or the import the name comes in by is listed first, marked `local`, `parameter` or `import` after its line.

Definitions are listed nearest first:

1. the same file;
2. the files it imports;
3. the same folder or Rust crate;
4. the rest.

Within each of these, the first rule that tells two definitions apart decides:

1. Vendored and generated code comes last: code in a `vendor/`, `third_party/` or `node_modules/` folder, a Protocol Buffers file, or a file marked `Code generated`, `@generated` or `DO NOT EDIT` at its top.
2. A member of a type the file names comes first.
3. A test's, a fixture's or a benchmark's definition comes after other code, unless the asking file is one.
4. The asking file's own package comes before another, by the manifest nearest above it (`Cargo.toml`, `go.mod`, `package.json`, `pyproject.toml`, …).

#### Imports

What counts as an import depends on the language:

| Language | Imports |
|---|---|
| C, C++ | `#include`s |
| Rust | `use` |
| JavaScript, TypeScript | Relative imports |
| Python | Modules |
| Go | The Go module's own packages |
| Java, Kotlin, Scala, C#, PHP | Imports, by the folder their package starts in |
| Ruby, Lua, Elixir, Zig, Bash | Files, by the language's convention |

- An import is followed through a re-export (a Rust `pub use`, a JavaScript or TypeScript `export … from`, a Python package's `__init__.py`) to the file defining the name. The re-export is listed after the definitions.
- A name the file imports comes first as what the import names. That holds under another name too (`import { a as b }`, `use a::b as c`, `from a import b as c`, Kotlin's `import … as`, C#'s `using X = …`) and through a renamed re-export.
- A JavaScript default import is the module's default export. A module or a namespace imported is its file.
- A Rust `mod x;` is its file, `x.rs` or `x/mod.rs`.
- A TypeScript function's overload signatures give way to its implementation.

#### The index

The first `K` starts the navigator helper, a process of its own ([navigate.md](navigate.md)). It builds the asked version's index of definitions on one thread at a lower priority, and keeps it in the disk cache for the next run.

Until the index is done, a lookup answers from what's indexed, with the files near the asking one read on the spot. It says how far the index got: `partial: 12,000 of 55,191 files indexed`. It looks again once the index is complete.

It also looks again when the diff's list is read again (in watch mode, after a refresh), with the files as they are then. The peek follows its line, found by its text, wherever that went. If the line changed where it was, the peek stays and looks the name up without its place on the line. If the line is gone, the peek closes and the status bar says so.

Ten minutes after the last peek closed, with no `K` since, the viewer closes the helper, which gives its memory back. The next `K` starts another, which reads the index back from the disk cache. A helper that exits is started again on the next ask, at most 3 times a minute. When one can't start, or keeps exiting, the peek says `definitions unavailable: …`.

- A name with no definition found falls back to the lines that use it as a whole word, labelled as text matches: `no definition of foo indexed yet (12,000 of 55,191 files) · searching text…`.
- Files over 512KB, and those too slow to parse, have no definitions indexed. A lookup that finds nothing says how many there are.
- The status bar says when a tags query doesn't compile.

#### References

The peek lists the lines using the name in its version below the definitions, with no key to press. They're found by a whole-word search, closest files first: the asking file, what it includes or imports, its folder or crate, then the rest.

Lines stream in while the search goes. The group's heading says how far it is (`Uses · 37 files so far · searching 12,000 of 78,019`), then how many files use the name (`Uses · 12 files`).

- The search stops at the first 200 files with a use (`Uses · first 200 files · m more`). `m` goes on, counting the rest.
- Each file lists at most 1000 lines. The last says `+N more in this file`.
- `c` keeps only the uses calling the name: those followed by its arguments, past a Rust macro's `!` or type arguments. A definition's own name doesn't count. This is read from the line, not from the file's syntax tree.
- `i` keeps only the uses in files the diff changes.
- `c` and `i` each search again, and the heading names those that are on.
- `enter` opens a use as it opens a definition.

In files of the languages go to definition reads, these don't count as uses:

- A use inside a comment or a string. One over several lines is followed to where it closes, in each language's forms: block comments, strings of three quotes, JavaScript templates (their `${…}` parts are code), raw strings, heredocs, Ruby's `=begin` and Lua's long brackets. What opens one inside another, as `/*` in a string, opens nothing.
- The use inside each definition of the name that names it, once the index has its file. A line that uses the name again, such as a recursive call on it, still counts. A search that ran while the index was still being built says `index partial: definitions may show`.

One search runs at a time. Asking for another name's uses, asking for another version's, or closing the peek stops it. It runs after the work on screen, a little at a time, and gives way to any other work waiting.

Its answer is kept for the version, the asking file, the name and the filters, so a peek at them again shows it at once. An answer from a partial index isn't kept. The working tree's and the index's answers are dropped when the diff's list is read again, and a search of a version that moved stops and starts over.

## Search

`/` searches where the keys are.

In the diff it searches the diff's text across files, and the comments shown in it. It's case-insensitive unless the search has a capital letter. Matches are highlighted as they're found, and typing doesn't wait for a large file to be searched. `enter` goes to the first match. Then `n` and `N` go between matches instead of between changes, and the status bar counts them (`match 3/17`). `esc` ends the search.

A match in a comment lands on the row of its box that shows it, or on a folded thread's one row. `n` and `N` go through code and comments in the order they show, the Conversation's comments included.

In the tree, `/` filters the tree fuzzily. `f`/`F` and `n`/`N` keep to the files the filter keeps, and `esc` clears it.

## Selection and copy

Drag over code to select it by characters, on one side of a split. It's copied when you let go, and `y` copies it again. A double click selects a word and a triple click the line. A drag over line numbers selects whole lines.

Shift-click stretches the selection to where you click, as a drag there would, and copies it. It works on code and in a comment. With nothing selected, it selects from the last click. Many terminals keep shift-click for their own selection and never send it.

From the keyboard, `v` starts a selection at the top line and `j`/`k` extend it. `s` picks the side of a split, and `y` copies. `Y` copies the file's path.

Copies hold the code only, unless `copy-decorations = true`. They go through the terminal (OSC 52), so they work over SSH. Under tmux that needs `set -g set-clipboard on`, which `dffy doctor` checks. [troubleshooting.md](troubleshooting.md#copying-clipboard-and-osc-52) covers terminals that block copies.

For the terminal's own selection while dffy has the mouse, hold `shift` while dragging, or press `space` then `$` to hand the mouse back.

### Copying from a comment

A drag over a comment's text selects it by characters. The selection stays within that comment wherever the pointer goes. A double click selects a word and a triple click the whole comment. It's copied when you let go, and `y` copies it again. Any other key ends it, as do a click and a change to the comments. None of this works while you're writing in the thread. A click without a drag still only focuses the thread, and a click on its top line folds it.

What's copied is the Markdown the text was drawn from, as written between the selection's ends. A selection over `two blockers` in **two blockers** copies `**two blockers**`, and part of it copies `two`. An element whose whole text the selection holds comes with its markup: bold, italic, struck text, a link, `` `code` ``, a heading (`## …`), a list item (`- [x] …`), a quote, a fenced code block, a table. A double click's word comes without it. A triple click copies the comment as written, its HTML comments too.

Text drawn other than as written copies as its source: an entity as `&amp;` rather than `&`, and an image's `[image: …]` label as the whole image.

## Comments

Review comments live in a comments file ([comments.md](comments.md)). It's `--comments <file>`, or by default `dffy/comments.json` in the git directory the repository's worktrees share. That file keeps each thread on the branch it was written on ([comments.md](comments.md#branches)). A piped diff has no comments.

The viewer shows the current branch's threads and those on no branch. A comment written in it goes on the current branch. The [comments panel](#the-comments-panel) lists the other branches' threads last.

When the comments file can't be had, the viewer opens without it and the status bar says why. This happens when moving an old worktree's file to the shared place fails.

A clean working tree prints `no changes`. With threads left open on the branch, it adds how many and how to see them: `no changes · 2 open comments · dffy comments lists them, dffy HEAD~1.. shows them`.

### Reading

A thread shows in a box right under the last line it's on, in the code's column. In a split view it takes its side's half. Threads under the same line are a blank row apart.

The box's top border carries the first comment's author (`you` for your own) and how long ago it was written. On a [review from a code host](#code-host-reviews) it also says where the comment lives:

- nothing for a comment on the host;
- `draft` for yours until it's posted;
- `private` for one kept here, such as an agent's answer, a question to an agent or a mention, followed by the key that shares it as a draft: `claude · read-only sandbox · private · A shares`.

A local review posts nothing, so none of these words show there. `applied` follows once the comment's suggestion is in the working tree ([Applying a suggestion](#applying-a-suggestion)). Each reply follows a blank row, under a line of its own that carries the same for it. Authors are bold.

The box is drawn in light lines. While the thread holds a draft and isn't resolved, its corners are round and it's in the `warn` style. While it has the focus its lines are heavy, in the `warn` style when it holds a draft.

The thread's state follows its first comment's author and age: `resolved`, and `outdated` when the host marks the thread outdated. A suggested change shows as the lines it replaces (`-`) and its own (`+`).

Comments render as Markdown, the way code hosts draw them, within the box:

- Headings are bold, and the first two levels take the keyword color.
- **Bold** and _italic_ show as such, and struck text is dimmed.
- `code` and links take the colors of a rendered Markdown file ([plugins.md](plugins.md)). Links are underlined.
- Lists show with `•` or their numbers, nested ones indented. Task lists show as `☐` and `☑`.
- Quotes sit behind a `│`. Rules show as a line, and tables in box characters.
- A line break stays one, and long lines wrap to the box.
- Fenced code is indented. It's highlighted in the language its fence names when highlighting is on. Its lines, and a table's rows, are cut with `…` when they're too wide for the box.
- HTML comments, where bots keep their state, don't show. Other HTML shows dimmed, as written.
- Links only underline. `o` opens the thread, not a link in it.

A comment on a whole file sits under the file's first row, marked `on the file`.

A comment whose lines weren't found sits under the file's last row, marked with the lines it was on: `line 145 not found`, or `old lines 140–141 not found` on the old side. The top of its box shows that code as it was, with its line numbers:

- The commented lines are highlighted in the file's language when highlighting is on, between up to two lines of dimmed context.
- A commented line's sign is its side's (`+` new, `-` old), or blank when dffy recorded it unchanged. A host's threads record one side only, so theirs always carry the side's sign.
- Long lines are cut with `…`, as a suggestion's are, whether or not code wraps.

Commented lines keep a mark after their line numbers, on their side of a split. The mark has the color of their thread: yellow for a thread with a draft in it, the hint color for an open one, dim for a resolved one.

- A single line shows `◆` draft, `●` open or `○` resolved.
- Several lines show a rail, `┌` on the first and `│` down to `└` on the last. Removed lines between them don't break it, and overlapping threads share one.
- With color off the rail starts on the thread's `◆`, `●` or `○` instead of `┌`, so the shape still says which it is.

The tree shows each file's comment count beside its line counts, in the color of its most pressing thread.

#### Drafts

Drafts exist only on a review from a code host. They're your comments there without a `ref`, which `P` posts. A local review posts nothing, so nothing in it is a draft. A comment by someone else without a `ref` is never posted under your name. It shows `private` and stays out of the counts. `A` on its thread makes it yours, a draft.

A draft's heading says what posting it would do, when that's news. The plan comes from the review plugin, asked for in the background a moment after the drafts change and never while drawing. The heading says:

- nothing when the draft goes on its lines;
- `posts as file comment`;
- why it can't go yet, in the plugin's words, while its lines, file or thread aren't on the host, such as `lines not in the PR head`. It's `not in the review yet` when the plugin gives no words. This clears once a head has them;
- `refused: <reason>` when the host refused it before.

A comment in your pending review on the host shows `pending`.

#### Folding

A folded thread takes one row between the box's sides, in its lines: `▸ author · age · state · first line`. The row is tinted with the `selection-inactive` background, or `selection`'s while it has the focus, so it stands out from the code. Its first line is the first line of text the comment renders to, past its HTML comments, without styles. `2 replies` sits at its right end when it has any.

Resolved threads start folded. So do outdated ones with no comment that isn't posted. The rest start whole.

`z` folds or unfolds the focused thread, or the first on screen. A tap on a thread's top line (`▾` or `▸`) does the same for that thread. `Z` folds every thread, or unfolds them all. A thread you're replying in or editing shows whole.

#### Copying a thread

A drag over a comment's text, or a double or triple click on it, copies its Markdown ([Copying from a comment](#copying-from-a-comment)).

The menu on a thread copies the comment right-clicked, or the whole thread as text. The whole thread puts each comment under a line like `ana · 2026-11-17`, with its author (`you` for your own) and the day it was written, a blank line apart. Keys bound to `copy_comment` and `copy_thread` act on the focused thread, or the one selected in the comments panel. `copy_comment` takes the comment last clicked in the diff, else the thread's first.

Two keys copy a prompt for a coding agent:

- `y` copies the focused thread, or the one selected in the comments panel, when no text is selected in it.
- `space` then `"` (`copy_prompt`) and the menu's `Copy as prompt` copy the focused thread, else the selected lines.

The prompt holds where they are with the file's language and the definitions around them, the thread's comments and suggestions, the lines with those around them, and the file's changes near them. It's at most 32 KiB, laid out as in [comments.md](comments.md#as-a-prompt-dffy-comments-prompt). The status bar says what was copied (`copied a thread as a prompt`, `copied 3 lines as a prompt`), and adds `cut to fit 32KB` when something was cut. A thread on another branch is moved here first (`V`).

### Finding

`m` and `M` go to the next and previous thread, the way `n` and `N` go between changes, and on into the next or previous file with comments. The thread they land on takes the focus.

Its box goes a third of the way down the diff, with the code it's on above it, unless the whole box shows already. Near the top or the end of the file the diff stops there. Past the diff's last thread, `m` goes on to the next file with threads that the diff doesn't list and that's on disk ([Files outside the diff](#files-outside-the-diff)).

The status bar counts the comments file's threads: `18 threads · 2 drafts`. Drafts are counted on a review from a code host, with the branch drafts shown there.

`c` in the tree, or `!` in the command panel, keeps only the files with comments. `f`/`F` and `n`/`N` keep to them. `esc` in the tree shows every file again.

`i` lists every thread by file in the left panel ([The comments panel](#the-comments-panel)). `/` searches comments too, in every file ([Search](#search)).

### Writing

`c` opens a text box right under the selected lines, or with no selection under the line `v` would start on. In a rendered view, the comment goes on the source lines the selection was drawn from. `C` opens the same box for a comment on the whole file shown, under its first row.

`S` ("Suggest change", also `space` then `S`) opens the box on the same lines, holding them as a `suggestion` fenced block below the cursor. Edit them into what they should be and say why above. Once saved, the block's lines are the comment's `suggestion`, drawn as the change it suggests. `e` edits both the same way.

In the box every key types but `enter`, which saves, as in the Claude Code and Codex CLIs. The status bar says `enter saves · alt+enter new line · esc keeps it`.

While the box for a new thread is open, a rail in the gutter marks its lines until it's saved or left. The rail is in the box's border color: `┌` on the first line, `│` down to `└` on the last, `[` for a single line. The lines' gutter is tinted and their code keeps its colors.

The box's heading says what it writes, where, what `enter` does, then the other keys: `you · new comment · lines 319–331 · enter saves`. For a question (`a`) it's `you · question for claude · lines 319–331 · enter asks`. A single line reads `line 42`, and a comment on the file `whole file`. On a narrow pane whole parts go from the right: the keys first, then the lines, then the agent's name.

| Keys | Do |
|---|---|
| `alt+enter`, `ctrl+j` | Start a new line, on every terminal |
| `shift+enter` | Starts a new line where the terminal tells it from `enter`, one that speaks the kitty keyboard protocol |
| arrows, `home`, `end`, backspace, delete | Edit |
| `alt+backspace`, `ctrl+w` | Delete back to a word's start |
| `alt+delete`, `alt+d` | Delete to a word's end |
| `alt+left`, `alt+right` (`alt+b`, `alt+f`) | Move by word |
| `ctrl+u` | Deletes back to the line's start |
| `ctrl+a`, `ctrl+e` | Go to the row's start or end |
| `ctrl+g` | Continues in `$VISUAL` or `$EDITOR` |
| `ctrl+c` | Saves the text and quits |

A paste goes in whole, its line breaks kept. On macOS, `option` is `alt` when the terminal sends it so (Ghostty's `macos-option-as-alt`, iTerm2's "Esc+"). Ghostty sends `ctrl+u` for `cmd+backspace`, `ctrl+a` for `cmd+left` and `ctrl+e` for `cmd+right`.

`enter` saves the comment. A new one leaves the keys to the diff with `comment saved · m goes to it`, and `m` right after focuses it. A reply, an edit or a comment that asks an agent keeps its thread focused, where `ctrl+x` stops the ask. An empty box saves nothing, and a comment edited down to nothing is deleted.

`esc` keeps the text too, so leaving the box never loses it. A new comment kept this way stays focused, with `draft kept · d d deletes`. A signal to stop (`SIGTERM`, `SIGHUP`) saves the box's text, as `ctrl+c` does. When a save fails, the box stays open with the text and says why. A second `esc` discards it.

`ctrl+g` hands the text so far to the editor. If the editor fails, the box opens again with the text. When saving what the editor wrote fails, the text opens in the box again where the diff shows its place. Otherwise it stays in a file of its own, which the status bar names.

`ctrl+g` needs ctrl, so `E` ("Continue in editor", also `space` then `E`) does the same from a phone. With a thread focused it opens your draft there, or a reply to it. The draft can be one `esc` kept, or one `enter` saved and `m` went to. With no thread focused it opens a new comment on the line.

A focused thread has a heavy border. `m`, `M` or a tap on it focuses one. While it has the focus these keys act on it:

| Key | Does |
|---|---|
| `r` | Replies in a box at the end of the thread. Replying to an `outdated` thread first says once what the review plugin warns about such threads, when it has a warning. dffy-review-github's is that GitHub collapses them, so a reply there is easy to miss. |
| `e` | Edits your last draft in it, in place |
| `x` | Resolves the thread, or reopens it |
| `d` `d` | Deletes your last draft in it. When that's its first comment, the whole thread goes, and so does a resolved thread with nothing on the host. |
| `o` | Opens it on its host, when it's posted |
| `a` | Asks a coding agent about it ([Asking an agent](#asking-an-agent)) |
| `s` | Applies its suggestion to the working tree, or takes an applied one back ([Applying a suggestion](#applying-a-suggestion)) |
| `f` | Hands it to your coding agent to fix ([Fixing with an agent](#fixing-with-an-agent)) |
| `y` | Copies it as a prompt ([Copying a thread](#copying-a-thread)) |
| `A` | Makes its comments that aren't posted yours, as drafts that `P` posts. These are an agent's comments, a mention, question or follow-up of yours that asked one, and your replies in a thread kept private. On a thread with none, it says `nothing here to make yours`. |
| `V` | Moves it to the current branch, when it's on another |
| `esc` | Leaves it |

Other keys keep their meaning. `r`, `x`, `e`, `d`, `o`, `s`, `f`, `y` and `A` act on a thread only while it's focused, or selected in the comments panel. The status bar lists the keys that apply, the most used first: `r reply · a ask · s apply · x resolve · f fix · e edit · d delete`, then `o open`, `A make it yours` and `V move here`.

Posted comments, those with a `ref`, belong to the host. Only resolving changes them.

Delete resolved threads (`space` then `-`, `clear_resolved`) asks first and names what goes: `delete 4 resolved threads? y/n`. `y` deletes the resolved threads shown, replies included. Any other key keeps them.

- On a review from a code host, a resolved thread on the host stays, since the next update would bring it back. Only its comments that aren't posted go, your drafts and those kept `private`, and the status bar says `host threads stay; resolve hides them`.
- Threads on other branches and branch drafts out of view stay.
- `dffy comments rm --resolved` does the same from a shell ([comments.md](comments.md#reading-dffy-comments)).

### Placing and reloading

A comment sits on its lines while their text matches what it was written on. Otherwise it sits on the one place nearby where those lines and the two around them match. Files with comments are diffed in the background, so every thread finds its place or is known to have none.

When a thread is placed on lines a `⋯` separator hides, those lines show with two unchanged lines above and below. Folded and resolved threads count too. A separator stays for the lines still hidden above, and one for those below. The screen stays where it was. `x` then reveals more from the gap's edges.

In a rendered view, a thread shows under the last row drawn from its lines. Threads on rows hidden in a rendered view's gaps don't show, but the comments panel still lists them.

dffy watches the comments file and shows changes from other programs as they're written, such as a review plugin or `dffy comments apply` in another shell ([comments.md](comments.md) has how). The file's `notice`, when it has one, shows in the status bar.

A reply or an edit whose thread goes while you write it, as when an update removes it, keeps your text. The box writes a comment on the file from then on. On the Conversation, the text goes to a file the status bar names.

## Asking an agent

Experimental. The agent plugin, `dffy-agent`, which comes with dffy ([plugins.md](plugins.md#agent-plugins)), asks Claude Code, Codex, Pi or a command of yours about a thread. The `agent` setting picks which. The plugin runs the agent read-only, and neither it nor dffy edits a file. To have an agent change the code, apply its suggestion ([Applying a suggestion](#applying-a-suggestion)) or hand the thread to your own agent session ([Fixing with an agent](#fixing-with-an-agent)).

Without the plugin, `a` says so at once, before any question is written.

`a` on a focused thread, or one selected in the comments panel, opens a reply in it for your question. The status bar says what each key does: `enter asks claude · empty asks now · esc keeps it`. It says `enter asks` alone until the plugin names its agent.

- `enter` with a question saves it as your reply, kept [private](comments.md#drafts), and asks with the whole thread. [The prompt](comments.md#as-a-prompt-dffy-comments-prompt) answers its last comment, your question.
- `enter` on the empty box saves nothing and asks about the thread as it is. The prompt answers its last comment.
- `esc` keeps a question the same way without asking. On an empty box it saves and asks nothing.

Elsewhere, `a` opens the text box for your question on the selected lines, or the line `v` would start on. `enter` saves it as a new thread, kept [private](comments.md#drafts), and asks about it. `esc` keeps it without asking. The menu has `Ask agent` on a thread and on a selection, `Ask claude` once the plugin named the default.

An ask goes to the agent whose answer ends the thread, else to the default one. A question that starts with `@<name>` asks that agent instead. The plugin lists its agents once it has started, so until this viewer's first ask, it's the default one.

Each ask starts afresh from the thread, with its earlier answers and your questions in it. No session is kept between asks. Cut to fit, the prompt keeps the first comment and the latest exchange, and leaves out the replies between, oldest first ([the prompt's size](comments.md#as-a-prompt-dffy-comments-prompt)).

A question stays private because posting it without the answers it goes with would put a question to an agent out of context. On a review from a code host it shows `private` until `A` on its thread makes it a draft, with the agent's answers.

### Mentions

A comment you write in the viewer that starts with `@<name>`, as `@codex is this safe?`, asks that agent. Until the plugin has started, any name asks, and one that names no agent says so. After that, only the agents it lists do, since the other names are people's. Without the plugin, a mention says nothing. Comments that come any other way never ask: imported from a host, or added by `dffy comments apply`, the control API or MCP.

A mention stays private. On a host, `@claude` would mention whoever has that name there, or set off the team's own bot. So a comment that asks is saved [private](comments.md#drafts). On a review from a code host it shows `private` and `P` leaves it, until `A` on its thread makes it a draft. A mention no agent takes is a draft again. That's one written without the plugin, or one naming none of its agents.

### While it runs

The status bar says `asking claude… thinking…`, with what the agent is doing. On its thread, focused or selected in the comments panel, it adds `ctrl+x stops it`, and `ctrl+x` (`stop_agent`) there stops that ask and the agent with everything it started. `esc` leaves the thread as it does with no ask, and the ask goes on: `esc` never stops one. In the diff away from a thread, while no agent reads the change or sorts the outline, the status bar says `ctrl+x stops all asks`, and `ctrl+x` there stops every ask running. Quitting stops them too. One ask runs per thread at a time.

While a post runs, an answer waits to be written until the post ends, since the review plugin is writing what it posted to the comments file.

The answer comes as the agent's reply in the thread, by `claude` for example. It carries a suggestion when the agent proposes a change to the commented lines. Where the plugin says how the agent ran, that follows its name, as `codex · read-only sandbox`. On a review from a code host the answer is `private`, like anyone else's comment that isn't posted, until `A` makes it yours. A failure shows the plugin's words in the status bar, as `claude isn't logged in; run claude auth login`.

The plugin starts on the first ask, never as the viewer opens. It asks which agents are installed each time it starts. While it starts, the status bar says `starting dffy-agent…`. If it hasn't said which agents there are within 2 seconds, the ask ends saying so.

## Applying a suggestion

`s` on a focused thread, or one selected in the comments panel, puts a suggestion of the thread in place of the lines it's on, in the working tree. It takes the suggestion of the comment last clicked, when that has one. Otherwise it takes the thread's last comment with one, whoever wrote it: you, a reviewer on the host, an agent, or an MCP client. The menu has `Apply suggestion` on a thread whose last suggestion isn't applied yet, and `Revert suggestion` on one whose is. The status bar lists `s apply` or `s revert` there.

It writes the file on disk, never the index or a commit. The result is an unstaged change, which `D` discards. The new lines take the line ending of those they replace, and the rest of the file stays byte for byte. An empty suggestion deletes the lines.

It writes nothing and says why in the status bar:

- when the lines changed since the suggestion was written, or moved and are in the file more than once;
- on a thread on the old version's lines, or on a whole file;
- when the file's new side is neither the working tree nor HEAD's version, as on `dffy v1..v2`: `it works on the working tree or HEAD, and this file's new side is neither`;
- on a binary file, a symbolic link, or a file git converts with a filter.

A range ending at HEAD, such as `dffy main..HEAD`, `main...HEAD` or `dffy show HEAD`, shows HEAD's version of its files. The working tree was made from that version, so the suggestion's lines are found in the file on disk, uncommitted edits included.

On someone else's review it works only once the review is checked out, with HEAD on the review's head. Until then it says `check out PR #7 first: gh pr checkout 7`, with the command the review plugin gives, else `check out PR #7 first: HEAD isn't its head`.

A review opened with `dffy pr 7` shows its head's commits, not the working tree. Once that head is HEAD, the working tree was made from them, so the suggestion's lines are found in the file on disk, as always, uncommitted edits included. The review plain `dffy` found for the branch is yours and checked out already.

The status bar says what changed, and which key resolves the thread while it's open: `applied the suggestion to src/lib.rs:12-14 · x resolves`, with the lines the suggestion put there. A deleting suggestion says `deleted src/lib.rs:12-14, as suggested`. The list is read again, so the change shows at once. The thread stays open, and resolving it is yours.

The comment is then marked [`applied`](comments.md#the-file-version-1) and keeps the lines it replaced. Its heading says `applied`. Its suggestion shows dimmed under `suggested change, applied:`, without the lines it replaced.

### Taking it back

`s` on an applied suggestion puts the lines it replaced back in place of the suggested ones, and the comment is no longer marked applied: `took the suggestion back: src/lib.rs:12-14 as before`. It's refused, as applying is, when the file no longer holds the suggested lines.

A suggestion that deleted its lines leaves nothing to find their place by, so `s` says so. `D` brings them back.

On the working tree's diff, an applied suggestion whose lines aren't where the thread is any more, as after a discard, isn't applied. `s` clears the mark and applies it again, from the lines it replaced.

Where the diff shows the working tree, the thread moves to the lines the suggestion put there, through the comments file's `set` of its lines and anchor. It stays placed rather than lost. A deleting suggestion leaves no lines to move to, and a diff of HEAD's version still has the old ones, as a review opened with `dffy pr 7` does. There the thread stays where it was. A review plugin's next update may move a thread on the host back to its lines at the review's head.

The control API's `comments/applySuggestion` ([control.md](control.md)) and MCP's `apply_suggestion` ([mcp.md](mcp.md#apply_suggestion)) apply through the viewer. They never take one back, so a client can't undo what another applied. They're refused while an ask runs, with `an agent ask is running; apply with s in the viewer`, since an agent asked to only read could reach them through dffy's own MCP server.

## Fixing with an agent

`f` on a focused thread, or one selected in the comments panel, hands the thread to your own coding agent. `space` then `&` in the command panel does the same, and so does `Fix with agent` in the menu.

When a session of your agent listens in this working tree, it gets the thread ([below](#sending-to-a-running-session)). Otherwise dffy starts the agent interactively, as you'd start it, with none of its own flags. So the agent asks before it edits, as it always does. It starts on one line, never the thread's text:

```
Address dffy review thread <id>: run dffy comments prompt <id> (or the thread_prompt MCP tool), change only what the thread asks, then reply in the thread with what you changed.
```

For a thread in another comments file, such as a code host's review's, the line names it: `run dffy --comments <file> comments prompt <id>`. So it's the review this viewer shows, whichever review another viewer opened since.

On selected lines, `space` then `&` or the menu's `Fix with agent` first opens the text box for what should change there. `f` doesn't, since it moves to the next file while lines are selected. `enter` saves the note as a new thread, kept [private](comments.md#drafts) since it's an instruction to your agent, then hands it over. The status bar says where it goes: `what should change here · enter sends it and starts your agent`, or with a session listening `what should change here · enter sends it to claude`. The box's heading then says `for claude`.

The agent plugin, `dffy-agent`, lists the agents a thread can go to and how each starts ([plugins.md](plugins.md#the-agent-protocol-version-1)): Claude Code, Codex, Pi and Amp, those on `PATH`.

- dffy picks the one the `agent` setting names, else the first listed. A setting that names none of them is refused. A command of yours takes no thread, so it leaves the pick to the list.
- Without the plugin, `f` says so.
- While the plugin starts, the status bar says `starting dffy-agent…`. If the plugin hasn't said which agents there are within 2 seconds, the status bar says that instead and the thread goes to none.
- Amp takes its first message only from you, so it starts bare and the line goes on the clipboard to paste.

The agent starts at the working tree's root in a new tab of your terminal, or a window where that's all it offers, as `open_terminal` opens one. That works in tmux, zellij, WezTerm, kitty with remote control on, Rex, and Ghostty and iTerm2 on macOS.

In herdr, Ghostty on Linux, Terminal.app, Alacritty and terminals dffy doesn't know, the agent runs here instead. The viewer is suspended until it exits, as for the editor, and the list is read again after.

The agent's edits are unstaged changes like yours. With `--watch` (`w`) they show as it makes them, and the status bar says so when watch is off. `A`, `U` and `D` keep or undo them per hunk. Its reply comes by `dffy comments apply` or MCP's `reply_to_thread`, under its name, not yours. Resolving the thread is yours.

On someone else's review it works only once the review is checked out, as for `s`. Asking an agent and copying a thread as a prompt still work there. The prompt says the files on disk aren't the review's version, so the agent goes by the hunks it quotes.

### Every open thread at once

`h` (`confirm_send_open_threads`) asks first. With a session listening it asks `send 5 threads to claude? enter sends · esc keeps`, else `start your agent on 5 threads? enter starts · esc keeps`.

- `enter` sends. Any other key, a click or a paste sends nothing (`nothing sent`) and does nothing else, and so does an `enter` typed before the question shows.
- When where they go, or how many, changed since it asked, `enter` asks again.
- With several sessions and none of them clear, the list to pick from opens instead.
- In the tree `h` collapses a folder, and lines selected stay selected.

Sending takes a [checkpoint](#checkpoints), then hands your open threads over as `f` does, to the session that listens or a new agent. It's one line that points at them all:

```
Address the open dffy review threads: run dffy comments prompt --open, change only what each thread asks, reply in each thread with what you changed (dffy comments apply --as <you>).
```

When the threads are in another comments file than the local review's, the line names the file in both commands: `dffy --comments <file> comments`. [comments.md](comments.md#as-a-prompt-dffy-comments-prompt) has the prompt.

Yours are the open threads you started or replied in, but for your comments and questions on the overview's [decisions](#decisions-by-an-agent), which ask for no change. While you have some, the command panel's Here offers to send them, except with lines selected or in a conflict. Its row, run with `enter` or its key `^` (`send_open_threads`), sends at once.

The agent reads one comments file. On a review with your branch drafts beside it, that's the file with more of yours. When both have as many, it's the one new threads go to.

The status bar says how many went, the key that shows the agent's turn, and how many of yours in the other file weren't sent: `sent 5 threads to claude · ' shows its turn`. When the agent runs in dffy's own terminal, the status bar says it exited instead.

### Sending to a running session

A coding agent's session can listen for threads with `dffy comments listen` ([comments.md](comments.md#listening-dffy-comments-listen)), as every Claude Code session does with dffy's plugin ([agents.md](agents.md#claude-code)). While one listens in the viewer's working tree, the keys above send to it and start no agent. It works in its own terminal, under its own permissions, and the agent plugin isn't needed. The refusals are the same: without a working tree, and on someone else's review until it's checked out.

You can see where threads go before you press the key. The command panel and the menu say `Send to claude` in place of `Fix with agent`, and `Send open threads to claude` in place of `Send open threads to agent`. The name is the one the session listens as, or `a session` while there's one to pick. On a focused thread the status bar says `f send` in place of `f fix`.

While several listen, the label says what the session last did, as of when they last changed: `Send to claude · edited 3h ago`. An open panel or menu follows the sessions.

With several sessions listening:

1. The one you picked before gets the threads, until it ends.
2. Otherwise the only one that edited files does.
3. Otherwise a list opens, titled `send to`: the last to edit first, then the last prompted, then the newest. Each row says what it knows of the session: `claude · started 2h ago · edited 3m ago`, or `· prompted 5m ago` for one that hasn't edited.

The list works as follows:

- `enter` sends to the row it's on, and that pick holds for this viewer. A tap on a row sends to it.
- `j`/`k`, the arrows and the wheel move.
- `esc` and `q` close the list, with `nothing sent`.
- Its footer says `enter sends · j/k move · esc sends nothing`.
- A session that ends leaves the list. When none is left it closes with `the sessions stopped listening; send again`.

Sessions count an edit only when they report it, so one made through a shell may not count.

dffy takes a [checkpoint](#checkpoints), then sends. The status bar says one of these:

| Status bar | When |
|---|---|
| `sent the thread to claude` | One thread went. |
| `sent 5 threads to claude · ' shows its turn` (`sent 1 thread to claude` for one) | Your open threads went. |
| `sent 5 threads to claude, but couldn't take a checkpoint: …` | They went without a checkpoint. |
| `couldn't send to claude: …` | Nothing went, and why. |

The first two carry the same notes as for a new agent, and what told the session apart while several listen.

A session asks again after each hand-over. Until it does, for at most 1 second, it still counts as listening, and what's sent to it waits: `waiting for claude…`. Sending more meanwhile says `still sending to claude; wait`. When another viewer hands the session something while this one takes its checkpoint, this one waits for it the same way.

A session that doesn't ask again in that second gets nothing: `claude stopped listening; send again`. Sending again then goes to another session or a new agent.

Only sessions in the viewer's own working tree count, from any directory in it. A session in another worktree of the repository isn't sent to, as it would change the wrong files. A diff piped on stdin and files compared outside git have no sessions.

When dffyd goes, sessions and the viewer come back by themselves once it runs again. A pick is forgotten then, and each session's start, edits and prompts count from there.

## Staging

On uncommitted changes (plain `dffy`, `--staged`, `--unstaged`), you stage, unstage and discard lines from the viewer, as `git add -p`, `git reset -p` and `git checkout -p` do. `A` stages, `U` unstages and `D` discards. The command panel has them on the same keys, and the right-click menu on a line lists those that apply.

They act on the selection's lines: every line on the rows it spans, and in a split only those of the side it's on (`s` while selecting picks it). With nothing selected they act on the hunk of the line last tapped, else the first hunk on screen.

`D` asks first: `discard 3 lines at lines 12-14 of src/app.rs? y/n`. `y` discards the lines' unstaged changes, and any other key keeps them. The question counts only the lines that would go, those that differ from the index, and says where they are in the working-tree file. Discarding an untracked file deletes it, after asking `delete the untracked file …? y/n`. The question comes a moment after `D`. A key, click or paste in between drops it (`discard dropped`), so a `y` meant for something else never answers it.

The file's staging decides which apply. Stage and discard act on unstaged changes and unstage on staged ones, so a partly staged file takes all three. `--staged` only unstages, and `--unstaged` doesn't unstage.

Picked lines follow `git add -p`'s edits. When staging, a removed line left out stays and an added line left out isn't added. Unstaging and discarding take the change back out, so there an added line left out stays and a removed line left out isn't put back.

Plain `dffy` shows `HEAD` against the working tree, so a staged hunk stays on screen and its file says `partly staged`. `A` on it again says there's nothing to stage. `U` takes it back out of the index.

Some changes can't be staged by line: renamed, binary and conflicted files, a file whose mode or type changed, symbolic links, submodules, and a file shown as on disk because its filter failed. Neither can a file's last line be split from its missing newline at the end. `git add -p` or `git add` take those.

One runs at a time. While one runs, another says `still applying; wait`, and a selection stays for when it's done.

The status bar then says what was done (`staged 3 lines`), and the diff is read again, watch mode or not, keeping your place. `git apply` writes the change, so git must be on `PATH`. It refuses when the file changed since it was shown, and the status bar says why.

A discard never takes working-tree lines edited after the diff was shown. It's refused with `the file changed since it was shown; look again`, and the edit stays. An edit elsewhere in the file doesn't stand in the way.

## Merge conflicts

A file a merge, rebase or cherry-pick stopped on (`U`, `conflicted`) shows as its working-tree file against `HEAD`, with the conflict markers highlighted. You resolve each conflict, from `<<<<<<<` to `>>>>>>>`, in the viewer. [git.md](git.md#merge-conflicts) has how the conflicts are read and the file written.

While the file at the cursor has conflicts to resolve, `n`/`N`, `o`, `t`, `b`, `a` and `w` mean what they do here. They come ahead of their meaning elsewhere, and after a focused thread's. A search going on keeps `n`/`N` for its matches. Every other key does what it does anywhere, including `f`/`F` to leave the file. These keys are the `conflict:` table of [keys.md](keys.md#in-a-conflicted-file).

Arriving in such a file shows the keys once, with the conflict on screen and how many there are: `conflict 1/5 · o ours · t theirs · b both · w writes`. The status bar keeps `conflicts` while the cursor is in the file.

`n` and `N` go to the next and previous conflict of the file, with `conflict 2/5 · o keeps current · t takes incoming · b both` in the status bar. Past the last one that way, they go on to the next or previous change as elsewhere.

A choice applies to the conflict of the line last tapped. Without one, it applies to the conflict `n`/`N` went to while that's on screen, else the first on screen.

| Key | Choice |
|---|---|
| `o` | Keeps the current side (ours, what `HEAD` has) |
| `t` | Takes the incoming side (theirs) |
| `b` | Keeps both, the current side first |
| `a` | Takes the base, the lines both sides started from, when git wrote them (`merge.conflictStyle` `diff3` or `zdiff3`) |

The same key again takes the choice back. The status bar says what was chosen and how many are left: `conflict 2/5: incoming taken · 3 left · w writes`. The right-click menu on a conflict's line has the same choices.

Once a conflict has a choice, the file shows as what writing it would do: the diff from the working-tree file to the resolved one.

- A chosen conflict's lines, markers and all, show as removed, and the lines it keeps show as added.
- A conflict without a choice shows unchanged, markers highlighted.
- The file's counts stay those of its diff against `HEAD`. Taking the last choice back shows that diff again.

Choices live until written or until you quit. When the file changes on disk so its conflicts no longer match, they're dropped and the status bar says so.

`w` writes the file as the choices resolve it. With conflicts left without a choice it asks first, `write with 2 of 5 conflicts unchosen, markers kept? y/n`, and those keep their markers. Once every conflict is resolved, it offers `wrote src/app.rs; git add it to mark it resolved? y/n`. `y` runs `git add`, and any other key leaves the file unstaged.

Some files can't be resolved by conflict: a binary file, a symbolic link or submodule, a file whose filter failed, and a file one side deleted and the other changed. For the last, the viewer says which side deleted it: `the incoming side (theirs) deleted this file and the current side changed it: git add keeps it, git rm deletes it`. The keys say why. git resolves those (`git checkout --ours`/`--theirs`, `git add`, `git rm`).

## Panels

### The quick popup

`space` opens a small popup first. It sits at the bottom right, just above the screen's last row, so the diff stays in sight. On a narrow screen it's full width at the bottom.

It lists one row per line, in three titled groups:

1. Here's rows, under what they act on: `On this thread`, `On these lines`, `In this conflict`, `On this pull request` in the review plugin's word, else `Here`.
2. View: file view first (`File view ‹ off ›`, stepping to each version as the full panel's row does), then the layout, wrapping, syntax diff and whole files.
3. Go: finding a file, the comments panel, watching, since checkpoint once there's one, and opening a terminal.

View and Go own their rows, so Here's group leaves out what they list. They in turn leave out a row whose key a Here row takes. A screen too short for all three leaves out View.

Each row shows one key. It's the key that does the same outside the panel when there is one, such as `f` for fix with agent on a thread. Otherwise it's the panel's, such as `&` with lines selected, or `_` for file view, since `l` steps values in the panel. The popup has the full panel's keys on Here.

A row's key runs it, whether it's the one shown or the panel's. Any other entry's key runs that entry. `h`/`l` on a value and a tap work as in the full panel.

The popup opens with no row highlighted, and `space` shows the full panel on Here (`space more`). A row run by its key, moved to with `j`/`k`, or tapped is highlighted. After that `space` and `enter` run it again, a value stepping forward, and the popup stays open on the new state (`space toggles`).

`tab` shows the full panel at any time. `/` starts its search, `?` lists all keys, and `esc` closes. A setting's key the popup doesn't list shows the full panel on that setting's tab.

### The command panel

The full panel holds every setting with its state and key, and the actions, in tabs: Here, View, Files, Review, Git and Copy. Toggles without a key of their own live here: indicators, highlighting, whitespace, line numbers and theme.

Here, where the full panel opens, has the few actions that apply to what you're on:

- On a focused thread: ask an agent, fix with an agent or send it to a listening session, apply or revert its suggestion, copy it as a prompt, resolve or reopen it, and reply.
- With lines selected: comment, suggest a change, ask, fix, copy them, or copy them as a prompt. On uncommitted changes it adds stage, unstage and discard.
- In a conflict on screen: its choices, and once one is made, writing the file.
- On a review: posting it, pulling its updates and showing what changed since your last review. On the review plain `dffy` found for the branch, it adds the whole review.
- Otherwise: sending your open threads to your agent or a listening session while you have some, then showing what changed since the latest [checkpoint](#checkpoints) and taking another once one exists, then finding a file, the layout, wrapping, watching and opening a terminal.

On a thread and on a review, sending your open threads follows while you have some ([Fixing with an agent](#fixing-with-an-agent)). All keys (`?`) is last.

The other tabs list the panel's entries by kind, in the same groups as [keys.md](keys.md). A tab of several kinds titles each. View holds the layout, the diff and the display. Review holds comments, agents and the review. Git holds staging, watching and checkpoints. Copy holds copying and handing the mouse back. Entries that can't apply aren't listed: staging off uncommitted changes, the review's entries off a review, opening a review without a review plugin, and since checkpoint before there's one.

The full panel looks as `?` does. It's the same box, sized and placed on the screen as `?`'s whatever the tab holds, with the same tab strip and two footer rows.

Each row shows its keys first, in the keys' color, then its label: `o   Find file…`, `W   [x] Wrap long lines`, `s   Layout ‹ unified ›`. The key that does the same outside the panel follows the panel's, dimmed. On Here a row shows one key, as the quick popup's rows do.

`tab` and `shift+tab` switch tabs, as does a tap on a title. A tab takes one column while its rows fit the box's height, else two where the box is as wide as `?`'s two. On a narrow screen the panel takes the whole screen in one column.

A row's key runs it at once, from any tab, whether its row shows or not. When it can't run, it says why. A setting's key shows its tab with the cursor on it. `j`/`k` and `enter` run the row under the cursor. `/` searches every tab, each match with its tab's name. Searching the diff is its own `/`.

A key the diff binds too does the same thing here: `W` wraps in both, and `f` goes to the next file. The rest take keys the diff leaves free, a symbol where no letter is free: `#` line numbers, `@` hunk headers, `*` highlighting. On Here, the key a row shows from outside the panel runs it too, ahead of another tab's entry on the same letter. On a thread `r` replies and `x` resolves, where the View tab's `r` is the rendered view and its `x` more context.

Changing a setting keeps the panel open, so you can change several in a row. Actions that move somewhere else close it.

A setting with values shows as `Layout ‹ auto ›`. On its row, `h`/`l` or `←`/`→` step back and forward, as does a tap on `‹` or `›`. `enter` and the row's key step forward. On other rows `h`/`l` do nothing. Highlighting and line numbers are on `*` and `#`.

`enter` or a tap on the Theme row opens a list of every theme, dark and light grouped, with the current one marked `*`. Typing filters it (`cat` finds catppuccin). The theme under the cursor shows on the screen behind as you move. `enter` keeps it, and `esc` goes back to the theme you started from. `←`/`→` on the row, and its key `~`, step through themes without the list.

### The key list

`?` shows the keys in effect, one short label each, in seven tabs: Move, Files, View, Git, Copy, Review and General. A tab of several kinds titles each, as in [keys.md](keys.md). The tree's keys are a group of the Files tab, a thread's are a group of the Review tab ("on a thread"), and a conflict's are a group of the Git tab ("in a conflict").

`tab`, `←`/`→` or `1`–`7` switch tabs, and `/` searches all of them. Settings without a key are in the command panel. [keys.md](keys.md) has the full list.

### The comments panel

`i` turns the left panel into a list of every thread by file and gives it the keys. The list includes threads on files not in this diff. `i` again shows the files. It opens the panel when it's hidden. The panel's title says what it shows: `Comments · 12 threads · 1 open`.

Each file has a header: its folder dimmed, its name bold, and how many threads it has, dimmed, at the right end. A row per thread follows, with:

- the gutter's mark: `◆` your draft, `●` open, `○` resolved;
- the line (`:183`) in the `line-number` style;
- the author, bold, before the text, on a file's first row and where it changes;
- the first line of text its first comment renders to;
- its replies at the right end (`↩3`), or nothing without any.

One word shows when it matters. `moved`, in the `warn` style dimmed, marks a thread whose lines weren't found. `branch draft` marks a draft of the local review's file. `private` marks a comment kept here, as its heading says. A resolved thread's row is dimmed except for its line, its `moved` and its author's bold. A narrow panel leaves out the line, then the replies.

Files come in the tree's order, then those not in this diff, by path. A header of a file not in this diff says `enter opens the file`. It says `file not on disk` when the working tree doesn't have the file as the panel opens. It says `not in this diff` when there's no working tree to open it from, as for paths compared outside git. Within a file, threads with a draft in them come first, then open, outdated and resolved ones.

The other branches' threads come last, folded to one row. `b` shows or folds them. `V` on one moves its thread to the current branch, after which it shows on the diff. The other thread keys act on them too, writing in `$EDITOR` since the diff doesn't show them.

`j`/`k`, the arrows, the page keys, `g`/`G`, the wheel and a tap go from thread to thread, over the headers. The diff follows: it opens the thread's file and shows the thread there, focused, as `m` does. The keys stay in the panel. `m`/`M` or a tap on a thread in the diff move the selection too. A thread on a file not in this diff leaves nothing focused in the diff.

The thread in the diff is a preview. A folded one shows whole while it's selected. It folds again once the selection moves on, `m`/`M` or a tap focus another thread, or the panel closes. `z` on it keeps what it sets, as on any thread, and so does replying in it.

`r`, `e`, `x`, `d` (twice) and `o` act on the selected thread as on a focused one, whether or not the diff shows it. So do `a`, `s`, `f`, `y` and `A`. While a thread is selected these letters act on it rather than as they do in the diff. The status bar lists those that apply.

On a thread the diff shows, `r` and `e` open the text box there, and the diff takes the keys. On one it doesn't show, such as a thread on a file not in this diff, they write in `$VISUAL` or `$EDITOR`.

`enter` or `tab` gives the diff the keys, on the focused thread, where the same keys act on it. `enter` on a thread on a file not in this diff opens the file first. `tab` comes back to the comments. `esc` in the panel gives the diff the keys too, as it does from the tree.

`c`, the tree's key for files with comments, steps through filters: All, Open (every thread not resolved, drafts included), Drafts (threads with a draft in them) and Resolved. `C` steps back. With a filter, the title counts what it keeps and names it: `Comments · 3/12 · open`.

`/` keeps the threads whose path (fuzzily), author or text has what's typed, within the filter. `esc` clears it, then gives the diff the keys.

### The file tree

`t` shows or hides the left panel. It shows the file tree unless it shows the comments (`i`). Folders collapse, and single-child folder chains show as one row. Each file has its status letter and line counts.

Untracked files sit in their folders among the changed ones, in path order, with a dim `?`. Once a file is [opened outside the diff](#files-outside-the-diff), the diff's files go under a heading, `Changed in this diff (N)`, and the opened ones under `Not in this diff (N)` after them. Each heading counts its files and folds. The diff, `f`/`F` and the picker go through them in that order. A commit's files go under the commit instead.

In the tree, `enter` or `l` opens, `h` collapses, and `u` goes to the parent folder. `v` marks a file viewed, which dims it, `x` closes a file opened outside the diff, and `+`/`-` resize the tree. The tree follows the diff as you move between files.

### The overview

`:` shows the change as a whole, on a page in place of the tree and the diff, for you to decide whether it can go in. `:` again goes to [the outline](#the-outline), and again to the files. `esc` or `q` goes back to where you were. The command panel's Overview (`2`) goes to the page from anywhere, and back to the files from it.

At the top is whether it can go in, in a word:

| It says | When |
|---|---|
| `NOT READ YET` | No agent read the change. `R`, which has one read it, is beside it. |
| `READING` | [An agent reads it](#decisions-by-an-agent). |
| `HOLD` | Something is left to decide. |
| `FAILING` | A check of the review's CI fails. |
| `READY` | An agent had in its prompt or opened every file but docs, lock files and binary ones, nothing is left to decide, to fix or to be answered, the review's CI passes, and its host doesn't say that it can't be merged, unless all it waits for is your approval, which the page says then ([all it takes](plugins.md#summing-up-a-change)). |
| `YOUR CALL` | Nothing is left to decide, but dffy can't say that it's ready. Beside the list is why, such as that no CI ran on it: uncommitted changes, a branch with no review, or a host that reports none. |
| `OUT OF DATE` | The review shown has newer commits on its host than the code shown, as [its plugin pushed](#keeping-up): `PR #7 has 3 new commits · p updates`. The count is there when git can tell, as of commits already in the clone, and else it says `new commits`. It stands in for any of the others but `READING`, and the rest of the page stays as it was. `p` updates the review. Nothing updates it on its own. Your changes, as plain `dffy` shows them on a branch's review, are never out of date. |

At the right of it is what the review's CI says, how many files the agent had whole in its prompt apart from how many more it opened (`146 files in the prompt · 31 more opened`, and `3 not read` for those it neither had nor opened), and what it wasn't to read (`2 docs left out`). That a file was in the prompt doesn't say that it was read. Right under it is what went wrong with the last run, if something did: why it failed, what it said that dffy couldn't read, or that dffy-agent is older than dffy. Under it is what the change is: the agent's sentence, or else a review's title or a commit's message.

Before an agent reads it, the list has four groups:

- `SURE` is what dffy can tell from the change itself, such as a table dropped or a dependency added, what the review's CI says unless the headline shows it, and the size.
- `NEW POWERS` is what the code can do now that dffy is sure of too: a host it talks to, a program it runs, files it deletes, a safety check it turns off, a key that's written out. What no other code in the repository does comes first, and says so: `talks to api.example.com, a first here`.
- `WORTH A LOOK` is what may be nothing, such as tests that look removed, errors thrown away or places that can crash. The same thing can be sure in one language and worth a look in another.
- `NOT KNOWN` is what only someone who reads it can say, and the files dffy couldn't read. With no CI on a review's host, it says `whether it works: no CI ran on this`.

Each fact comes from what the files say, their syntax and the rules of the languages and tools they're for, never from a word in a name. `Dependencies` is a package manager's manifest or lock file, by the name the tool reads, such as `Cargo.toml` or `package-lock.json`. A table dropped, changed or added, and rows deleted, are the statements of SQL that a migration tool runs, by where the tool keeps it or what it says at its top: golang-migrate's `*.up.sql`, Flyway's `V1__*.sql`, Prisma's `migrations/*/migration.sql`, Diesel's `migrations/*/up.sql`, sqlx's `migrations/<version>_*.sql`, and goose's, dbmate's, sql-migrate's and Liquibase's markers. Other SQL, such as a test's seed, says nothing of a database. A test is where the tool that runs it looks for it, such as Go's `_test.go`, Jest's `.test.` and `__tests__`, pytest's `test_*.py`, Cargo's `tests` and RSpec's `spec`. Generated code is what says so at its top, as Go's `// Code generated … DO NOT EDIT.` and `@generated` do, or what a generator names as its own, such as protoc's `.pb.go`, and vendored code is under `vendor` or `node_modules`. A few are taken by a name no tool defines, as nothing else tells them: Rust's `tests.rs`, the module of a parent's `#[cfg(test)] mod tests;`, C and C++'s `*_test` and `*_unittest`, googletest's custom, `third_party`, where Bazel's and Chromium's guides keep others' code, and minified `.min.js` and `.min.css`.

`Contract` is what pins what others rely on, a line with its files: `Contract  2 files  api/store.proto, …/agent-protocol/messages.json`. Each file counts at the first line that changes:

- A description in a format made for one: a `.proto`, a `.thrift`, an Avro `.avsc`, a GraphQL file that defines types, and JSON or YAML whose top has an `openapi`, `swagger` or `asyncapi` key that gives the format's version, or a `$schema` that's JSON Schema's. Not one under `vendor`, `node_modules` or `third_party`, nor where tests are kept.
- JSON or JSON Lines kept where tests are, that a test reads: a file with tests names it by its path, as `fixtures/messages.json`.
- What other packages see of one, by its language's rules. Lines with `pub` at the top of a Rust crate's `src/lib.rs`, or of the root of a module it declares `pub mod`, and what a `pub use` lists. Lines with `export` in a file that a JavaScript package's `package.json` names as its `main`, `module`, `types` or `exports`, where that file is in the repository rather than built. A Rust or JavaScript package counts unless its manifest says `publish = false` or `"private": true`. Go's capitalized names don't count: most packages that see them are the same program's.

It's worth a look, as an example's and a test's descriptions are descriptions too, and nothing in them says whose they are. What a test reads and what Rust and JavaScript packages export are known once all the code is read.

`Untested` under `WORTH A LOOK` counts the new or changed functions that no test names, of all the tests in the repository, inline Rust test modules among them: `3 new functions no test calls directly`, each its own place. Left out are tests, Cargo's examples, `main`, functions of one line, what runs without being named, such as a trait's methods, and a function that a test reaches only through code of its own file. It's known once all the code is read. They're in the order to look at them: those that other files' changed code uses first, then those with a new power in them, then the longest. The details list the first 5 under the line, each by name with its file and line, for `enter` to open, and how many more there are: `… and 198 more`.

With a line of the first three selected, every place it counts is beside it, with the code of one. `l` goes into those, `j` and `k` through them, and `h` back out.

Once an agent did, the list has [what there is to decide](#decisions-by-an-agent) first, and under it the four groups, which `j` goes into from the last decision. Where the list has no room for all of them, they're one line, `▸ what dffy is sure of: 9 facts`, with what of them is bad news under it, such as tests removed or skipped, checks turned off and keys written out. `enter` or a click opens it, and `h` closes it. When it raised nothing, the list says that it read it, how often, and what it had in its prompt and opened (`claude read it twice · nothing raised`, then `146 files in the prompt · 31 more opened`), which the headline doesn't say then, and under that the four groups as before it read it. Beside the decision selected is its code as the diff shows it, with the lines that change marked. With nothing selected, at the top, the map is there. `esc` on a decision or a fact selects the top again, as `k` from the first decision does, and the decision's keys say so: `esc map`. A screen that isn't wide has the two one above the other, and one that's small too shows the list alone: `l` opens the code, and `h` goes back.

| Key | Does |
|---|---|
| `j` `k` | Go through the list: the decisions, then what dffy is sure of |
| `a` | Accept the decision |
| `f` | Have it fixed: it becomes a thread for your agent, or your comment on it does. Once the fix is sent, add a follow-up |
| `c` | Comment on it. On a review, ask its author about it, in a draft with the words the page shows, and once that's posted, reply. On your own work or a review that's yours, a comment of yours on its code, and again another |
| `e` | Edit what you wrote on it that can still change, as on a thread: your draft not posted, your comment, or your words in a fix not sent. With none of them, the diff's `e` |
| `A` | Ask your agent about it, in a thread on its code. It answers there and edits nothing |
| `F` | On a review no agent can fix here, suggest a fix: your words, and the change your agent writes, in a draft |
| `u` | Undo what you decided about it, or remove what you wrote that hasn't left your machine: your comment, the last of several, or a follow-up not sent yet |
| `J` `K` | Scroll its code, as `ctrl+d` `ctrl+u` do |
| `n` `N` | Open the next place of its code, or the one before, as the diff's keys for the next change and the one before. The others stay where they are, a line each. Past the last it's the first again, and the status bar says so |
| `enter` `l` | Open its code in the diff, or at the top, go to the map. At the top `enter` does what the headline says, if it says something to do: has an agent read the change, or with nothing left, what's next |
| `h` | Go back to the list |
| `tab` | Turn to the details, and back |
| `R` | Have an agent read the change |
| `x` | Stop the agent reading it, keeping what it found until then |
| `y` | Copy the map as Markdown for a pull request's description ([the details](#the-details)) |
| `m` | Draw the map across the whole page, over the rest ([the details](#the-details)). `esc` goes back |
| `esc` `q` | Go back to where you were. `esc` on a decision or a fact first selects the top, which has the map. An agent that reads the change goes on |

These are the [`overview:` keys](keys.md#on-the-overview). A click selects, and a second one opens. In a decision's pane a click on a key, or on what it does, presses it, and one on a place of its code that's a line opens that place. `backspace` in what that opened comes back to the page, where you left it.

#### The details

`tab` turns the page to all else that dffy knows of the change. From the top, as far as there's something to say:

- **What it is.** The agent's summary, else, under `THE AUTHORS SAY`, a review's title and description with its name beside that, a commit's message, or the subjects of several commits, the oldest first. A description is drawn as its Markdown renders: a blank row between paragraphs, inline code in the color comments give it, list items under their bullets, code blocks line by line. One without room for all of it ends at a sentence, and `12 more lines` opens the rest. After a summary, `what its authors say` opens both. Under it is whose it is and what it took: `took 2m 10s · 3 agents · 61 turns · 2.1M tokens · first decision after 38s`. The turns and the tokens are there when the agent says them. Where every agent ran on an API key, what that was charged follows the tokens: `$0.84 at API prices`. Of a login to a plan, no amount shows.
- **You asked.** [What you asked your coding agent for](asked.md), up to three of the prompts. `E` edits it, or writes it down when nothing was kept. What you write that can't be kept stays in a file, which the status bar names. The first time prompts show in a repository, a line says how they're kept.
- **Look at.** The parts and files to read yourself, at most 10, [worked out from the code](architecture.md#overview): files with declarations that changed where no build tells who relies on them or code that changed silently, new parts, large new files, those marked as generated too, code no test reaches, and the files whose code changes most. Each has how many of its lines change and, under that, why it's there, the strongest reason first. A file that's there only as it changes most gives a stronger reason when dffy has one, that other files use what changed in it, a new power in it, functions in it that no test reaches, or else the new functions in it that no test calls directly, as worth a look counts them, and goes last when it has none. How many files or functions use what changed in it is worded as what could break words it, both in one reason where it has both: `used by 23 functions and in 3 files`. Files named alike in the list are named by as many of their folders as tell them apart (`tui/overview/places.rs`, `src/overview/places.rs`). `v` marks one as looked at, and it goes to the end, dimmed. The mark is kept until that code changes.
- **Could break.** The functions and types the change edits or removes, at most 5: the old declaration above the new one with what differs in color, or `same signature, new body` for one whose code changed and whose declaration didn't. What no build checks the uses of comes first, then what other files use, the most used first, matched by name, then the rest. The heading counts what's listed, and how many of it other files use. Beside each is how many other files use it (`used in 3 files`): of a declaration those whose changed code does, and of code that changed silently any that does. One that only its own file uses says by how many functions there (`used by 6 functions in its file`), and one seen nowhere else says the file it's in. Of a function whose code changed along with what's around it, such as the comment above it, it says `its code changed`, as dffy doesn't tell its body from the rest then. `N more` opens the outline.
- **Sure**, **New powers** and **Worth a look.** What the list has, under the decisions or alone, but for what could break, which is listed apart. `enter` goes to the first place that a line counts.
- **Its size.** The lines of code, of tests, and of docs and other files, sorted by each file's path and name alone as in the outline, and how much of the code is in new files. Under it is what else the change touches that matters however few its lines, by the names that the tools that read those files give them: `Also changes 2 package manifest or lock files`.
- **Map.** The parts of the code that change, and which import which. A part is a folder or a module, such as `outline.rs` with `outline/`. Its box is a line: its name, which is what the agent that read the change calls it or else its folder, and its lines (`~ Secrets and frontends +630 -398`). An import that's gone is a dotted arrow, and where the map has one the legend says so, `┄ import removed`, when there's room for all of it. With a part selected, its arrows stand out from the others, and under the map is the rest of it: its folder where an agent named it, how many definitions it edits or removes in files that were there, how much of it the agents read, what an agent says the change does there, and what it imports and what imports it. The map shows only when a part or an import between two of them is new or gone, an agent says what the parts are, or it's a piece's, as otherwise it says nothing of the change. Where it would be on the page, it then says why there's none. A change with no code says so, unless some of its files are in no language dffy knows, which may be code: then it names their extensions, those of the most files first, `No map: dffy doesn't read .vue or .svelte yet`. Where there's no room to draw it, the parts are listed, with what each now imports. Beside the decisions the list then ends `too many parts to draw here · m opens the map`. `m` (`show_map`), on either page, draws the map across the whole page, over the rest, its boxes selected as in its pane, and `esc` goes back. Where even the whole page has no room for it, the parts are listed there, under `too many parts to draw, even across the page`. `y`, anywhere on the page, copies it as Markdown for a pull request's description: a Mermaid flowchart, which code hosts such as GitHub draw, with each part by its folder's name with its lines and whether it's new or removed, and the arrows as the map has them. It's there once every file is read, and not for two paths compared outside git, where which imports which isn't known.

They're made for the screen. What you decide by comes first, through the places to look at, and gives up rows to fit on the first screen. The rest may be below it, and the title says so (`more below`). From 160 columns on, the map and what could break are beside the rest.

| Key | Does |
|---|---|
| `j` `k` | Go through the entries: the checks, the places to look at, what could break and the parts |
| `↑` `↓` `←` `→` | Go between the map's boxes by where they are, and else as `j` and `k` do. `←` and `→` also cross to the map and back where it's beside the rest |
| `g` `G` | Go to the first or the last entry |
| `enter` `l` | Open the one selected |
| `v` | Mark the place selected as looked at, or not any more |
| `m` | Draw the map across the whole page, over the rest. `esc` goes back |
| `E` | Edit what you asked for, in `$EDITOR` |
| `tab` `esc` | Turn back to the list |

`enter` on a declaration opens the outline on it, with the diff at its lines. On a part, it opens the outline on that part's files alone: the panel's title is the way there (`Overview › tui/tree`), `f`/`F` and `n`/`N` keep to it, and `esc` there lifts that. On a file it opens the outline on the file. `backspace` comes back to the overview, on the entry you left, and so does a click on `Overview` in the title. The status bar says so first (`backspace overview`) for as long as there's an overview to come back to. In the diff after a jump it says `backspace back`, as the key goes back over the jump before that.

- The size and the parts show at once. The rest shows once every file is read, and until then its place is kept and the title says how far that is (`reading 24 of 117 files`). The places to look at come last, as they take the code that the change leaves alone too. In a working tree with over 4,000 files or 32MB of code that isn't read, and the places are told without it.
- Watch mode keeps it up to date in place, the selection where it was. From when a file changes until all that changed is read again, nothing that was said of the code is said of it still: the checks are `checking that it still holds`, and the page says that what changed is checked.
- The command panel and `?` open over it, and its settings apply. A key for the diff, such as `D`, says that it is.
- Under the size, a line counts the files that are too large to read, or in conflict. The rest of the page leaves them out.
- The map's arrows are the code's imports, never names that match. They aren't known of two paths compared outside git, and the map says so.
- A piped diff has only its hunks, so it has no overview and no outline, and `:` says so.

#### Decisions by an agent

Experimental. `R` on the page, or the command panel's Read the change with AI, has a coding agent read the whole change and say what a person must decide before it goes in, at most seven things. It also says in a sentence what the change is, and what to call each part of the map. It goes through the agent plugin, as [asking an agent](#asking-an-agent) does: the `agent` setting picks the agent, which runs read-only. Without the plugin the page says so.

A run costs what the agent charges and sends it your code, so it's asked about first, saying what leaves your machine: `enter: sends the change's 61 files twice to claude, in a few minutes`. A file a tool keeps credentials in by its name for it, such as `.npmrc` or an SSH key, isn't in the copy of a change the agent reads, and the question counts those: `apart from 2 credential files`. Where the agent reads your working tree, which has them, it's asked not to open them, and the question says that instead: `asked not to open 2 credential files`. A file found holding a key is known only as the run starts, so the question doesn't count it, and it's held back the same way. It's read twice, by agents that know nothing of each other, so a run costs about twice what one read would. `enter` starts it, and any other key doesn't. Once one ran on the diff, the question says how long that took: `last time: 2m 10s`. With `agent-model` or `agent-effort` in the [config](config.md), which has the agent use a model that's faster or costs less, that's after the agent's name: `claude · sonnet`. A large change is read by several agents at once, and the question says up to how many may run. Of a change that isn't your working tree's, which may be a stranger's, it says what the agent can still do too, such as that it runs your own hooks. An `enter` held down, or pressed again within a second, leaves the question open. [What it's sent](plugins.md#summing-up-a-change) has what the review's CI says, what you asked for, and the project's rules, its `AGENTS.md` or `CLAUDE.md` as it was before the change, too. Pressed before the lines are counted, the key waits for that and then asks, unless another key comes first. Nothing asks but the key, and `enter` at the top of the page while it says `NOT READ YET`.

A change that's more than one run reads, over about 31,000 changed lines to read, is read in pieces. The page lists them, in the order to read them, each after the parts of the map it imports, with its lines of code and whether it's `READY`, on `HOLD` with how many decisions, `reading…` or `not read yet`:

```
 4 PIECES   85,390 lines, too big to review as one · in order, the first first

 ▸ 1  rest of dffy-core, dffy-core/overview    16,404   READY
        3 new powers · contract 2 · 41 untested
   2  review/groups, dffy-graph, tui/overview  17,746   HOLD  3 decisions
        1 new power · 1 test removed · 88 untested
   3  rest of tui, rest of dffy                 16,502   not read yet
        2 new powers · 74 untested · a read: about 6m
   4  plugins                                    3,736   not read yet
        1 new power · 12 untested · a read: about 2m

   tests 28,240 · docs 1,163 · other files 1,599 — each read with the code it's by
```

Under each piece is what matters most of what dffy is sure of in its files, or finds worth a look, before anyone reads it, at most four: what dffy is sure of first, and of those new powers, tests removed, the files that pin a contract, functions no test names, and tables dropped, in that order. After that is how long a read of it would take, where earlier runs in this repository say: what they took for each changed line they read, for the piece's lines, read twice as each run is. As readers read side by side, the time goes by the lines each reader has. The details say what that comes from in a line under the size, `a read takes about 3 min per 1,000 lines (2 runs here)`, with what a run is charged at API prices before the count of runs when earlier runs were on an API key. Without an earlier run that says, nothing is said.

A piece is named by the parts of the map it has, and a part too large for one piece by its folders after a dot (`tui · app, overview`). Tests, docs and other files go with the code they're by. `enter` opens a piece's decisions, the page as it is for a change that one run reads, with the piece in its title, and `esc` goes back to the list. What dffy is sure of there, and its size, are of the piece's files alone. The CI is of the whole change and says so. The map has every part, those of other pieces dimmed, so the arrows to them show. `R` on the list reads the next piece that wasn't, asking first, and the question names it: `enter: sends piece 2 of 4, 78 files, twice to claude`. On a piece's page with nothing left to decide, while other pieces aren't ready, what's next is the list of them, and `enter` at the top goes there. The list's headline sums the pieces up, the worst first: `OUT OF DATE` when the review has newer commits, `FAILING` when the review's CI fails, `HOLD` with the decisions left in all of them, `N PIECES` while one isn't read or changed since, then `READY` once every piece is, and else `YOUR CALL`. The change is `READY` once every piece is, and the outline's `` ` `` waits until you're back on the list. Each piece is kept by its files, so one whose files are the same keeps what was decided of it, and whether it's ready, after new commits: a piece that was read keeps those of its files still changed while they fit, new files joining the piece their part is in, and only what no longer fits is split again. A piece that gained or lost files keeps what was read of it, its decisions and what you decided of them, when it still has at least three quarters of the files that were read and those hold at least three quarters of its lines to read. A decision whose code changed since says so. A range is kept by the revisions as you typed them, so `main..topic` is the same change after a push, and `v1..v2` another than `v3..v4`. One whose files changed since, or that the split gave files of another piece, says `changed since read`, the headline says how many did (`2 of 4 pieces changed since read`), and `R` reads those first. All of a change's pieces count as one of the 20 diffs kept, and when a run would let go of what's kept of older changes, the question says so: `drops kept results of 2 older changes`. A change that one run reads has no pieces.

While the agent reads, the top of the page says for how long it has, and once it has said nothing for half a minute, that too. When several do, it says how many files were in their prompts and how many more they opened so far (`12 files in the prompt · 3 more opened, of 95`), and the map, under it, what's left of the part selected, or `done`. Decisions show as it finds them, each at the foot of the list, to decide on at once. At the end they're put in order. `x` (`stop_agent`) on the page stops it, and what it found until then stays: the page's foot says `x stops it`. `esc` goes back as it does with no read. Leaving the page lets it go on, the status bar saying so, and `ctrl+x` stops it in the left panel and in the diff. The status bar says too that nothing was heard for long. Quitting meanwhile takes a second `q`, and keeps what the agent said so far. When it fails, the page and the status bar say why, and an answer there was stays. It's one run at a time, with [the groups](#groups-by-an-agent): while those are sorted, `R` says so.

A decision is what's at stake in a word or two, and what happens. Beside it, from the top, are all that it says, which reads raised it and whether it can be undone (`raised by one read · can't be undone`), what to see in its code, what happens if it goes in as is, what its author would be asked, and its keys, which always show. Its keys keep to one row: where what each does doesn't fit in full, all of them say it short (`a accept  f change  c comment  A ask`), and only where even that doesn't fit do they take more rows. Its code takes the rows left under them: its places in the order the agent gave them, the first open and the others a line each (`▸ src/flags.rs:2`), with which is open over them where there's room: `place 2 of 3 · n next · N previous`. `n` and `N`, or a click on one, open another where it is. A click on a line of the code open opens that line in the diff. Once both reads of its files said all they would, it says too which raised it: `raised by both reads`, or `raised by one read`, which goes after those both raised. Where the two say the opposite of the same code it's one decision, `the reads disagree`, with what each says, to decide as any other. One that shows what was raised again in other words lists that after its reads, under `also raised as:`. The line under what the change is that says how many there were, `2 decisions merged into others`, and how many the agent raised and then took back as it read on, `1 decision withdrawn by claude`, comes first in the list: `enter` or a click lists each merged one beside it with the decision it went into, which `enter` or a click on one selects, and under them each one withdrawn. Each key that decides it goes on to the next decision left:

- `a` accepts it.
- `f` opens a box under it, `what should change?`, for what you want your coding agent to do, in your own words. `enter` makes it a thread on its code, kept local, as the box says, `enter makes it a fix for your agent · S sends it`: what the agent said, what happens if it goes in as is and what to see in its code, under the agent's name, then what you wrote, under yours. Only your words are under your name, so that the agent it's handed to takes them as what to do, and the rest, which may come of what a stranger wrote, as what it's about. Nothing is handed over yet, and the decision says when it will be: `● to be fixed · goes to your agent once you're done here · S sends it now`, on a narrow page `● to be fixed · S sends it now`. It's done once that code changes. Left empty, the box makes a thread of the agent's words alone, under its name, for a decision it says to fix. For one that only you can decide, the agent said nothing of what to do, so the box left empty keeps nothing, as any box of a decision's does, and says so: `nothing written; nothing kept`. The pane shows your words under what the decision says, `your fix for claude: …`, and `e` opens them in the box to edit, `enter saves your edit · esc keeps it as it was`, the same thread changed. `f` again makes no other fix, and says so. Once the fix is sent, `f` adds a follow-up in its thread instead, `enter adds it to the fix as a follow-up · S sends it`, and the fix waits to be sent again with it, its thread opened again if it was resolved. `u` then removes the last follow-up not sent, never what was: the agent may be at work on that. On a decision with a comment of yours (`c`, below), `f` opens no box: the comment's thread becomes the fix, your words in it as they are, and waits to be sent as any fix does. The status bar says so: `your comment goes to claude as the fix · S sends`. Taking that fix back takes the comment with it. On a change that isn't checked out, an agent has no tree to fix it in, and the key says so. A review whose head is the commit checked out is fixed in your working tree, as a branch is. Of a checkout behind or ahead of the review's head, the key says which: `the checkout is ahead of PR #7: push, or p updates the review`.
- `F`, on a review that isn't checked out here, suggests a fix: it opens the box, `what should change?`, for your words, and `enter` makes them a draft of yours on the decision's code. Your agent then writes the lines that go in place of that code, reading nothing of your working tree, as it's given the thread and its lines, and they go in the draft as its suggestion, under your words. It posts with your review. Lines that aren't a change of that code, the same lines or none, aren't put in, and the draft says so.
- `c`, on a review, opens the box with the question to the author, for you to change: `enter` makes it a draft of yours on its code that posts with your review, as the box says, `enter drafts it to the author · it posts with your review`. The agent may have read what a stranger wrote for it, so what a code host would act on is in its question as code. Where there's room, the page shows the question before `c` too. The pane shows your draft, all of it, under what the decision says, `your question to the author: …`, and `e` opens it to edit, as on a thread, the same draft changed: `enter saves your edit · esc keeps it as it was`. `c` only adds, so until it's posted it says that `e` edits it. Once it's posted, what's posted is the host's, so there's nothing to edit and `c` adds a reply to it that posts with your review, and the box says so: `enter adds a reply to what you posted · it posts with your review`. A suggested fix (`F`) is edited the same way, its suggested lines left as they are.

Two keys leave the decision open, and the selection where it is:

- `c`, on your own work, opens the box, `what's your comment?`, and `enter` makes it a thread on its code, kept local: what the agent said under its name, then your comment under yours. Nothing is fixed, and nothing goes to your agent. The box says so before, `enter keeps it as a comment · f makes it a fix for claude`, and the status bar after, `comment kept · f makes it a fix for claude`. Where an agent can't fix it, neither says the part after `·`. The decision's pane shows the comment under what the decision says, `your comment: …`, and its keys start with `f make your comment the fix`. `e` opens the comment to edit, as a draft to the author is, and `c` adds another, which the pane shows from then on. On a review that's yours, as its plugin says (`yours` in [the session](plugins.md#the-session)), there's no other author to ask, so `c` is a comment as on your own work, and there's no `F`.
- `A` opens the box, `what to ask your agent?`, and `enter` asks your agent through the agent plugin, as [asking an agent](#asking-an-agent) does, in a thread on its code made as a comment is. It answers in that thread, read-only, to help you decide: why it's a risk or isn't, what it would do, and whether there's a simpler way. It edits nothing. It runs in your working tree where that's a side of the change or has its code checked out, and else in a private copy of the change, as an agent that reads the change does, told to read nothing outside it. `enter` on the decision opens its code in the diff, where the thread is. On a review the thread is kept local too. The pane shows your last question under what the decision says, `your question to claude: …`, while its thread is open, whatever the decision stands at.

Neither a comment nor a question asks for a change, so neither is among [your open threads](#every-open-thread-at-once) that `h` hands over, whatever is written in it later. A comment that `f` made the fix is a fix like any other.

What you wrote on a decision shows whole under what it says, cut with `…` only where the pane has no room for it and the keys. Where a decision stands is said in words on a row of its own above its keys, dimmed, so it never passes for a key: `✓ accepted`, `● to be fixed · S sends it now`, `● sent to claude · 18:14`, `● asked the author · draft, not posted yet`, or `posted`. In the list it's beside what's at stake: `Existing users  ● asked the author · A flag…`. Its keys are those that act on it as it stands, and no others: an open one has those above, and with your comment `u remove your comment`, one accepted `u undo`, one to be fixed `e edit your fix` and `u undo`, one sent `f add a follow-up`, and with a follow-up not sent yet `● sent · a follow-up to send`, `e edit your fix` and `u remove your follow-up`, one asked of its author `e edit your question` and `u undo`, or `c reply to the author` once it's posted. `e` shows only where there's something of yours to edit; elsewhere it's the diff's `e`, as on the rest of the page. `u` shows only while it can take it back, that is until it's posted, sent or answered in. A key it doesn't take says why in the status bar, such as `it's accepted: u takes that back`. On a review that's yours whose head isn't checked out, `f` says why in words in place of its key, `f needs PR #8's head checked out`, or of a checkout ahead of it, `f needs PR #8's head: push, or p updates`.

On a review that's yours, a draft to the author kept from before it was known to be yours, not posted yet, can be its fix: `f make your question the fix` makes it one, your words as they are, kept local so it never posts, and it goes with `S` as any fix does. While fixes wait, the status bar tells the drafts that post with your review apart from them, as they go to your agent instead: `PR #8 · 4 threads · 2 drafts post with your review · 1 fix · S sends`.

In the box, `alt+enter` and `ctrl+j` start a new line and `esc` closes it with nothing decided, or of an edit, with what you wrote as it was. A new box left empty, or all spaces, keeps nothing (`nothing written; nothing kept`), but for a fix of the agent's words alone, above. An edit saved empty removes what it edits, as `u` does: `your comment removed`, `your question removed`, `your fix removed`. Of a text longer than the box, it says how many rows are above or below. Where the page has no room for the box beside the list, it covers the list.

A key is for the decision that was on screen: one that the agent took back or said otherwise just then isn't decided on.

What's decided goes to the end of the list, dimmed, until its code changes: then it's left again. With none left, the top of the page says what's next, and `enter` there does it: sends what's to fix to [a session that listens or your agent](#review-your-agents-work), posts your questions, opens the dialog that posts a review, on approving it if it's `READY`, or opens a terminal to commit.

While fixes wait to be sent, the top of the page says how many, while an agent reads too: `2 fixes to send · S sends now`. `S` sends them before you're done, the same way `enter` does at the end, to the same session or agent, the list of sessions opening where that isn't clear. Once a session or the agent has them, each decision says to whom and when, `● sent to claude · 18:14`, and keeps saying so in the next viewer, until its code changes. `u` takes a fix back only until it's sent; after, it says `it was sent to claude already`. Fixes sent aren't what's next at the end. A fix counts as sent however its thread went, with the page closed too: from its thread in the diff, or with [every open thread of yours](#every-open-thread-at-once), which has those with your words but not one of the agent's words alone.

When the code changes, the top of the page says how many files did since the agent read it, and a decision whose code changed says so. One whose code is gone from the change, removed or rewritten, no longer applies, and neither does one of an earlier read that the next read drops as its code is gone. They're in a fold at the foot of the list, `▸ 2 no longer apply: their code changed`, closed until `enter`, `l` or a click opens it (`h` closes it again), each listed once however many reads raised it, by its title, whatever its case and spaces, or its places. They hold nothing back and have no keys; the one selected shows all it said and its places, and a click on one opens it in the diff, as `enter` does the first of them, or the one clicked last. `R` asks again, and what you decided holds for what's raised again of the same code in the same words. One that's raised in others says what you decided it as, and one that isn't raised again says so: both are yours to decide. The map says of which parts it wasn't given or didn't open every file.

The answers for the last 20 diffs are kept in the repository's git directory (`dffy/summaries.json`), and what you decided beside them (`dffy/decided.json`). They come back as the page opens on the same diff. An answer that your dffy didn't get, as in a copy of somebody's repository, shows too, but never as `READY`.

### The outline

`:` in the overview turns the tree into an outline of the change, and `:` again turns it back. `1` goes to the outline at once, from the files or the overview, and back to the files from it. It shows the tree if it was hidden and gives it the keys, on the file shown, or at the top when that one is in a folded group. The outline isn't remembered: the next run starts with the files.

The code comes first, in the tree's order with its folders. Three groups follow, folded: `Tests (4)`, `Docs (2)` and `Other files (3)`, sorted by each file's path and name alone. Tests hold fixtures and benchmarks too, and other files are configuration, data and files in no language dffy knows. [Files opened outside the diff](#files-outside-the-diff) come last, as in the tree.

Each code file and test counts the functions, types and other definitions it changes, in place of its lines: `A2  M1  D1` is two new, one changed and one removed. Those that only moved aren't counted, unless they're all there is (`»3`). A file that changes none, such as one where only imports change, counts its lines as in the tree. A dim `–` stands for a file dffy couldn't outline.

`l`, `→`, `enter` or a tap on a file opens it to what it changes, and again closes it, as on a folder; the diff shows the file either way, and `tab` gives it the keys. `h` or `←` closes the file from any of its rows, but on an open `▼` row under it, or a row under that, it closes only what's under that `▼` row, and goes to it. A file that changes no definitions doesn't open: `l` goes to the diff.

An open file lists first the definitions whose declaration changed, those removed, and new ones that other changed files use. A file the diff adds lists first what it gives other files: what they use, and what its language exports, such as Rust's `pub`, a script's `export` and Go's capitalized names. The rest is under one row, `▶ 4 more`, or in a new file `▶ 4 used only here`, which opens the same way. When nothing would be listed before it, the rest shows at once. A file of code's own tests come after its code, under one row that counts them and names those removed in the removed color: `▶ tests: 2 added, 1 changed, 1 removed: the old check runs`. They're what its language marks as tests there, Rust's `#[test]` and `#[cfg(test)]` and a module named `tests` or `test` in any language, with what only tests use. In Go, Python, JavaScript, TypeScript, Java, Kotlin, C#, Swift, Ruby, PHP and Elixir, tests live in files of their own, under the Tests group. A test named by a sentence in snake_case or camelCase shows it with spaces: `a check of the code is listed`. Members are under their type, or have its name dimmed beside theirs where it isn't above them. Each row starts with how the definition changed:

| Mark | Means |
|---|---|
| `A` | New |
| `D` | Removed |
| `M` | Its declaration changed |
| `b` | Only its body changed |
| `m` | Changed, where the language doesn't tell a body apart, or it's a comment above it, a value or a type's own lines |
| `»` | Moved: the diff removes its code in one place and adds the same in another, which the row names (`to b.rs:40`, `from line 12`) |
| `·` | It's listed for the members under it, or it's `other lines`, those changed outside every definition |

Above the rows, in a panel of 12 rows or more, a line says what the marks mean, the rarest first, as far as there's room: `b body m changed M declaration`.

A row also says how much of the changed code uses the definition, each user a definition or a file's lines outside them, then names as many as fit, other files' first: `A early_flags ← 2 uses: main, Config::load`. The status bar has the whole list for the row selected: `used by main, Config::load`. That's the code on added lines, and for a definition whose declaration changed or that's removed, the calls that changed functions keep too.

A use is told by its language's rules, as [go to definition](#go-to-definition) reads them, before any name is matched:

- Code uses only what it can name: Rust's private items in their module, `pub(super)` and `pub(crate)` where they reach, Go's lowercase names in their package, a module script's names in their file unless it exports them, a `private` member and C's `static` in their file.
- A Rust macro's call, `name!`, calls no function, a module is named only in a path, and a closure a function declares is what its name calls there.
- An import, a path (`crate::a::B`, `Type::f`), `self.` and `this.` name the definition they lead to, through re-exports of the diff's files, in Rust, JavaScript, TypeScript, Python, Go, Java and Kotlin. A name written alone that nothing imports is its own file's, or in Go its package's, and one reached through a value is no file's top-level definition.

What these leave open, such as a method called on a value whose type isn't written there, is matched by name, so it may be another definition's. A row counts those as maybes and lists them after the others, each with a `?`: `A open_all ← 2 uses, 1 maybe: exact, ?guess`. The status bar names them after `by name:`: `used by exact · by name: guess`. A name that other changes have too, that such a use may mean, says how many, `← name shared with 2 others in this change`, in place of who uses it, and one in too many places to read says that. A test, or a module of tests, says nothing of a name it shares: code doesn't name those. A removed definition says when changed code still names it.

`K` on a definition's row goes to it and lists the lines using it in the whole repository, in [go to definition](#go-to-definition)'s peek. For a removed definition those are the newer version's, which still use it. The name is looked up as code writes it, so `save!` as `save`. One that code has no name for, such as an operator, says so.

Moving onto a row shows it in the diff, a removed definition on the older version, and opens the gap that hides it. The diff moves and the selection stays, as long as the diff is in that file. `enter` or a click goes there, and `backspace` comes back. `v` on a row marks its file viewed.

When a file changes, as in watch mode, its rows are read again and the selection stays on its definition. When that's gone it goes to the file. Moving onto a row read before the file changed goes to its definition once the rows are read again. A row says so when a file has no outline (`no outline for this language`, `binary, no outline`, `too large to outline`, `too slow to parse`, `conflicted, no outline yet`), or may miss changes because its newer version, unlike its older one, has code that doesn't parse (`some code doesn't parse`).

`f`/`F` and `n`/`N` go through the diff's files in the diff's order, the folded groups included, and `/` filters the outline's files by path.

- Files are read as they come on screen, so a large diff opens at once. The rest are read in the background for what they use, and the title says how far that is (`reading uses 24%`). Until it's done, what rows say of uses may be missing some, and a file you opened keeps the rows it has unless you open it again.
- A commit (`dffy show`) has its code under its row and the groups after it.
- The outline takes the place of [all files](#all-files), which come back when it's turned off, and turning on all files turns it off.
- A piped diff has only its hunks, a piped log's commits included, so it has no outline.

### Groups by an agent

Experimental. `` ` ``, or the command panel's Sort outline with AI, has a coding agent sort the outline's changes into groups, order the groups by risk, explain each, and say what problems it found. It goes through the agent plugin, as [asking an agent](#asking-an-agent) does: the `agent` setting picks the agent, which runs read-only, and nothing is edited. Without the plugin the status bar says so.

A run costs what the agent charges and sends it your code, so it's asked about first: `sort? enter sends 4 files' code to claude (+120 -34) · esc keeps`. `enter` starts it, and any other key keeps the code here. The agent has no name there until one has run. Only `` ` `` on a diff without groups and `enter` on the groups' first row ask. Opening the outline, a refresh, a comment and any other key never do.

`` ` `` turns the outline on first when it's off. Pressed while the diff is still being listed, as right after `'`, it waits for that and then asks, unless another key comes first. While the agent works, the status bar says how far it is (`sorting: asking claude… thinking… · ctrl+x stops it`) and everything else keeps working. `` ` `` again says it's still sorting. `ctrl+x` (`stop_agent`) stops it, in the left panel and the diff, and `x` on the overview. `esc` backs out as it does with no run. `:` back to the files lets it go on, and says so. When it fails, the files stay, and the status bar says why until you press a key or click.

The agent is sent the code of the changes, at most 4 KiB of each and 256 KiB in all, code first and then tests, docs and other files. With it go the commits' messages and a review's description. Of a file that [may hold secrets](plugins.md#summing-up-a-change), such as `.env`, `*.pem` or one with a private key in it, only the path goes, and the agent is told not to open it. It runs in the working tree when that's the diff's newer side. Otherwise it runs in an empty directory and is told not to look for the files elsewhere, so it doesn't take another version's for these. That's no fence: an agent can read any file you can ([what stays possible](plugins.md#the-agents-and-their-recipes)).

Once it answers, the groups take the files' place, and the panel's title says `Groups`. The cursor is on the group with changes of the file shown, else on the first. `` ` `` then goes between the groups and the files, asking nothing:

- The first row says who sorted the changes and how long ago, and how many are new or changed since. `enter` sorts them again, asking first. The groups stay until the answer.
- Each group has its risk (`high`, `medium` or `low`, the riskiest first), its title and how many changes it holds. `l`, `enter` or a tap unfolds it to them, and `h` folds it. A change reads as in the files, with its file's name where the row above is of another file.
- `Not sorted` holds every other change, by file, saying why: `left out` (the agent put it in no group), `not sent` (its code didn't fit) or `changed` (it's new, or changed, since the agent answered).

Only the diff's changes are there: the Conversation, a commit's own row and the files opened outside the diff have no row in the groups. While files are still being read, if only one, the title says how many (`reading 3 files`), as their changes aren't listed yet.

On a group's row, the diff shows the file of its first change from the top, with that change marked. A block there, under the file's first row, has the agent's name, the risk and what the agent says of the group. It stays on each change in the group, at the top of the file that's in, and goes with the groups, or when the panel is hidden or shows the comments. On a narrow screen the panel covers it: `tab` shows it. `/`, `c`, `v`, `K`, the mouse, `f`/`F` and `n`/`N` work as in the files.

A change stays in its group as long as it's the same, whatever happens to the rest of the diff. One that changes goes to `Not sorted` alone, and the cursor stays on it. Undone, it's back in its group.

Each problem becomes a thread by the agent on its line, kept [private](comments.md#drafts) until `A` makes it yours. The status bar says how many came, and `m` goes to them first. Sorting again deletes none of them. It resolves those nobody replied to, but only where the agent was sent every change of their file again, none cut ([comments.md](comments.md#problems-an-agent-found)).

The groups of the last 20 diffs sorted are kept in the repository's git directory (`dffy/groups.json`). They come back when the outline opens on the same diff:

- A review's stays the same as commits come.
- Uncommitted changes stay the same as you edit and commit them, on one branch. With HEAD detached, on one commit of one working tree.
- Two revisions stay the same while what's in them does, whatever names them. The working tree or the index against a revision also needs the same branch.
- `--staged`, `--unstaged`, `-R`, what changed since a checkpoint and only some paths are each a diff of their own.

### All files

`a` in the tree, or the command panel's All files row, lists every file of the repository instead, as Zed's project panel does. It's one tree, and the title names the version (`All files · working tree`, `All files · v6.1`). From the diff, the row shows the tree and gives it the keys.

It opens on the file shown, with the folders down to it open. It does that once: after that the tree stays where you leave it as you move through the diff. `a` again goes back to the diff's files. The choice is remembered (`all-files`), and coming back to all files finds its folders and place as they were.

- Folders start folded and open as you go. They're made from the version's list of files, which is read once the tree shows and kept. Until the list comes, the diff's files alone show, and the title says `listing…`. Folded and opened folders stay so across rebuilds.
- The diff's files keep their status letter and counts, and their names are in their change's color. That includes the files the version lacks: a deleted one in the newer version, an added or untracked one in the older. A renamed file is at its path in each version. Files without changes are plain.
- A folder with changes inside takes the color of the strongest of them: a conflict, then a deletion, an edit, an addition, an untracked file.
- `enter` or a tap on a changed file goes to its diff. On another it shows the file whole, as the [picker](#opening-files) does, and `x` closes it again.
- `s` in the tree shows the repository at the other version of the diff.
- `/` filters every file, the diff's included, scored as the picker scores them. On a large repository this runs in the background, and the matches shown stay until the new ones come. The best 1,000 show, with their folders, and the title counts them all.

A piped diff and two paths compared have only their files, so `a` says why and the panel leaves the row out.

### The file picker

`o` opens the picker. Type part of a path, fuzzily. Matches in file names rank before matches in folder names. `enter` or a tap opens the file. The picker reads a piped diff to the end while it's open, so it finds files not yet reached.

The diff's files come first. Under a divider, `not in the diff · working tree`, come the repository's other files in the diff's newer version, and `tab` switches them to the older one (`tab HEAD (last commit)`) and back ([Opening files](#opening-files)).

### The menu

A right click opens a menu of what the keys do to what was clicked, each entry with its key, so the menu teaches them. Nothing is only in the menu. An action with no key of its own there shows the command panel's, as `␣ "` for `space` then `"`. Entries that wouldn't apply aren't listed.

A right click aims first, as a click does, but without opening, folding or revealing anything. It selects a file in the tree or a thread in the comments panel, focuses a thread, or marks the line `v` and `e` start from. A click inside the selection keeps it.

On a file in the tree:

- copy its path (`Y`) or its absolute path (`copy_absolute_path`, no key by default);
- open it in the editor (`e`);
- open a terminal at the working tree's root ([`open_terminal`](#opening-a-terminal));
- mark it viewed or not (`v`);
- comment on the whole file (`C`);
- show only files with comments, or every file (`c`).

On a line of code:

- comment on it, or on the selection (`c`);
- copy it (`v` then `y`) or the selection (`y`), or the selection as a prompt for a coding agent (`copy_prompt`);
- on uncommitted changes, stage, unstage or discard its hunk or the selection (`A`, `U`, `D`), as far as the file's staging leaves them to do;
- in a conflict, its choices (`o`, `t`, `b`, `a`), the one made reading `Undo: …`, and once a choice is made, writing the file (`w`);
- open the editor at it (`e`);
- open a terminal at the working tree's root (`open_terminal`).

On a `⋯` separator: reveal more of the lines it hides (`x`), on that separator rather than the highlighted one.

On a thread, in the diff or the comments panel:

- reply (`r`);
- ask an agent about it (`a`, `Ask agent`, or `Ask claude` once the plugin named the default);
- apply its suggestion (`s`), or take an applied one back (`Revert suggestion`);
- fix it with your agent (`f`);
- edit or delete your last draft in it (`e`, `d`, which asks for a second `d`);
- make its comments that aren't posted yours (`A`, `Make it yours`), when it has some;
- move it to the current branch (`V`), when it's on another;
- resolve or reopen it (`x`);
- fold or unfold it (`z`), when the diff shows it;
- open it on its host (`o`), when it has a link;
- copy the comment right-clicked as written (`copy_comment`), the whole thread with each comment under a line of its author and date (`copy_thread`), or the thread as a prompt for a coding agent (`y`). `copy_comment` and `copy_thread` have no key by default.

`j`/`k` or the arrows move, `enter` or a tap runs an entry, and `esc` or a tap outside closes the menu. A right click elsewhere opens the menu there instead.

## Files outside the diff

### Opening files

The [picker](#the-file-picker) opens any file in either version of the diff, not only the ones it changes. Below the diff's files it lists the others in the newer version, or after `tab` in the older one. For `v6.0..v6.1` those are the files of `v6.0` or `v6.1`. For plain `dffy` they're HEAD's or the working tree's tracked files. The list is read the first time `o` opens and kept. Each keystroke scores the diff's files at once and the others in the background, so typing doesn't wait.

`enter` on one of them shows it whole after the diff's files, as it is in that version. The tree lists it under `Not in this diff`, tagged with the version's name (`v6.0`) when it's from the older one, and the title says `not in this diff`.

- A file the diff does list goes to its own entry.
- Opening an open file in the other version replaces it.
- A binary or very large file shows why it isn't shown, as in the diff.
- Tree `x`, or `space` then `)`, closes one. A file with comments stays, and `x` says so.

When the diff's sides move, as when watch mode reloads or on a checkpoint or a review's update, each opened file is looked up again. It shows as its version has it now, or it closes and the status bar says so (`closed, gone: kept.txt (v6.0)`).

A piped diff and two files compared outside git list no other files, and the picker says why.

`dffy ctl open`, and the MCP tool `open_in_viewer`, open a file the same way, at the side asked for ([control.md](control.md#dffy-ctl)).

`e` opens the working tree's copy of a file. When the view shows another version of it, as a range between commits, a review or file view on the old side does, the status bar names that version: `editing the working tree · view: v6.1`.

On a row of the old side alone in one of the diff's files, the editor opens at the line the change maps it to on the new side. When the view shows the file from the working tree, on either side, the file is read again once the editor exits, watch mode on or not.

### Files with comments

The comments panel lists threads on files this diff doesn't change. `enter` or a tap on such a thread opens its file after the diff's files, whole, as the working tree has it, with every line unchanged. `m` past the diff's last thread opens the next such file with threads that's on disk, the same way.

The tree lists the file under `Not in this diff`, and the title says `not in this diff`. The thread is focused on its lines. A thread whose lines are gone shows the lines it was written on at the file's end, as in any file. Replying, asking, resolving, fixing and applying a suggestion work there as on any file in the working tree.

The file stays for the session, or until the diff lists it. A suggestion applied there changes it, so in a diff of the working tree it then becomes one of the diff's files. A file that isn't on disk opens nothing. The status bar says so, and its thread stays in the panel.

## Checkpoints

A checkpoint keeps the working tree as plain `dffy` shows it. The diff can then show only what changed after it, such as what a coding agent did in its turn after you reviewed the rest. [git.md](git.md#checkpoints) has what a checkpoint holds and where it's kept.

Fix with agent (`f` on a thread) and sending your open threads (`h`) take one before they start the agent or send to a listening session. `space` then `;` (`take_checkpoint`) takes one by hand, and the status bar says `checkpoint 3 taken · ' shows what changes since`. `dffy checkpoint` takes one from a shell. Taking one runs off the screen's thread, and a failure shows in the status bar. A Fix with agent goes on without one.

`'` shows the latest checkpoint against the working tree, with `since checkpoint · 3m ago` in the status bar. `'` again shows the diff from before. A viewer started with `dffy --since-checkpoint` shows the same, with the checkpoint's age in the status bar, and there `'` goes to plain `dffy`'s diff.

A checkpoint taken while it shows becomes the one it's since. Threads stay on the lines they're anchored to. Lines can't be staged here, since a hunk since a checkpoint isn't the index's.

## Code host reviews

Experimental. A review plugin brings a code host's reviews into the viewer: a pull request, a merge request, a change. dffy uses the only one installed, unless `review = <name>` or `--review <name>` names one or `review = none` turns them off. [plugins.md](plugins.md#review-plugins) has `dffy-review-github`. The plugin runs in the background and has no screen. Everything happens in the viewer.

The command and the words are the plugin's. It names its command, what it reviews, how a review reads, and the events a review can be posted with. They show in the command panel, the picker, the status bar and the post dialog. The examples here are dffy-review-github's: `dffy pr`, "pull request", `PR #6064`. A GitLab plugin could make them `dffy mr`, "merge request", `MR !6064`.

Without a description, a review is `review 6064`. Without a review plugin that describes itself there's no such command, and plain `dffy` doesn't ask for the branch's review.

### Opening a review

`dffy pr 6064` says `fetching PR #6064…` until the review's commits are in the clone. Then it shows `<base>...<head>` with the review's comments file. A review opened before shows at once. Its threads keep arriving while you read, with `fetching threads 100/312` in the status bar.

`dffy pr` opens the current branch's review. With none, it opens the usual diff with the picker open.

Plain `dffy` on a branch, with no revisions or paths, opens as usual and asks the plugin in the background for the branch's review. When there is one, what's shown stays plain `dffy`'s: your changes not committed. The review adds its comments file, its part of the status bar, `p`, `P`, and the checks for new commits.

Threads on the files shown are placed by their anchors, and the rest are in the comments panel (`i`). A clean working tree still prints `no changes` without waiting for the answer.

Show whole pull request (`space` then `Q`) switches to the review's base against the working tree (`--merge-base <base>`), titled `PR #6064 + working tree`. That's the review's changes with your fixes not pushed yet. The entry is named in the plugin's words, or "Show whole review" without them. The same entry, then "Show working tree changes", goes back. `dffy pr` always shows the whole review.

Drafts written there are posted on the lines they have at the review's head. One the plugin can't post yet, such as one on lines the head doesn't have, stays a draft and says why in its heading. The words are the plugin's, or `not in the review yet` when it gives none.

The picker (`O`, or `space` then `O`) is "Open pull request…" in the plugin's words, or "Open review…" without them. It lists the reviews the plugin offers, by group. Those on this branch, those waiting on your review and yours come first, then the plugin's own groups by its titles. Each review shows how many drafts of yours it holds. `j`/`k` move, `enter` opens one in place of what's shown, and `esc` closes.

Opening or finding a review writes the session pointer, which `dffy comments --session` and agents read ([comments.md](comments.md#the-session-pointer)). It stays when you quit, until another review replaces it.

### Branch drafts

On a review, your drafts in plain `dffy`'s comments file on the current branch show too, on the files of the review's diff. That file is `--comments`, or `dffy/comments.json` in the shared git directory. They're marked `branch draft`, with what posting would do with them.

One whose lines aren't found, as when a fix rewrote them, shows under its file's last row as any thread whose lines are gone, and counts in the tree and the status bar. Posting leaves it in the local file, since the review's diff has no lines to put it on, and its heading says so: `stays on the branch: its lines aren't here`.

Editing, replying, resolving or deleting in a branch draft's thread writes the local file. A new comment goes to the review's file. On the review plain `dffy` found, it goes to the local file instead, on the branch, since it's the working tree's until it's posted. Both files are watched.

### Keeping up

The status bar starts with the review: `PR #6064 · 18 threads · 2 drafts`. It adds `closed` or `merged` when the host says so, and what the plugin is doing while it runs. Comments waiting in your pending review on the host add `2 pending · P submits`.

A plugin that watches tells dffy when the review's head moved or new comments came, on its own cadence ([review-github.md](review-github.md#watching) has dffy-review-github's). dffy never asks on a timer. When the plugin has news, the status bar says `PR #6064 updated · new commits · p to update`, or `PR #6064 · new comments · p to update`. With new commits, [the overview](#the-overview)'s headline says `OUT OF DATE` until you update.

After 10 minutes without a key, dffy tells the plugin you're idle, and it stops asking until the next key. Why asking failed is said once, until it fails another way.

`p` fetches the head and the threads and shows them in place. You stay where you are, threads move with their lines, and your drafts stay.

Once the threads are in, the note counts the new commits and the new comments, or says it's up to date. New comments read `3 new comments · m goes to them`, and `m` goes to each of them in turn first. A review reopened from before counts the comments its threads bring the same way. A first open doesn't.

Since last review (`R`, or `space` then `R`) shows only what changed from the head your last review was on to the head. Pressed again, it shows the whole review.

That head is the review plugin's to say. dffy-review-github keeps the head of your last review posted from dffy. Until there's one, it takes the head of your last review on GitHub. With neither, there's nothing to show since.

When the review was rebased since, the range still runs from that head, so it takes in what the base gained too. The note says so: `rebased since your last review; showing 9999aaa..bbbb222, the base's changes since included`.

### Posting

`P` opens a dialog, like a code host's "Finish your review". It holds:

- What goes: your drafts as comments, replies included, those on the whole file, the threads resolved or reopened and not sent, and what's pending on the host, which an event that submits sends with them. It reads like `12 comments · 1 as a file comment · 1 resolve change · 2 pending on PR #6064`. Comments by others without a `ref` don't go.

  The counts are the plugin's plan, asked for in the background without reaching the host. Until the plugin answers, the dialog says `checking what can be posted…`, and `couldn't check what can be posted: …` when that failed.
- A warning when something won't go up: `2 drafts left out · 1 refused before · v goes to them`. Branch drafts whose lines aren't found are counted on a line of their own, `1 branch draft stays, lines not found`, whether or not the others go.

  `v` closes the dialog on the first of them, its thread focused, with why in the status bar. `m`/`M` go on through the threads from there. Sending anyway sends the review without them, and they stay drafts.
- A warning when the review moved since what's shown, since the review goes on the head shown. Another when the host says it's closed or merged.
- With branch drafts on the diff, `l  [x] with the 3 branch drafts on this diff`. `l` sends them with the review or keeps them on the branch. It's on when they were all written since the review opened, else off.
- The plugin's events, each with its key. The cursor starts on the first that submits, else on the one the last post sent. dffy-review-github's are `p` pending (kept as your draft on GitHub), `c` comment, `a` approve and `r` request changes. A plugin that names none has one, `p` post. `j`/`k` move too. An event that submits goes with no new drafts as well, submitting what's pending.
- The review's labels, when it's voted on beyond an event, such as a Gerrit change's `Code-Review` and `Verified`. Each is a row under the events: `Code-Review  ‹+1›  Looks good to me`. Each starts on your vote now, as the review's session says. `j`/`k` go on from the events to them. On a label, `←`/`→` (or `-`/`+`) step its vote through the values offered. Only the labels whose vote changed are sent.
- A summary. `s` (or `tab`) writes in it, and `esc` comes back. It's kept in the review's comments file as the dialog closes, comes back with it, and goes once a review that submits is sent.

`enter` first moves the branch drafts, when they go, into the review's comments file. They get new ids, replies go with their threads, and they leave the local file once the review's file has them. When that fails, nothing is sent, the dialog stays open, and both files are as they were. While a `p` update or an opening fetch still runs, `enter` sends nothing and says `still updating; post once it's done`, and the dialog stays open.

Then dffy sends the review in the background, with `posting 3/12` in the status bar. Once posted, the comments turn to the posted look, and `o` opens the review until another key is pressed. While it posts, the comments don't change. A draft saved, resolved or deleted then says `posting; edit once it's done`. A comment being written stays in its box, saved by the next `esc` once the post is done.

Drafts the host refuses don't hold the review back. It's sent without them, and each keeps the host's reason in its heading. The status bar keeps saying how the post ended: `review sent`, `review sent · 2 comments refused, kept as drafts · 1 draft left out`, the event's own words for one that leaves the review open (`review pending`), or `nothing posted`. The plugin's notice, when its post leaves one, shows over it.

### Quitting a review

Quitting stops the plugin and anything it started. While a post runs, the first `q` (or `ctrl+c`) says `still posting 37/200 · q again stops it`, since stopping halfway leaves the review half sent until the next post. The second asks the plugin to stop the post and waits up to 30 seconds for it to end, so what it posted keeps its refs and isn't posted again. A signal to stop, or the terminal closing, does the same.

Leaving a review with drafts not posted says so once the screen is back: `PR #6064: 3 drafts not posted`.

### Conversation

A review's [general comments](comments.md#general-comments), those on the review rather than a file, show on its Conversation. dffy-review-github brings a pull request's description, the comments in its conversation, and the summaries submitted with reviews.

The Conversation is first in the tree, above the files, as `≡ Conversation` with how many comments it has. It's first in the comments panel too, as a group of its own. It's there in a review session that has general comments, and only then. A local review has none. The diff still opens on the first file, and the previous file from there (`F`, `[`) is the Conversation.

The page shows the review's title, then the description, then the other comments by when they were written. Each is in a box like a thread's, with the author in bold, how long ago, its kind (`description`, `review`) and the plugin's label, such as a review's `approved`. Text shows as [Markdown](#reading), as in a thread. The page scrolls like a file. `/` doesn't search it.

While it shows, `m` and `M` step through its comments, and past it they go from file to file, since they go between threads on code. `o` opens a comment on its host, and it's all the right-click menu offers there. The page is read-only for now: `r`, `x`, `C` and "Continue in editor" say so, and nothing is folded.

The status bar's and the panel title's counts are threads, without the general comments. The tree's row counts those.

## Opening a terminal

`space` then `.` (`open_terminal`), or the menu's `Open terminal here`, opens a new tab at the working tree's root in the terminal dffy runs in. Where that's all the terminal offers, it opens a window. dffy starts nothing in it but your shell, and its own screen stays as it was.

| Terminal | Found by | Opens |
|---|---|---|
| Rex | `TERM_PROGRAM=rex`, else `REX_SESSION` or `REX_BLOCK` | a window in the session holding the pane, through the `rex` in `REX_BIN_DIR`, else on `PATH` |
| herdr | `TERM_PROGRAM=herdr`, else `HERDR_ENV` | a tab in the workspace (`HERDR_BIN_PATH`, `HERDR_WORKSPACE_ID`) |
| tmux | `TERM_PROGRAM=tmux`, else `TMUX` | a window (`tmux new-window`) |
| zellij | `ZELLIJ` | a tab (`zellij action new-tab`) |
| WezTerm | `TERM_PROGRAM=WezTerm`, else `WEZTERM_PANE` | a tab (`wezterm cli spawn`) |
| kitty | `KITTY_WINDOW_ID` | a tab, with remote control on: `allow_remote_control` and `listen_on` set, so that kitty sets `KITTY_LISTEN_ON` |
| Ghostty | `TERM_PROGRAM=ghostty`, else `GHOSTTY_RESOURCES_DIR` | on macOS a tab, through AppleScript (Ghostty 1.3 or later); elsewhere a window (`ghostty +new-window`) |
| iTerm2 | `TERM_PROGRAM=iTerm.app`, else `ITERM_SESSION_ID` | a tab, through AppleScript; iTerm2 can't start a tab in a directory, so it types a `cd` there into the tab's shell |
| Terminal.app | `TERM_PROGRAM=Apple_Terminal` | a window (`open -a Terminal`) |
| Alacritty | `ALACRITTY_SOCKET` or `ALACRITTY_WINDOW_ID` | a window (`alacritty msg create-window`) |

The innermost terminal gets the tab, since a multiplexer's variables sit beside those of the terminal it runs in. dffy looks in this order:

1. A `TERM_PROGRAM` of Rex, herdr or tmux.
2. `ZELLIJ`, since zellij leaves the outer terminal's `TERM_PROGRAM` in place.
3. The other terminals' `TERM_PROGRAM`.
4. Each terminal's own variables, in the table's order.

tmux in zellij and zellij in tmux look the same, and get a tmux window.

Otherwise `cd <the working tree>` goes on the clipboard, and the status bar says why: a terminal dffy doesn't know, one it can't drive from outside (kitty without remote control), or a command that failed.

## Rex's command palette

`dffy rex install` puts dffy's actions in the command palette (`cmd+shift+p`) of the [Rex](https://www.superlogical.com/rex) terminal, under `Dffy`. Each works on the repository of the focused pane: where its foreground program is, else the directory its shell last reported.

```sh
dffy rex install   # write the actions and load them in Rex
dffy rex status    # are they there, and current?
dffy rex remove    # take them out
```

| Action | What it does |
|---|---|
| `Dffy: Toggle` | Opens `dffy --watch` in a floating pane over the window's others. Again, it minimizes the pane when that has focus, else shows and focuses it. The session has one for each repository, found by its label, `dffy`: from another window, it moves there as it is. |
| `Dffy: Review Changes` | Opens dffy with `--watch` in a split beside the pane. |
| `Dffy: Review This Branch` | Opens `dffy diff --watch --merge-base <base>` in a split. The base is the branch `origin/HEAD` names, else `main`. |
| `Dffy: Since Checkpoint` | Opens `dffy diff --watch --since-checkpoint` in a split. Without a checkpoint the action fails, saying so, and opens nothing. |
| `Dffy: <Reviews>…` | With a [review plugin](plugins.md), opens its command in a split, which lists its reviews. The title is the plugin's nouns, as in `Dffy: Pull Requests…` for `dffy pr`. |
| `Dffy: Take Checkpoint` | Runs `dffy checkpoint`. The checkpoint's number is the action's result. |
| `Dffy: Go to File…` | Lists the changed files, and shows the one you pick in the viewer running in the repository (`dffy ctl open`). With no viewer running there, it opens `dffy --watch --goto <path>` in a split. |
| `Dffy: Go to Thread…` | Lists the current branch's review threads, and focuses the one you pick in the running viewer (`dffy ctl focus`). With no viewer running there, it opens `dffy diff --watch --thread <id> --merge-base <base>` in a split, with the base Review This Branch uses, or `dffy --watch --thread <id>` when there's none. |
| `Dffy: Open Threads…` | Lists the current branch's open review threads. For the one you pick, `Go to` shows it as `Go to Thread` does, `Reply…` asks for a reply, yours, and `Resolve` resolves it. After those two the list comes back, until you close it or no thread is open. |

`Go to File`, `Go to Thread` and `Open Threads` use a viewer in the window, else one elsewhere in the session, and show its pane: `Toggle`'s moves to the window, and any other is focused where it is.

The actions have no keys. Bind one in Rex's config file with `rex.bind` and its name: `dffy_toggle`, `dffy_review`, `dffy_review_branch`, `dffy_since_checkpoint`, `dffy_reviews`, `dffy_checkpoint`, `dffy_goto_file`, `dffy_goto_thread` or `dffy_threads`. For example, `rex.bind("cmd+j", "dffy_toggle")`.

`install` writes the actions to `plugins/dffy/init.lua` beside Rex's config file: `REX_CONFIG`, else `rex/init.lua` in `XDG_CONFIG_HOME` or `~/.config`. It adds a block to the end of the config file that loads them:

```lua
-- >>> dffy >>>
-- Managed by `dffy rex install`; `dffy rex remove` takes it out.
dofile("/Users/you/.config/rex/plugins/dffy/init.lua").setup({ bin = "/opt/homebrew/bin/dffy" })
-- <<< dffy <<<
```

With a review plugin, `setup` also gets `review = { command = "pr", title = "Pull Requests" }`, from what the plugin describes. A plugin that can't describe itself adds no action.

`bin` is the dffy that ran `install`, as Rex runs commands with its server's `PATH`. Run `install` again after moving dffy or changing the review plugin, which `status` shows as an outdated block. It replaces the block where it is, so the actions are listed once.

Then `rex config check` reads the config file. If it finds an error, both files are put back as they were, and `install` fails with the errors. Otherwise `rex config reload` has Rex read its config file again, which is the one `REX_CONFIG` names in the Rex server's environment. Without `rex` in `REX_BIN_DIR` or on `PATH`, `install` writes the files and says to run `rex config reload`.

`status` reports each file:

| Status | Meaning |
|---|---|
| `current` | What this dffy writes. |
| `outdated` | From another dffy or another review plugin, or edited since. `install` rewrites it. |
| `missing` | Not there. |

`remove` takes out the block and `plugins/dffy/init.lua`, along with `plugins/dffy/` and `plugins/` when that leaves them empty, and reloads Rex. It doesn't ask the review plugin, so it works when the plugin is broken or gone. A config file that is a symlink, such as one into your dotfiles, is written through and stays a link.

## Phones and small screens

Under 16 rows or 100 columns, as on a phone, there's no frame. A title row and a status row are the only chrome, and every other row shows code. Under 100 columns the title becomes a file switcher, `‹ 3/12 name.rs ›`, with tap targets. A tap on an arrow moves between files, and a tap on the name opens the picker.

Most actions have a plain-letter key, and the command panel (`space`) reaches the rest with letters too, so a phone keyboard rarely needs ctrl or its symbol layer. Taps arrive as clicks and swipes as the wheel.

- Under 100 columns, the left panel opens over the whole diff instead of beside it. A tap on a file opens it and closes the tree. `enter` on a thread in the comments closes them on it.
- `o` finds a file by typing part of its name, without opening the tree.
- The command panel and the key list take the whole screen on narrow terminals.
- A remembered split layout shows unified there, without forgetting the split.

## Watch mode

`--watch` (or `w`) refreshes the view as files, the index or refs change. Every dffy process watching a repository shares one file watcher through `dffyd`, which starts on first use and exits when idle. Changes in directories git ignores that hold no tracked files never cause a refresh. [watch.md](watch.md) covers what's watched, the broker and the Linux watch limit.

## As git's pager

With `core.pager = dffy`, or `git log -p | dffy`, dffy reads the diff git writes and opens the same viewer, with each commit as a tree entry. Short diffs are printed, and input that isn't a diff goes to your pager unchanged. [git.md](git.md) covers the setup, `git add -p` and `diff.external`.

## Program status

dffy tells the terminal what it's doing with the [Program Status Protocol](https://superlogical.com/rex/docs/build/program-status) (OSC 7501). A terminal that supports it, such as Rex, can show it on a tab you aren't looking at. Terminals without support ignore it.

| Status | When |
|---|---|
| working | While the changes are listed, and while the review plugin fetches, updates or posts, with how far it got when the plugin counts it |
| done | Once a review is posted, until you press a key or click |
| error | When listing, refreshing or a plugin run fails, until you press a key or click |
| idle | Otherwise |

Quitting clears the status. tmux drops these reports, so inside tmux the terminal doesn't see them.

The window title, which most terminals show on the tab, names the working tree's directory and what dffy shows, such as `dffy · api · PR #7` or `dffy · api · uncommitted`. Quitting puts the previous title back on terminals that keep a title stack.

## Settings that stick

The viewer remembers these settings in `$XDG_STATE_HOME/dffy/state`: your last layout, wrapping, tree, status bar, indicators, modified lines, syntax diff, rendered view, highlighting, theme, mouse, line numbers, hunk headers, copy decorations, whole files (`X`, saved as `context`), ignored whitespace and watch mode.

- A flag (`--split`, `-U5`, `-w`, `--watch`...) wins for one run and isn't saved. What was remembered beats the config file.
- Printed output, the pager and `--color-only` ignore the state, so scripts always get the same output.
- Revealed gaps (`x`), the search, the tree's filter, viewed marks, the selection and where you are last only for the session.
- Under 100 columns, a remembered split shows unified and a remembered tree doesn't open over the diff. Both stay remembered.
- With watch mode remembered, `dffy` in a repository without changes opens and waits for some instead of printing that there are none.
- `remember = false` turns this off.
- Settings an older dffy doesn't know are kept when it writes the file.

`dffy config` prints every setting with where its value comes from. [config.md](config.md) lists every setting.

## Most used keys

| Key | Action |
|---|---|
| `space` | Command panel |
| `?` | Every key in effect, your remaps included |
| `j` `k` | Scroll; `ctrl+d`/`ctrl+u` half a screen, `g`/`G` top and bottom of the file |
| `n` `N` | Next or previous change, on into the next or previous file |
| `f` `F` | Next or previous file |
| `/` | Search the diff, or filter the tree when it has the keys ([Search](#search)) |
| `o` | Find a file by name |
| `x` `X` | 20 more lines of the highlighted `⋯ N unchanged lines` gap / every file whole or changes only |
| `t` `tab` | Show or hide the left panel / move the keys between it and the diff |
| `:` | The change as a whole ([The overview](#the-overview)), then the tree as an outline of the functions and types changed ([The outline](#the-outline)), then the files again |
| `R` | In the overview, an agent reads the change for what there is to decide ([Decisions by an agent](#decisions-by-an-agent), experimental) |
| `` ` `` | In the outline, its changes in groups by risk, as an agent sorts them, or its files again ([Groups by an agent](#groups-by-an-agent), experimental) |
| `s` | Layout: split, unified, auto |
| `W` `d` `w` | Wrap long lines / syntax diff / watch mode |
| `r` | Rendered view, for file types with a renderer plugin (experimental, [plugins.md](plugins.md)) |
| `v` `y` `Y` | Select lines / copy them / copy the file's path |
| `A` `U` `D` | Stage, unstage or discard the selected lines or the hunk, on uncommitted changes ([Staging](#staging)) |
| `n` `N` `o` `t` `b` `a` `w` | In a file with conflicts to resolve: next or previous conflict / keep current, take incoming, keep both, take base / write the file ([Merge conflicts](#merge-conflicts)) |
| `e` | Open `$VISUAL` or `$EDITOR` at the line last tapped, else the top line |
| `c` `S` `m` `M` | Comment on the selection or the top line / suggest a change to it / next or previous comment thread ([Comments](#comments)) |
| `z` `Z` `i` | Fold a thread or all of them / every thread in the left panel, or the files again |
| `p` `P` `O` `R` | On a review a review plugin opened: update it in place / post your review / open another / since your last review ([Code host reviews](#code-host-reviews), experimental) |
| `'` | Only what changed since the latest checkpoint, such as an agent's turn, or the diff from before again ([Checkpoints](#checkpoints)) |
| `E` | Write the comment in `$EDITOR`: your draft in the focused thread, else a reply, else a comment on the line |
| `esc` | Step back: close a panel, end a search or filter, cancel a selection, leave a thread or the left panel |
| `q` | Quit |
