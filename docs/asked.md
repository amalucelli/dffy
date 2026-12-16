# What you asked for

dffy can keep what you ask your coding agent for, so that a change can be shown beside what it was meant to do.

```sh
dffy asked                    # what's kept for this working tree
dffy asked rm 3f2a91c0        # delete one
dffy asked rm --all           # delete all of it
```

With dffy's [Claude Code plugin](agents.md#claude-code) installed, each prompt you type is kept, on this machine alone and for 30 days. [Another agent](#another-agent) can hand its prompts over the same way. `keep-prompts = false` in the [config file](config.md) turns it off.

[The overview](viewer.md#the-overview) shows the prompts a change is about. The first time it does in a repository, it says how they're kept and how to stop that.

```
$ dffy asked
3f2a91c0 claude, 2026-12-10T10:42:07Z, branch quiet-flag
  Add a --quiet flag that prints only errors.

b81e07d4 claude, 2026-12-10T11:03:51Z, branch quiet-flag
  It should also silence the progress bar.
```

## What's kept

Prompts can hold secrets, such as a token in a log you paste. This is what's kept of them:

| | |
|---|---|
| What | The prompt's text, when you sent it, to which agent, and the branch and commit checked out then. Text you write by hand for a change is kept the same way. |
| Where | `dffy/asked.json` in the working tree's git directory: `.git/dffy/asked.json`, or `.git/worktrees/<name>/dffy/asked.json` in a linked worktree. Only you can read it. |
| Until when | 30 days, or until 200 later ones came. What's older is deleted the next time the viewer closes there, or dffy reads or writes the file. Deleting the worktree deletes it too. |
| How much | Up to 8KB of each prompt. The middle of a longer one is left out. Text you write by hand is kept whole, up to 64KB, and longer text isn't taken. |
| Who gets it | No one, until you have an agent [read a change](viewer.md#decisions-by-an-agent). Then what you asked for goes to that agent with the change, and the question before it starts says so: `enter: sends the change's 61 files twice to claude, in a few minutes, with your prompts`. It never goes to a code host, and dffy itself never sends anything over the network. |

dffy leaves out what it can tell isn't a request of yours:

- a command to the agent: a prompt that starts with a word like `/model`, with no other slash in it;
- the marks that stand for pasted images, such as `[Image #1]`;
- a subagent's prompt, and what an agent tells itself in a pair of tags, such as `<task-notification>`;
- the line that [hands threads over](viewer.md#sending-to-a-running-session), and what dffy itself asks an agent;
- a prompt typed outside a git working tree, or in a repository that belongs to another user;
- the same prompt again at the same commit, as one on a schedule.

It can't always tell. A prompt that another program or another Claude Code session sends looks like yours and is kept, and one of yours that starts with `/tmp` is left out.

With `keep-prompts = false`, no new prompt is kept and those already kept aren't shown or sent. `dffy asked rm --all` deletes them. It deletes this working tree's, so run it in each.

dffy doesn't change a file it can't read, such as one a newer dffy wrote. `dffy asked` says so, and `dffy asked rm --all` deletes that too.

## Which prompts a diff is about

| Diff | Prompts |
|---|---|
| Uncommitted changes, also `--staged` and `--unstaged` | Those sent on this branch since its last commit |
| A range, a commit or a review whose newer side is checked out | Those sent on this branch between the commit both sides have in common and the newer one |
| A revision or `--since-checkpoint` against the working tree | Those sent on this branch since |
| Anything else | None |

Only prompts sent in this working tree count. dffy shows too few rather than the wrong ones:

- A commit in the middle of the work leaves the prompts before it to that commit.
- A new branch starts without prompts, even when the work was asked for before it was made.
- After a rebase or an amend, the prompts from before it aren't about the uncommitted changes. A branch rebased onto a newer commit loses those sent before that commit was made.

What you write by hand stands for the prompts before it. Prompts you send after it come after it. For uncommitted changes it lasts until you commit, and for a review as long as it's kept.

## Another agent

`dffy asked add --as <name>` keeps a prompt. It's for an agent's hook: it reads the JSON the hook gets on stdin, prints nothing and exits 0, whether or not it kept anything.

```sh
echo '{"prompt":"Add a --quiet flag.","cwd":"/home/ada/src/widgets"}' | dffy asked add --as claude
```

| Field | Meaning |
|---|---|
| `prompt` | What the user typed. |
| `cwd` | Optional: the directory it was typed in, which says which working tree it's about. `-C` comes before it. Without either, it's the directory dffy runs in. |
| `agent_id` | Optional: the prompt is a subagent's, and isn't kept. |

Other fields are ignored. With `DFFY_ASK` set in its environment it keeps nothing, which is how dffy's own questions to an agent are left out.

| Agent | What it offers |
|---|---|
| Claude Code | A `UserPromptSubmit` hook, which dffy's plugin has. |
| Codex | A `UserPromptSubmit` hook with the same fields. Add one that runs `dffy asked add --as codex >/dev/null 2>&1 \|\| true` to your `hooks.json`, then trust it with `/hooks`. |
| Pi | No hooks that run a command, but an extension gets each prompt, as the `input` event's `text`, and can run it. |
| Amp | No hooks that run a command, but a plugin gets each prompt, on `agent.start`, and can run it. |
