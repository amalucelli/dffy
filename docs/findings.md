# Findings

A finding is a problem that a reviewer saw in a change: a coding agent, a review command or skill, or a person with a script. Each is a [comment thread](comments.md) on its lines. [The overview](viewer.md#checking-a-change) lists them beside what there's to decide, where you have them fixed or accept them.

```sh
dffy findings                            # those in the uncommitted changes
dffy findings main..                     # in other revisions
dffy findings apply --as claude          # add some, read as JSON from stdin
```

Findings are experimental: they can still change between releases.

Put the revisions after the options, as in `dffy findings apply --as claude main..`. Only [paths](#what-was-checked) go after them. `--json` prints findings as `apply` reads them.

Any review can give what it found. Ask your agent to run the one you like and put the result in dffy: `dffy agents show` tells it how ([agents.md](agents.md)). An agent without a shell uses [the MCP server](mcp.md#add_findings). To have dffy ask an agent itself, press `C` on the overview.

## The JSON

A list, an object with the list in `findings`, or an object a line:

```json
{
  "path": "src/orders.py",
  "start": 12,
  "end": 14,
  "check": "wrong",
  "says": "An order cancelled twice is paid back twice.",
  "because": "The shop loses the money.",
  "harm": "loses",
  "known": "ran"
}
```

| Field | What |
|---|---|
| `path` | A file of the change |
| `start`, `end` | The first and last lines, 1-based, in or near what changes. Without `end` it's one line |
| `side` | `old` for lines as they were before. Left out, it's `new` |
| `check` | `wrong`, `unsafe`, `slow`, `untested`, `simpler`, or a name of your own of at most 24 characters |
| `says` | What's wrong, at most 200 characters |
| `because` | What happens because of it, at most 400 characters |
| `harm` | `loses` when it loses work or crashes, `wrong`, or `minor`. Left out, it's `wrong` |
| `known` | `ran` when the reviewer ran the code and saw it, `traced` when they followed the code to it, `suspects` when neither |

At once there are at most 100. With anything wrong in any, such as lines that aren't in the change, nothing is written, and `apply` lists every problem.

A finding with the same `check` as one that's there, on some of the same lines, isn't added again: the thread names both reviewers. One you resolved comes back only once its code changed.

### What was asked for

A reviewer that knows what the change was asked to do can say how much of it is done:

```json
{
  "asked": "Pay back a cancelled order",
  "state": "part",
  "missing": "An order paid by card isn't paid back.",
  "path": "src/orders.py",
  "start": 8,
  "end": 10
}
```

| Field | What |
|---|---|
| `asked` | One thing that was asked for, at most 200 characters. There are at most 8 |
| `state` | `done`, `part`, `missing`, or `extra` for something large that nobody asked for |
| `missing` | What's still to do of what's done in `part` |
| `path`, `start`, `end`, `side` | The lines that do it. With none in the change it's shown as not found, whatever `state` says |

These are no threads. The overview lists them under `YOU ASKED FOR`.

### What was checked

`--checked <what>` says what the review looked for, as `everything`, one of the checks or a name of your own. The overview then says that it was checked, by whom and when, with nothing found too. It also says how many files changed since, and how many weren't checked.

When it was only some of the files, name them, or their folders, last, after `--`:

```sh
dffy findings apply --as claude --checked unsafe -- src/orders.py src/bank/
dffy findings apply --as claude --checked unsafe main.. -- src/orders.py
```

Paths are from the repository's root, as in the JSON. Only those files count as checked, and what an earlier check of the same said of the others stays. So does what it said of what was asked for: a review of some files can say that something is done, not that it's missing. When none of the paths is in the change, nothing is written.

## Where it's kept

The threads are in the [comments file](comments.md#the-file-version-1), each with its `finding`. What was checked of the last 20 changes, and what was asked for, is in `dffy/checked.json` in the repository's git directory, shared by its worktrees.
