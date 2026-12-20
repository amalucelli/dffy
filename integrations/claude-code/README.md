# dffy for Claude Code

A Claude Code plugin. With it:

- `f` (one thread) and `h` (all your open threads) in dffy hand review threads to a Claude Code session already running in the same working tree, instead of starting a new agent.
- `` ` `` in dffy asks the session that edited files there to explain its change, in parts that dffy shows ([docs/walkthrough.md](../../docs/walkthrough.md)).
- dffy keeps what you ask Claude Code for, on this machine, to show beside the changes it makes. `keep-prompts = false` in dffy's config turns that off ([docs/asked.md](../../docs/asked.md)).

```sh
claude plugin marketplace add amalucelli/dffy
claude plugin install dffy@dffy
```

It needs a `dffy` with `dffy comments listen` and `dffy asked` on `PATH`. What a dffy doesn't have, the plugin leaves out. [docs/agents.md](../../docs/agents.md#claude-code) says how to use it and turn it off.

| File | What it does |
|---|---|
| `monitors/monitors.json` | Runs `dffy comments listen` for the session's life. What it prints wakes the session. |
| `hooks/hooks.json` | Gives each session `hooks/session-start.json`. Reports each prompt and file edit with `dffy comments listening`, so dffy can tell sessions apart. Hands dffy each prompt's words with `dffy asked add`. |
| `hooks/session-start.json` | What a session is told: how to take a hand-over or a request to explain its change, and what not to do. |

For whoever changes it:

- Any exit of the monitor's command, 0 included, starts a turn in the session. So without `dffy comments listen` it sleeps, and its stderr is dropped.
- The monitor is probed by its `--help`, not by a version. A dffy without `comments` reads the words as a diff's arguments and prints that help, so the probe looks for `--takes` in it, and then for `--key`. dffy never sends a request to explain a change to a listener that didn't say it takes one. dffy's tests run the command.
- `$PPID` is the Claude process for the monitor and the hooks alike, and stays the same through `/clear`. It's written without braces: Claude Code substitutes `${…}` in a monitor's command itself.
- The hooks but the first are `async`, print nothing and always exit 0, whichever dffy runs. What a prompt's hook prints would reach Claude as context.
- `dffy asked add` reads the hook's JSON on stdin, so it's a hook of its own. dffy's tests run its line from `hooks.json`.
- `plugin.json` has no `version`, so each commit is one to update to. A version there would hold everyone on their copy until it's changed.

Check it with `claude plugin validate integrations/claude-code` and `claude plugin validate .` at the repository root, which has the marketplace.
