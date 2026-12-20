# Walkthroughs

A walkthrough explains a change to someone who has never seen its code: what's different now, then the parts to read it by, in order. There are 3 to 7, fewer for a small change. A coding agent writes it, and [the overview](viewer.md#the-overview) opens on it.

```sh
dffy walkthrough                         # print the one of the uncommitted changes
dffy walkthrough main..                  # of other revisions
dffy walkthrough show --changes          # with what each part is about
dffy walkthrough apply --as claude       # keep one, read as JSON from stdin
dffy walkthrough rm                      # delete it
```

The revisions go last, after `show`, `apply --as <name>` or `rm` too. Without any it's the uncommitted changes.

`show --json` prints a walkthrough to change and give again, and `null` when there's none. Lines that a part names are printed where they are now. Those that are gone are left out, and stderr says which.

An agent without a shell reads and writes one with [the MCP server](mcp.md#walkthrough).

## Getting one

| Who writes it | How |
|---|---|
| The session that made the change | `` ` `` in the viewer |
| An agent that only reads it | `R` on the overview |
| Any agent you talk to | Ask it to walk you through the change with dffy. `dffy agents show` tells it how ([agents.md](agents.md)) |

### From the session that made the change

`` ` `` asks a coding agent's session that edited files in this working tree and is still running. It knows why the change is as it is, which nobody reading the code does. It asks you first, as the session starts a turn for it.

The session has to listen for this, as every Claude Code session does with dffy's plugin ([agents.md](agents.md#claude-code)). When several edited files here, you pick one. When none did, `` ` `` says so, and what to press instead.

dffy sends it one line, which starts `Explain the change dffy shows` and ends with the command to write it with:

```sh
dffy walkthrough apply --asked 5f1c… --as claude
```

The walkthrough shows once it's written. `ctrl+x` stops the wait, not the session. If the session ends first, dffy says so.

What it writes is `by claude, who wrote the change`. The key after `--asked` proves that: dffy made it for this one request, gave it to that session alone, and takes it once. Without a key that holds, it's `by claude`.

### From an agent that reads it

`R` on the overview has an agent read the change and say [what to decide](viewer.md#decisions-by-an-agent), and it writes the parts too. What's wrong in them is left out, and the status bar says how much. If nothing of them is of use, what to decide stays, and the overview says there are no parts.

Several agents read a large change side by side, each some of its files. Once they're done, one more writes the parts from what they say, and none shows before that.

`R` writes over parts that an earlier `R` wrote, never over a walkthrough that was given with `apply`. That's so too when the diff you're looking at has nothing of it: the overview says there is one, and `R` writes none. Delete it first with `dffy walkthrough rm`.

A change that's read in pieces has parts for each piece. They show while that piece does.

## In the viewer

`:` shows the overview, which starts with what the change is and its parts. The [viewer's docs](viewer.md#a-walkthrough) have its keys.

The status bar says when there's a walkthrough as you open the viewer, or when one is written while it's open.

`y` on the overview copies it as Markdown, for a pull request's description: what the change is, the parts with their files, each diagram as a Mermaid flowchart, what's not covered, and whose words they are. What was found or decided isn't in it.

A walkthrough is an agent's words. dffy shows whose they are, and never counts them towards `READY`. What's in no part it works out itself.

## Writing one

`dffy walkthrough apply --as <name>` takes the place of the walkthrough there was. In the JSON a part is one of the `pages`:

```json
{
  "what": "Cancelling an order now pays the customer back.",
  "asked": ["Pay customers back when they cancel"],
  "pages": [
    {
      "title": "Paying back",
      "line": "the money goes back the way it came",
      "text": "The shop asks the bank to return what was paid.",
      "changes": [
        {"path": "src/orders.py", "id": "function:cancel"},
        {"path": "src/refunds.py"}
      ],
      "diagram": {
        "boxes": [
          {
            "label": "Cancelled",
            "path": "src/orders.py",
            "id": "function:cancel"
          },
          {"label": "Money returned", "path": "src/refunds.py"}
        ],
        "arrows": [["Cancelled", "Money returned"]]
      }
    }
  ]
}
```

| Field | What |
|---|---|
| `what` | What the change is, at most 300 characters |
| `asked` | Optional, from the session that made the change: what you asked it for, at most 8 things of at most 200 characters. Whoever [checks the change](viewer.md#checking-a-change) says what of it is done |
| `pages` | The parts, at most 7, in the order to read them |
| `title` | The part's name, at most 40 characters. No two parts have the same |
| `line` | What the list says beside it, at most 70 characters |
| `text` | What the part is about, at most 600 characters |
| `changes` | The changes the part is about, in the order to read them |
| `diagram` | Optional. At most 8 `boxes`, each with a `label` of at most 24 characters and one of the part's changes, and `arrows` from one label to another |

A change is one of:

| It names | With |
|---|---|
| A whole file | `path` |
| Every file that changes in a folder | `path`, ending in `/` |
| A definition | `path`, and the `id` that [`dffy --json --outline`](json.md) gives it. `outside` is what changes outside any |
| Some lines | `path`, and the first and last lines, `start` and `end`. `"side": "old"` is for lines of the older version |
| Code the change leaves alone, to read beside it | `path`, `start` and `end` in the newer version, and `"unchanged": true` |

A change may be in several parts. A part may name a file and some changes of it too. It lists those apart, and the file has the rest.

`text` may have paragraphs, lists, `**bold**` and code in backticks, as in Markdown.

Everything named must be in the diff, but for what's `unchanged`. When something isn't, nothing is written, and `apply` lists every problem by part, with the closest names there are. Once it's written, `apply` prints what no part names, down to lines: code first, then tests, docs and other files. Lines that only import, and blank ones, have nothing in them to read. They're said apart, as `imports in 3 files`, and don't keep a file from being covered.

## Which changes it's of

| The diff | Its walkthrough is |
|---|---|
| Uncommitted changes, staged or not, or since a checkpoint | The branch's |
| A range that ends at what's checked out, such as `main..` or `HEAD^!` | The branch's |
| A review whose newest commit is checked out on a branch | The branch's |
| Any other review | The review's |
| Any other range | That range's, as you typed it |
| Shown reversed, with `-R` | Its own |

So one written before a commit is still there after it. With no branch checked out, it's that commit's.

A diff shows what it has of each part, as `2 of 8 in this diff`, and leaves out parts it has nothing of. With nothing of any part, the overview has no parts, and says there's a walkthrough that isn't about this diff.

## After an edit

A part keeps its changes by name. After an edit:

- A definition, a file or a folder stays in its part, marked `changed since`.
- Lines are found again by their text. Once that changes, they leave the part.
- A definition that's gone or has another name leaves the part, which then says how many of its changes are left.

Changes in no part are `NOT COVERED`. When only imports and blank lines are left, the overview says `COVERED`, `everything but imports in 3 files`, and they still open from there.

## What you read

In the viewer you [mark what you read](viewer.md#marking-what-you-read). A mark is on the code, not on the part:

- A change that's in two parts is read in both. Where a part names some lines of a change, those have a mark of their own.
- Marks stay when you restart dffy, commit, or get another walkthrough, whatever its parts are.
- They're of the change that the walkthrough is of, by the table above. A change without one has marks too.

A change is read for as long as its code is what you read. After an edit it isn't, nor once it removes other lines than it did, as it may after a rebase. If you commit only some of it, what's left stays read. If you read an edit and then open a diff where the same definition changes more, as `main..` may, it isn't read there.

## Where it's kept

The last 20 walkthroughs are in `dffy/walkthrough.json` in the repository's git directory, shared by its worktrees. What you read of the last 20 changes is in `dffy/read.json` beside it. It has paths, names and hashes, and no code.
