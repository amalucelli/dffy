# AGENTS.md

dffy is a terminal diff viewer and review tool for git, written in Rust, that stays fast on repositories the size of the Linux kernel.

Read [docs/design.md](docs/design.md) before changing behavior. It has the rules a change follows. [docs/architecture.md](docs/architecture.md) maps the modules.

## Where code goes

- `crates/dffy-core`: the model. Diffs, rows, positions, navigation, search, blocks, annotation placement. No terminal code, no code-host knowledge.
- `crates/dffy/src/review`: the comments file, its threads and the review session. No viewer types.
- `crates/dffy/src/encode.rs`: the one JSON form of the model, for `--json`, MCP and the control API.
- `crates/dffy/src/{print.rs,pager,json.rs,mcp.rs,control}`: frontends, thin over the model and the review layer.
- `crates/dffy/src/tui`: the viewer. How things look and how keys map to actions.
- `crates/dffy/src/plugin`: running plugins, and their protocols on dffy's side.
- `plugins/*`: plugins, each a program of its own. Code-host logic lives only here.
- `crates/xtask`: the perf gate and the comparison with other tools.
- `design`: the logo and the colors. Its generator writes the logo files, the site's `tokens.css`, the app's `dffy-dark` and `dffy-light` themes (`crates/dffy/src/theme/dffy.rs`) and the style guide ([design/README.md](design/README.md)).
- `www`: the website, dffy.dev, in Astro, with its own Taskfile. Its docs pages are `docs/*.md` and its changelog is `CHANGELOG.md`, read at build. Its mocks are dffy screens `task capture` records there.

## Before calling work done

1. `task dffy:fmt:check`
2. `task dffy:lint`: clippy on every crate and target with all features. Warnings are errors.
3. Targeted tests for what changed: `cargo nextest run -p <crate> <filter>`. `task dffy:test` runs everything.
4. `task dffy:docs:check`. After changing a config key, an action, a default key or a remembered setting, run `task dffy:docs` first.
5. `task typos`
6. Anything on startup, scrolling, drawing or another hot path: `task dffy:perf -- --rev main --only <groups>` with `DFFY_BENCH_REPO` set ([docs/benchmarks.md](docs/benchmarks.md)), and report before and after. The gate that counts runs on the reference Linux machine.

## Rules

- `task ci:quick` and `task ci:complete` post to GitHub: leave them to the user. `task ci` doesn't.
- Failing test first when behavior changes.
- Stub programs in tests are files under `tests/fixtures/stubs/`, never shell inline in a test.
- Docs state the current contract. History and measurements go in commits and pull requests.
- The CHANGELOG says what changed for users, one line each: never why it was decided, what was weighed, or how it was measured.
- A brief that hands docs or CHANGELOG work to another agent restates the two rules above.
