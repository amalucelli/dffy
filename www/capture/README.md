# Capturing the mocks

`capture.py` records the site's terminal mocks in `www/src/mocks/`: real dffy screens, driven by dffy's keys in background Rex windows. The JSON is committed, so building the site needs neither Rex nor dffy.

It needs:

- [Rex](https://www.superlogical.com/rex), running. The capture windows open in a session of their own, which no client shows. A window a client shows can't be resized, and the run stops.
- The release build of dffy and its renderers: `cargo build --release -p dffy -p dffy-render-markdown -p dffy-render-mermaid`.
- git and Python 3.11 or later. Nothing else: the code host and the agent are stubs (`stubs/`).

```sh
python3 -I www/capture/capture.py           # every scene, from the repository's root
python3 -I capture/capture.py hero          # one scene, from www/
python3 -I capture/capture.py --check       # capture each twice, say where they differ
```

`--show` prints each frame's text as it's kept.

Each scene is recorded twice: in dffy's `dffy-dark` theme and in `dffy-light`, each on a terminal of the colors `terminal.json` gives that scheme. `design/` generates that file; don't edit it. A mock has its frames once, as runs of a style's index and text, and two style tables of the same length: `styles` for dark and `light`. A style without `fg` or `bg` is in the terminal's own text color or background, which the site draws. The run stops when the two recordings show different text, naming the scene, the frame and the line.

The themes scene is recorded once, each frame in another theme on that theme's background, the frame's `bg`. Its styles always have an `fg`, and it has no `light` table.

Each scene builds the fixture repository (`fixture.py`, files in `fixture/`) afresh in a temporary directory, with fixed authors and dates, so every run has the same commits.

The walkthrough scene's words are in `fixture/plans-walkthrough.json`, about the change in `fixture/plans/`. `dffy walkthrough apply` refuses one that names code the change doesn't have, and the run then stops with what's wrong.

The checking scene's problems are in `stubs/agent.py`, about the same change, and `fixture/plans-fix/` fixes the first. They have to be true of that code, so read them again when it changes.
