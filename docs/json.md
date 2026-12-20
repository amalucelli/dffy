# JSON output

`dffy --json` writes a diff as [JSON Lines](https://jsonlines.org), for scripts, CI jobs and agents. Each line is one object. This page describes version 1 of the format.

A stream holds, in order:

- a [header](#the-header), which says what was compared;
- one [file object](#files) per file, in the order printed output lists them (git's path order, renames paired);
- an [end object](#the-end-object), which closes the stream.

For example, to list the files a staged change touches:

```sh
dffy --json --staged | jq -r 'select(.type == "file") | .path'
```

Objects stream as each file is diffed, so you can start on the first file before the rest is done. With renames on, files from the first addition or deletion onward wait for the rename pass. `--no-renames` streams them all.

## Command line

```
dffy --json [--syntax] [--outline] [--highlight-spans] [--show-comments [--session]] [-w | -b] [-U<n>] [--no-renames] [-R] [<rev>...] [-- <path>...]
dffy --json --stat | --name-only | --name-status [--syntax] [--outline] [options] [<rev>...] [-- <path>...]
dffy --json [options] <path> <path>
```

You choose what to compare as in printed output ([usage.md](usage.md#what-to-compare)). These options change the objects:

| Option | Effect |
|---|---|
| `--syntax` | Syntax diff: `moved` and `reformatted` marks, and their classifications. |
| `-w`, `-b` | Which lines differ. |
| `-U<n>` | Context lines. |
| `--no-renames` | A rename is a deletion and an addition. |
| `-R` | Swaps the sides. |
| `--outline` | Adds [`outline`](#outlines). |
| `--highlight-spans` | Adds [`highlights`](#highlighting) to each line. |
| `--show-comments` | Adds [`annotations`](#annotations). |
| `--stat`, `--name-only`, `--name-status` | A [summary](#summaries). All three give the same objects. |

- The config's `context`, `ignore-all-space`, `ignore-space-change`, `renames` and `syntax-diff` apply, and the header records them. Colors, themes, paging, layout and width never apply.
- Exit status is 0, or 1 with `--exit-code` when a file differs. A file `-w` or `-b` found unchanged gets an object but doesn't count. On an error, dffy writes it to stderr, exits 128 and writes no end object.
- Not supported: stdin (`dffy --json -`), `show` (use `dffy --json <rev>^!`), `--color-only`, `--watch`, `--goto`, `--thread`, and `--highlight-spans` or `--show-comments` with a summary.

## Conventions

- Every object has a `type`: `header`, `file` or `end`.
- Field names are `snake_case`. Named values are lowercase words with `_`.
- Line numbers are 1-based.
- Header, file, hunk and end fields are always present, `null` when they don't apply, except the file's `outline` and `annotations`, present only with their flags.
- A line always has `kind`, `old`, `new` and `text`. Its other fields are left out when false or empty.

### Versions

The header's `version` is `1`. Compatible changes keep it: new fields, new object types, and new values for `mark`, `classification`, `syntax`, highlight roles, and an outline's `mark`, `kind`, `group` and `unlisted`. Breaking changes bump it: a field removed, renamed or changed in type or meaning, or new framing.

To keep working across compatible changes, ignore fields and object types you don't know. Treat an unknown line `mark` as none, an unknown outline `mark` as `changed`, an unknown `classification` as `null` and an unknown role as no highlight. Refuse a version you don't know.

## The header

```json
{"type":"header","version":1,"old":{"kind":"tree","id":"4b825dc642cb6eb9a060e54bf8d69288fbee4904"},"new":{"kind":"worktree"},"untracked":true,"revisions":[],"paths":["src"],"options":{"context":3,"whitespace":"exact","syntax":false,"renames":true,"highlights":false,"summary":false}}
```

| Field | Meaning |
|---|---|
| `version` | `1`. |
| `old`, `new` | The sides, after revisions resolve and `-R` applies. |
| `untracked` | Untracked files are listed: plain `dffy`, `--all`, `--since-checkpoint` (whose `old` is the checkpoint's tree). |
| `revisions` | Revision arguments as typed, such as `["main..HEAD"]`. Empty for none, and outside git. |
| `paths` | Paths the diff is limited to, from the repository root. Empty for none. |
| `options.context` | Context lines, or `"full"`. |
| `options.whitespace` | `exact`, `ignore_all_space` (`-w`) or `ignore_space_change` (`-b`). |
| `options.syntax` | Whether the syntax diff is on. |
| `options.renames` | Whether deleted and added files are paired as renames. |
| `options.highlights` | Whether lines carry highlights (`--highlight-spans`). |
| `options.summary` | Whether this is a [summary](#summaries). |

A side is `{"kind":"tree","id":"<hex>"}` (a tree id, not a commit's: a revision's, the merge base's for `a...b`, or the empty tree), `{"kind":"index"}`, `{"kind":"worktree"}`, or `{"kind":"path","path":"<path>"}` outside git, as given (`-` is stdin).

## Files

```json
{"type":"file","path":"src/lib.rs","old_path":"src/lib.rs","status":"modified","similarity":null,"old_mode":"100644","new_mode":"100644","binary":false,"too_large":false,"language":"rust","added":1,"removed":1,"syntax":null,"classification":null,"note":null,"hunks":[…]}
```

| Field | Meaning |
|---|---|
| `path` | New-side path from the repository root (or compared folder), `/`-separated. A deletion's deleted path. |
| `old_path` | Old-side path. Same as `path` unless renamed. |
| `status` | `added`, `deleted`, `modified`, `renamed`, `type_changed` (regular file, symlink, submodule), `unmerged` or `untracked`. |
| `similarity` | A rename's similarity, 0 to 100, as git computes it. |
| `old_mode`, `new_mode` | Octal mode (`100644`, `100755`, `120000`, `160000`), `null` for a missing side. |
| `binary` | A NUL byte in a side's first 8000 bytes. No hunks. |
| `too_large` | A side is 64MB or more. No hunks. |
| `language` | The highlighting and syntax-diff language (`rust`, `c`, `python`…), from name and first line. `null` without a bundled grammar. |
| `added`, `removed` | Lines added and removed. `null` when binary or too large. |
| `syntax` | The syntax diff's outcome, below. `null` when off, or with no lines to diff. |
| `classification` | What the change amounts to, below, else `null`. |
| `note` | Why the diff may differ from git's or is missing: unreadable, or a clean filter failed and the disk file was compared. |
| `outline` | With `--outline` only ([Outlines](#outlines)). |
| `annotations` | With `--show-comments` only ([Annotations](#annotations)). Empty for none. |
| `hunks` | [Hunks](#hunks) in order. Empty when binary, too large, mode-only or unchanged under `-w`/`-b`. `null` in a summary. |

An `unmerged` file's new side is the working-tree file, and `new_mode` is null when it's gone.

| `syntax` | Meaning |
|---|---|
| `complete` | The whole file was diffed by syntax. |
| `partial` | Some regions were too large to match in time and keep the line diff's emphasis and marks. |
| `unknown_language`, `too_large`, `parse_timeout` | Line diff only: no grammar, a side over 2MB, or a side too slow to parse. |

| `classification` | Meaning |
|---|---|
| `formatting_only` | Only whitespace or line breaks changed: under `-w`/`-b` every change is whitespace and there are no hunks, or with `--syntax` every changed line is `reformatted`. |
| `moved_only` | With `--syntax`, every changed line is `moved`. A move can change what code does. |

Only a `modified` file with the same mode on both sides and a changed line is classified. A file mixing `moved` and `reformatted`, or with an unmarked changed line, isn't.

### Summaries

With `--stat`, `--name-only` or `--name-status`, `options.summary` is true and `hunks` is `null`. Other fields and the end totals are as in full output. With `--syntax` or `--outline`, only hunks differ. Without either:

- `language` comes from the file name only, so a file known by its `#!` line has `null`.
- `syntax` is `null`, and `classification` is only `formatting_only` for a file `-w` or `-b` found unchanged.
- `note` reports a file that couldn't be read (with `null` counts), not a failed clean filter.

## Outlines

With `--outline`, each file object has `outline`: what its changes do to its functions, types and other definitions. It works with a summary too. For example, to see what a branch touches without reading its hunks:

```sh
dffy --json --outline --name-only main..HEAD
```

```json
{"type":"file","path":"src/cli.rs",…,"outline":{"group":"code","unlisted":null,"parse_errors":[],"items":[{"id":"enum:Review","mark":"new","kind":"enum","name":"Review","container":null,"side":"new","start":4,"end":7,"parent":null,"test":false},{"id":"method:Review:is_auto","mark":"new","kind":"method","name":"is_auto","container":"Review","side":"new","start":10,"end":12,"parent":"enum:Review","test":false}],"outside":[{"side":"new","start":1,"end":1}]},"hunks":null}
```

| Field | Meaning |
|---|---|
| `group` | `code`, `tests` (with fixtures and benchmarks), `docs` or `other` (config, data, unknown languages), below. |
| `unlisted` | Why definitions aren't listed, below. `null` when they are. |
| `parse_errors` | Sides (`old`, `new`) with code the grammar can't parse, where a definition may be missing. |
| `items` | Changed definitions in file order: a removed one where it was, a type's members after it. A new or removed type's fields and variants aren't listed. C and C++ header declarations count. |
| `outside` | Changed lines in no item, as `{"side","start","end"}`: imports, top-level statements, macro calls that define things, unparsable code. Blank lines aren't counted. |

`group` goes by the file's name and folders:

- A script known as code only by its `#!` line is `other`.
- Code that marks tests (`[Fact]`, `@Test`, an `XCTestCase` subclass) or imports a test framework (`XCTest`, `org.junit`, `pytest` beside `test…` functions) is `tests`.

An item:

| Field | Meaning |
|---|---|
| `id` | `kind`, `container` for a member, and `name`, as in `function:parse` or `method:Review:is_auto`. Duplicates get `@2`, `@3`. `:`, `@`, `%` and blanks in a name are percent-encoded. |
| `mark` | How it changed, below. `null` for a type listed only to hold its members. |
| `kind` | `function`, `method`, `macro`, `type`, `struct`, `union`, `enum`, `enumerator`, `trait`, `class`, `interface`, `field`, `constant`, `static`, `variable`, `module` or `reexport`. |
| `name`, `container` | Its name, and a member's type (else `null`). A nameless JavaScript export is `default`, or `exports` for `module.exports`. |
| `side`, `start`, `end` | First and last lines, without the comments above, on `new`, or `old` for a removed item. |
| `parent` | The enclosing item's `id`, `null` at the top. |
| `test` | A test in a file of other code. |

| `mark` | Meaning |
|---|---|
| `new`, `removed` | Only on the new or the old side. |
| `declaration_changed` | What's before its body changed, such as a signature. For a field, constant or variable, anything but its value. |
| `body_only` | Only a function's body changed. |
| `changed` | Anything else: the comment above, a value, a type's lines outside its members, any Kotlin or Elixir function change, or a move within the file. |

| `unlisted` | Meaning |
|---|---|
| `conflicted` | Merge conflicts, so the text may hold markers. |
| `unsupported_language` | Not a [go to definition](viewer.md#go-to-definition) language. |
| `binary`, `too_large`, `parse_timeout` | See [Limits](#limits). |
| `unreadable` | Couldn't be read. `note` has the error. |

- A definition is the same on both sides when kind, container and name match. So a renamed one, and each method of a renamed type, is a `removed` and a `new` item.
- In unparsable code, an item is `new` or `removed` only when the diff changes its name's line.
- An `id` is unique in its file, not the diff, and stable while the definition is edited. In another range it names the same definition, or another with the same kind, container and name. `@2` and up are numbered within the range and may renumber.
- Items don't say what uses them or where they moved. MCP's `outline` does ([mcp.md](mcp.md#uses)).

## Hunks

```json
{"old_start":1,"old_lines":3,"new_start":1,"new_lines":3,"heading":null,"lines":[…]}
```

| Field | Meaning |
|---|---|
| `old_start`, `old_lines` | As in git's `@@ -old_start,old_lines`. With `old_lines` 0, `old_start` is the line before the insertion. |
| `new_start`, `new_lines` | The same for the new side. |
| `heading` | git's function context: the nearest line above starting with a letter, `_` or `$`, right-trimmed, cut to 80 bytes. Display only. |
| `lines` | In order. In a run of changes, removed lines come before added. |

A context line's `text` is the new side's. With `whitespace: exact`, applying every hunk to the old side gives the new side, with or without `--syntax`. With `-w` or `-b`, a context line may differ from the old side's in whitespace.

## Lines

```json
{"kind":"removed","mark":"modified","old":1,"new":null,"text":"pub fn add(a: i32, b: i32) -> i32 {","emphasis":[[14,17],[22,25],[30,33]]}
{"kind":"added","mark":"modified","old":null,"new":1,"text":"pub fn add(a: i64, b: i64) -> i64 {","emphasis":[[14,17],[22,25],[30,33]]}
{"kind":"context","old":2,"new":2,"text":"    a + b"}
```

| Field | Meaning |
|---|---|
| `kind` | `context`, `removed` or `added`. |
| `mark` | What the diff found about a changed line, below. |
| `old`, `new` | Line number on each side, `null` on the other. |
| `text` | The line without `\n`. A `\r` stays. |
| `no_newline` | Last line of a side with no final newline (git's `\ No newline at end of file`). |
| `lossy` | Not valid UTF-8 ([Text and encoding](#text-and-encoding)). |
| `block_start` | Starts a new change block. Only the syntax diff sets it. |
| `emphasis` | Changed parts, as `[start, end]` byte ranges of `text`. |
| `highlights` | With `--highlight-spans` ([Highlighting](#highlighting)). |

| `mark` | Meaning |
|---|---|
| `modified` | Paired with an edited line nearby on the other side, which the schema doesn't name. `emphasis` shows what changed. |
| `moved` | With `--syntax`: the same tokens, in order, are among the other side's changed lines elsewhere in the file. |
| `reformatted` | With `--syntax`: the same tokens in the same place, with only whitespace or line breaks changed. |

An unmarked changed line was wholly removed or added.

A change block is a run of removed lines followed by a run of added lines. It ends at a context line or a line with `block_start`. Side by side, a block's k-th removed line sits beside its k-th added line. That's a layout choice: a `modified` line's partner isn't always the line beside it.

### Emphasis

- Sorted, non-overlapping, `end` excluded, in UTF-8 bytes of `text`.
- None on context, `moved` or `reformatted` lines, or lines over 4KB.
- Without `--syntax`, only `modified` lines have it: the words, numbers, whitespace and punctuation that differ from the partner.
- With `--syntax`, tokens with no equal on the other side or whose equal is out of order. An unmarked line edited in place may have some. `partial` regions keep the line diff's.

### Highlighting

With `--highlight-spans`, each line in a known language has `highlights`, sorted non-overlapping `[start, end, role]` triples over bytes of `text`. Text outside them has no role. It doesn't change `emphasis`.

```json
{"kind":"context","old":212,"new":212,"text":"    pub color_only: bool,","highlights":[[4,7,"keyword"],[8,18,"property"],[18,19,"punctuation"],[20,24,"type"],[24,25,"punctuation"]]}
```

Roles are theme names without `syntax-` ([themes.md](themes.md)): `keyword`, `string`, `escape`, `comment`, `function`, `type`, `number`, `constant`, `operator`, `punctuation`, `property`, `variable-builtin`, `attribute`, `tag`, `label`.

## Annotations

With `--show-comments`, each file has `annotations` before `hunks`: its review threads ([comments.md](comments.md)), placed on this diff by their anchors as the viewer places them.

```json
{"id":"9f3c2a71b04e5d18","source":"comments","side":"new","start":13,"end":15,"lost":false,"changed":null,"thread":[{"id":"9f3c2a71b04e5d18","path":"src/lib.rs","side":"new",…,"text":"This can overflow.",…},{"id":"1b7e94c0d25a6f03","path":"src/lib.rs","text":"Fixed, thanks.",…,"in_reply_to":"9f3c2a71b04e5d18"}]}
```

| Field | Meaning |
|---|---|
| `id` | The thread's first comment's `id`. |
| `source` | `comments`, the only one so far. Skip unknown sources. |
| `side` | `old` or `new` in this diff. With `-R`, opposite the side it was written on. |
| `start`, `end` | Its lines on `side` now, following the code, or with `changed` what's in their place. `null` when lost. |
| `lost` | Its lines weren't found, or were found more than once. `side` is then as written. |
| `changed` | `null`, unless the lines at `start` to `end` aren't the ones it was written on. `edited`: these are what became of them, and the thread may not hold for them. `removed`: nothing is, and this is the line next to where they were. |
| `thread` | Its comments as the comments file holds them ([comments.md](comments.md#the-file-version-1)), unknown fields included, first then replies in order. Their own `start` and `end` are as written. |

Threads come from `--comments <file>`, from the viewer's review session with `--session`, or else from the repository's comments file. Only threads on the current branch or on no branch are included ([comments.md](comments.md#branches)), ordered by the first line they were written on.

A thread on a renamed file's old side goes on the rename, or on the deletion when the rename is listed as a deletion and an addition.

Comments on a whole file and general comments have no lines, so they aren't annotations. `dffy comments --json` lists them. Without `--show-comments`, no comments file is read.

## Text and encoding

The output is UTF-8, but file content and paths are bytes and may not be. A valid UTF-8 line's `text` is exactly its bytes, so `emphasis` and `highlights` offsets index it.

A line that isn't valid UTF-8 has `lossy: true`, and each invalid sequence in its `text` is replaced by U+FFFD. It has no `emphasis` or `highlights`, since the offsets wouldn't match.

Paths, headings and notes are decoded the same way, without a flag. Control characters are escaped as JSON requires (`\t`, `\r`, `\u001b`), and nothing else is changed.

## The end object

```json
{"type":"end","files":3,"added":12,"removed":4}
```

`files` counts the file objects written, and `added` and `removed` count lines across every file.

The end object comes last, and only when the whole diff was written. If your stream has no end object, it was cut short.

## Limits

When a file goes past a limit, a field says so and the output goes on. The viewer and printed output use the same limits.

| Limit | Value | Over it |
|---|---|---|
| Binary | A NUL byte in a side's first 8000 bytes | `binary: true`, no hunks, `null` counts. |
| File size | A side 64MB or more | `too_large: true`, no hunks, `null` counts. Not read. |
| Syntax diff, size | A side over 2MB | `syntax: "too_large"`, line diff. |
| Syntax diff, parse | 400ms per side | `syntax: "parse_timeout"`, line diff. |
| Syntax diff, matching | 10⁶ work units and 50ms per region, 250ms per file | `syntax: "partial"`. Unmatched regions keep line diff emphasis, no marks. |
| Emphasis | Lines over 4KB | No `emphasis`. |
| Highlighting | A side over 512KB, or a parse over 200ms | No `highlights` on that side. |
| Outline | A side over 512KB, or over 2s to read a side or compare both | `unlisted` (`too_large`, `parse_timeout`), no items. |

The time limits are wall-clock, so on a loaded machine a file can get `partial` or `parse_timeout` where it otherwise wouldn't. The line diff has no limit below the file size.
