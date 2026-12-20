# What you asked for

dffy can keep the prompts you give your coding agent, so [the overview](viewer.md#the-overview) can show a change beside what it was meant to do.

```sh
dffy asked                    # what's kept for this working tree
dffy asked rm 3f2a91c0        # delete one
dffy asked rm --all           # delete all of it
```

With the [Claude Code plugin](agents.md#claude-code) installed, every prompt you type is kept. [Codex](#codex) and [Pi](#pi) need a few lines of setup. To stop it, set `keep-prompts = false` in the [config file](config.md). dffy then keeps no new prompts, and doesn't show or send the ones it has.

## What's kept

Prompts can hold secrets, such as a token in a log you paste. This is what dffy keeps, and where:

| | |
|---|---|
| What | The prompt's text, when you sent it, to which agent, and the branch and commit checked out. |
| Where | `.git/dffy/asked.json`, or `.git/worktrees/<name>/dffy/asked.json` in a linked worktree. Only you can read it. |
| How long | 30 days, or until 200 later ones come. Deleting the worktree deletes it. |
| How much | Up to 8KB of each prompt. |
| Who gets it | Only an agent you ask to [read](viewer.md#decisions-by-an-agent) or [check](viewer.md#checking-a-change) a change. Never a code host. |

dffy skips what isn't a request of yours: slash commands, subagent prompts, dffy's own asks, and prompts typed outside a git working tree.

`dffy asked rm --all` deletes only this working tree's prompts, so run it in each one.

A diff shows the prompts sent on its branch in this working tree since its base: the last commit for uncommitted changes, or the commit both sides share for a range or a review. A branch you rename, or make after the work began, has those from before too, by the commits they were sent at.

## Codex

Add this to `~/.codex/hooks.json`, beside any hooks you have there:

```json
{
  "hooks": {
    "UserPromptSubmit": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "dffy asked add --as codex >/dev/null 2>&1 || true"
          }
        ]
      }
    ]
  }
}
```

Then run `/hooks` in Codex and trust it. Codex skips a hook until you do.

## Pi

Save this as `~/.pi/agent/extensions/dffy.ts`, then run `/reload` in Pi:

```ts
import { spawn } from "node:child_process";

export default function (pi) {
  pi.on("input", (event, ctx) => {
    if (event.source !== "interactive") return;
    const dffy = spawn("dffy", ["asked", "add", "--as", "pi"], {
      stdio: ["pipe", "ignore", "ignore"],
    });
    dffy.on("error", () => {});
    dffy.stdin.on("error", () => {});
    dffy.stdin.end(JSON.stringify({ prompt: event.text, cwd: ctx.cwd }));
  });
}
```

## Another agent

If your agent has a hook that runs on each prompt, it can hand prompts to `dffy asked add --as <name>`. It reads `{"prompt","cwd"?,"agent_id"?}` on stdin, prints nothing, and always exits 0. A prompt with an `agent_id` is a subagent's and isn't kept.

For example, to keep one prompt:

```sh
echo '{"prompt":"Add a --quiet flag.","cwd":"/home/ada/src/widgets"}' | dffy asked add --as claude
```

An Amp plugin can run it on each prompt.
