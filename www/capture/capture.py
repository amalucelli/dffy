"""Records the site's terminal mocks: real dffy screens, reached by dffy's own
keys in background Rex windows, saved as JSON in www/src/mocks/.

Each scene builds the fixture repository afresh (fixture.py), runs the
release build of dffy on it at a fixed size, presses the keys a visitor
presses in the mock, and keeps each screen as runs of styled text. Plugins
are the release renderers and stubs for the code host and the agent
(stubs/), so no frame depends on a network, a model or the clock beyond
"just now". The screens are read as assets/src/html2svg.py reads them for
the README's images.

A scene is recorded twice, in the dark and the light scheme of terminal.json:
dffy in the scheme's theme, on a terminal of the scheme's colors. Both show
the same text, so a mock has its frames once and a style table for each
scheme, `styles` (dark) and `light`, which its runs index alike. A style
leaves out a color that is its terminal's own, for the site to draw.

    python3 -I www/capture/capture.py            # every scene
    python3 -I www/capture/capture.py hero pr    # some of them
"""

import argparse
import gzip
import html.parser
import json
import re
import select
import shutil
import subprocess
import sys
import tempfile
import time
import unicodedata
from collections.abc import Callable, Iterable, Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field
from itertools import zip_longest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
RELEASE = ROOT / "target" / "release"
OUT = ROOT / "www" / "src" / "mocks"

sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import fixture  # noqa: E402

SIZES = {"wide": (150, 44), "phone": (48, 40)}


Rgb = tuple[int, int, int]


def rgb(hex_: str) -> Rgb:
    return (int(hex_[1:3], 16), int(hex_[3:5], 16), int(hex_[5:7], 16))


@dataclass(frozen=True, slots=True)
class Terminal:
    """What a Rex block is given as its colors: the background dffy asks it
    for, and what `var(--vt-palette-N)` in Rex's HTML stands for."""

    theme: str
    bg: Rgb
    fg: Rgb
    palette: tuple[Rgb, ...] = ()


SCHEMES = {
    scheme: Terminal(t["theme"], rgb(t["bg"]), rgb(t["fg"]), tuple(rgb(c) for c in t["palette"]))
    for scheme, t in json.loads((HERE / "terminal.json").read_text()).items()
}

CONFIG = """\
context = 3
wrap = true
syntax-diff = false
indicators = background
modified-lines = added-removed
tips = false
tree-width = 24
render = md:markdown mmd:mermaid
review = github
"""


class CaptureError(Exception):
    pass


# Screens


Style = tuple[tuple[str, object], ...]
Cell = tuple[str, Style]


# Palette indexes the terminal has no color for, drawn in its text color, for
# the run's report.
UNMAPPED: set[str] = set()


def color(value: str, terminal: Terminal) -> Rgb:
    m = re.fullmatch(r"var\(--vt-palette-(\d+)\)", value)
    if m:
        index = int(m.group(1))
        if index < len(terminal.palette):
            return terminal.palette[index]
        UNMAPPED.add(f"palette {index} in {terminal.theme}")
        return terminal.fg
    m = re.fullmatch(r"rgb\((\d+), (\d+), (\d+)\)", value)
    if m:
        r, g, b = (int(x) for x in m.groups())
        return (r, g, b)
    raise CaptureError(f"unknown color {value!r}")


def mix(a: Rgb, b: Rgb, t: float) -> Rgb:
    r, g, bl = (round(x + (y - x) * t) for x, y in zip(a, b, strict=True))
    return (r, g, bl)


def hexc(c: Rgb) -> str:
    return "#%02x%02x%02x" % c


class Screen(html.parser.HTMLParser):
    """The cells of `rex capture --format=html`, each with the style the
    mocks draw it in: colors as hex, the screen's own colors left out, and
    dimmed text mixed into its color."""

    def __init__(self, terminal: Terminal) -> None:
        super().__init__(convert_charrefs=True)
        self.terminal = terminal
        self.stack: list[dict[str, object]] = [{}]
        self.rows: list[list[Cell]] = [[]]
        self.unknown: set[str] = set()

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        style = dict(self.stack[-1])
        for part in (dict(attrs).get("style") or "").split(";"):
            key, _, value = part.partition(":")
            key, value = key.strip(), value.strip()
            if key == "color":
                style["fg"] = color(value, self.terminal)
            elif key == "background-color":
                style["bg"] = color(value, self.terminal)
            elif key == "font-weight" and value == "bold":
                style["b"] = 1
            elif key == "font-style" and value == "italic":
                style["i"] = 1
            elif key.startswith("text-decoration") and "underline" in value:
                style["u"] = 1
            elif key == "opacity":
                style["d"] = 1
            elif key == "filter" and value == "invert(100%)":
                style["inv"] = 1
            elif key not in ("", "display", "font-family", "white-space", "text-decoration-style"):
                self.unknown.add(f"{key}: {value}")
        self.stack.append(style)

    def handle_endtag(self, tag: str) -> None:
        self.stack.pop()

    def handle_data(self, data: str) -> None:
        style = self.stack[-1]
        for ch in data:
            if ch == "\n":
                self.rows.append([])
            else:
                self.rows[-1].append((ch, drawn(ch, style, self.terminal)))


def drawn(ch: str, style: dict[str, object], terminal: Terminal) -> Style:
    """A cell's style as the mocks keep it: no bg and no fg where they're the
    terminal's own, which the site draws."""
    bg = style.get("bg")
    if style.get("inv"):
        # Rex draws reverse video as a CSS filter; a terminal swaps the colors.
        fg = style.get("fg", terminal.fg)
        style = {**style, "fg": bg if isinstance(bg, tuple) else terminal.bg, "bg": fg}
        bg = style["bg"]
    if ch == " " and not style.get("u"):
        # A blank looks the same whatever its text style.
        return (("bg", hexc(bg)),) if isinstance(bg, tuple) and bg != terminal.bg else ()
    out: dict[str, object] = {}
    fg = style.get("fg", terminal.fg)
    if isinstance(fg, tuple) and style.get("d"):
        fg = mix(bg if isinstance(bg, tuple) else terminal.bg, fg, 0.5)
    if isinstance(fg, tuple) and fg != terminal.fg:
        out["fg"] = hexc(fg)
    if isinstance(bg, tuple) and bg != terminal.bg:
        out["bg"] = hexc(bg)
    for flag in ("b", "i", "u"):
        if style.get(flag):
            out[flag] = 1
    return tuple(out.items())


def parse(page: str, rows: int, terminal: Terminal) -> tuple[list[list[Cell]], set[str]]:
    screen = Screen(terminal)
    screen.feed(page)
    # Rex ends its output with a line break, which starts no row.
    if screen.rows and not screen.rows[-1]:
        screen.rows.pop()
    lines = screen.rows[-rows:] if len(screen.rows) > rows else screen.rows
    while len(lines) < rows:
        lines.append([])
    return lines, screen.unknown


VT_TOKEN = re.compile(r"\x1b\[([0-9;:?]*)([A-Za-z])|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|(.)", re.S)


def unwritten(page: str, lines: list[list[Cell]]) -> list[list[Cell]] | None:
    """lines with the cells nothing was written to since they were cleared
    as plain blanks, or None where page shows other text. Rex's HTML draws
    such a cell in the style of the run before it, so a blank a program
    skipped after a reversed or colored run would come out colored;
    `rex capture --format=vt` of the same screen, page, moves the cursor
    over those cells instead."""
    rows = page.split("\n")
    if rows and not rows[-1]:
        rows.pop()
    rows = rows[-len(lines) :]
    rows += [""] * (len(lines) - len(rows))
    out: list[list[Cell]] = []
    for y, (row, line) in enumerate(zip(rows, lines, strict=True)):
        # One entry a character, as the HTML has them, and None for an
        # unwritten cell.
        cells: list[str | None] = []
        for m in VT_TOKEN.finditer(row):
            params, final, ch = m.groups()
            if ch is not None:
                cells.append(ch)
            elif final == "C":
                cells += [None] * int(params or 1)
            elif final is not None and final != "m":
                raise CaptureError(f"unexpected sequence {m.group()!r} in row {y + 1} of the VT capture")
        cells += [None] * (len(line) - len(cells))
        if len(cells) != len(line) or any(c is not None and c != ch for c, (ch, _) in zip(cells, line, strict=True)):
            return None
        out.append([(" ", ()) if c is None else cell for c, cell in zip(cells, line, strict=True)])
    return out


def plain(lines: list[list[Cell]]) -> str:
    return "\n".join("".join(ch for ch, _ in row).rstrip() for row in lines).rstrip()


def trimmed(row: list[Cell]) -> list[Cell]:
    end = len(row)
    while end and row[end - 1] == (" ", ()):
        end -= 1
    return row[:end]


# A variant's styles, each once, by index: a cell's style in every scheme the
# variant has a table for.
Styles = dict[tuple[Style, ...], int]


def runs(row: Iterable[tuple[str, tuple[Style, ...]]], styles: Styles) -> list[list[object]]:
    out: list[list[object]] = []
    for ch, style in row:
        i = styles.setdefault(style, len(styles))
        if out and out[-1][0] == i:
            out[-1][1] = str(out[-1][1]) + ch
        else:
            out.append([i, ch])
    return out


# Driving dffy in Rex


def rex(*args: str, stdin: str | None = None) -> str:
    done = subprocess.run(["rex", *args], input=stdin, capture_output=True, text=True)
    if done.returncode != 0:
        raise CaptureError(f"rex {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout


@dataclass(slots=True)
class Viewer:
    """dffy running in a Rex block of the capture session."""

    session: str
    block: str
    cols: int
    rows: int
    terminal: Terminal

    def target(self) -> list[str]:
        return ["-s", self.session, "-b", self.block]

    def press(self, key: str) -> None:
        if key == "space":
            rex("send", *self.target(), "--", " ")
        elif len(key) == 1:
            rex("send", *self.target(), "--", key)
        else:
            rex("send-key", *self.target(), key)

    def resize(self) -> bool:
        """Sets the block's size, and says whether it has it: Rex holds a
        resize back while a client shows the window."""
        rex("block", "call", *self.target(), "resize", json.dumps({"columns": self.cols, "rows": self.rows}))
        size = json.loads(rex("block", "call", *self.target(), "size"))
        return bool((size["columns"], size["rows"]) == (self.cols, self.rows))

    def frame(self, expect: str | None, timeout: float) -> list[list[Cell]]:
        """A screen to keep, at the block's size."""
        for _ in range(3):
            lines = self.settle(expect, timeout)
            if len(lines) == self.rows and max(len(row) for row in lines) <= self.cols and self.resize():
                return lines
            print(f"capture: the block lost its {self.cols}x{self.rows} size; sizing it again", file=sys.stderr)
            time.sleep(1)
        raise CaptureError(f"the block won't stay {self.cols}x{self.rows}; keep the capture session out of view")

    def type(self, text: str) -> None:
        rex("send", *self.target(), "--", text)

    def tap(self, line: str, word: str) -> None:
        """Clicks word on the first row showing line, as a tap would: keys
        such as c and K then act on that line rather than the top one."""
        rows = plain(self.settle(line, 5)).split("\n")
        y = next(i for i, row in enumerate(rows) if line in row)
        x = rows[y].index(line) + line.index(word) + len(word) // 2
        # An SGR mouse press and release, at 1-based cells.
        self.type(f"\x1b[<0;{x + 1};{y + 1}M\x1b[<0;{x + 1};{y + 1}m")

    def gone(self, note: str) -> None:
        """Waits until the screen no longer shows note."""
        deadline = time.monotonic() + 15
        while note in plain(self.cells()):
            if time.monotonic() > deadline:
                raise CaptureError(f"the screen kept showing {note!r}")
            time.sleep(0.2)

    def cells(self) -> list[list[Cell]]:
        for _ in range(5):
            lines, unknown = parse(rex("capture", *self.target(), "--format=html"), self.rows, self.terminal)
            for u in sorted(unknown):
                print(f"capture: unknown style {u!r}, drawn without it", file=sys.stderr)
            # Two captures: the screen may change between them.
            shown = unwritten(rex("capture", *self.target(), "--format=vt"), lines)
            if shown is not None:
                return shown
            time.sleep(0.1)
        raise CaptureError("the HTML and VT captures kept showing different text")

    def settle(self, expect: str | None, timeout: float) -> list[list[Cell]]:
        """The screen once its cells, colors included, stopped changing,
        showing expect. Highlighting and dimming can come after the text."""
        deadline = time.monotonic() + timeout
        last: list[list[Cell]] = []
        stable = 0
        while True:
            time.sleep(0.12)
            lines = self.cells()
            text = plain(lines)
            shown = expect is None or expect in text
            stable = stable + 1 if lines == last and shown else 0
            if stable >= 3:
                return lines
            if time.monotonic() > deadline:
                if not shown:
                    raise CaptureError(f"the screen never showed {expect!r}:\n{text}")
                print(f"capture: the screen kept changing for {timeout:g}s; kept as it was", file=sys.stderr)
                return lines
            last = lines


@dataclass(slots=True)
class Run:
    """What one variant of a scene runs in: a fresh fixture, dffy's own
    config, state and runtime directories, and the stubs on PATH."""

    work: Path
    repo: Path
    env: dict[str, str]
    session: str
    viewer: Viewer | None = None
    background: list[subprocess.Popen[str]] = field(default_factory=list)

    def dffy(self, *args: str, stdin: str | None = None) -> str:
        done = subprocess.run(
            [str(self.work / "bin" / "dffy"), "-C", str(self.repo), *args],
            input=stdin,
            env=self.env,
            cwd=self.repo,
            capture_output=True,
            text=True,
        )
        if done.returncode != 0:
            raise CaptureError(f"dffy {' '.join(args)}: {done.stderr.strip()}")
        return done.stdout

    def apply(self, ops: list[dict[str, object]], author: str | None = None) -> None:
        self.dffy("comments", "apply", *(["--as", author] if author else []), stdin=json.dumps(ops))

    def on(self, path: str, first: str, count: int = 1) -> dict[str, object]:
        """A comment's place on count new-side lines of path, from the one
        that reads first, as the comments file takes it."""
        lines = (self.repo / path).read_text().split("\n")
        start = lines.index(first) + 1
        end = start + count - 1
        anchor = {
            "before": lines[max(start - 3, 0) : start - 1],
            "lines": lines[start - 1 : end],
            "after": lines[end : end + 2],
        }
        return {"path": path, "side": "new", "start": {"new": start}, "end": {"new": end}, "anchor": anchor}

    def threads(self) -> list[dict[str, object]]:
        comments = json.loads(self.dffy("comments", "--json"))["comments"]
        if not isinstance(comments, list):
            raise CaptureError("dffy comments --json listed no comments")
        return comments

    def start(self, argv: list[str], cols: int, rows: int, terminal: Terminal) -> Viewer:
        """A viewer of dffy argv, in terminal's theme, in a block of cols by
        rows of terminal's colors."""
        gate = self.work / f"go-{time.monotonic_ns()}"
        dffy = [str(self.work / "bin" / "dffy"), *argv, "--theme", terminal.theme]
        environment = [f"{k}={v}" for k, v in self.env.items()]
        # dffy starts only once the block has its size: a viewer that opens
        # narrow lays out for a phone and keeps the tree closed.
        script = 'while [ ! -e "$0" ]; do sleep 0.05; done; exec env -i "$@"'
        made = rex(
            "run", "-s", self.session, "--focus=false", "--json", "--shell=none",
            "--cwd", str(self.repo), "--",
            "/bin/sh", "-c", script, str(gate), *environment, *dffy,
        )  # fmt: skip
        block = json.loads(made)["block_ids"][0]
        viewer = Viewer(self.session, block, cols, rows, terminal)
        colors = {
            "background": hexc(terminal.bg),
            "foreground": hexc(terminal.fg),
            "palette": [f"{i}={hexc(c)}" for i, c in enumerate(terminal.palette)],
        }
        rex("block", "call", *viewer.target(), "set_theme", json.dumps(colors))
        if not viewer.resize():
            raise CaptureError(f"the block won't take {cols}x{rows}; keep the capture session out of view")
        gate.touch()
        self.viewer = viewer
        # Ready once dffyd lists the viewer, found by its process as other
        # viewers may run in the repository.
        for _ in range(50):
            time.sleep(0.1)
            process = json.loads(rex("block", "call", *viewer.target(), "process"))
            pid = (process.get("child") or {}).get("pid")
            views = json.loads(self.dffy("ctl", "--json", "views")).get("views", [])
            if any(v.get("pid") == pid for v in views):
                return viewer
        raise CaptureError(f"no viewer registered for dffy {' '.join(argv)}")

    def listen(self, name: str) -> subprocess.Popen[str]:
        """A coding agent's session listening for threads, as Claude Code's
        dffy plugin starts one."""
        p = subprocess.Popen(
            [str(self.work / "bin" / "dffy"), "-C", str(self.repo), "comments", "listen", "--as", name],
            env=self.env,
            stdout=subprocess.PIPE,
            text=True,
        )
        self.background.append(p)
        return p


@contextmanager
def run(tree: fixture.Tree, config: str) -> Iterator[Run]:
    with tempfile.TemporaryDirectory(prefix="dffy-cap-", dir="/tmp") as tmp:
        work = Path(tmp)
        repo = work / "limiter"
        fixture.build(repo, tree)
        bin_ = work / "bin"
        bin_.mkdir()
        for name in ("dffy", "dffy-render-markdown", "dffy-render-mermaid"):
            (bin_ / name).symlink_to(RELEASE / name)
        git = shutil.which("git")
        if git is None:
            raise CaptureError("git isn't on PATH")
        (bin_ / "git").symlink_to(git)
        for name, stub in (("dffy-agent", "agent.py"), ("dffy-review-github", "review.py")):
            wrapper = bin_ / name
            wrapper.write_text(f'#!/bin/sh\nexec "{sys.executable}" -I "{HERE / "stubs" / stub}" "$@"\n')
            wrapper.chmod(0o755)
        (work / "config" / "dffy").mkdir(parents=True)
        (work / "config" / "dffy" / "config").write_text(CONFIG + config)
        for d in ("home", "state", "cache", "data", "run"):
            (work / d).mkdir()
        env = {
            "HOME": str(work / "home"),
            "PATH": f"{bin_}:/usr/bin:/bin",
            "XDG_CONFIG_HOME": str(work / "config"),
            "XDG_STATE_HOME": str(work / "state"),
            "XDG_CACHE_HOME": str(work / "cache"),
            "XDG_DATA_HOME": str(work / "data"),
            "XDG_RUNTIME_DIR": str(work / "run"),
            "TERM": "xterm-256color",
            "COLORTERM": "truecolor",
            "LANG": "en_US.UTF-8",
            "TZ": "UTC",
            "EDITOR": "true",
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "GIT_CONFIG_NOSYSTEM": "1",
        }
        session = f"dffy-capture-{work.name}"
        rex("new", session, "--json")
        r = Run(work, repo, env, session)
        try:
            yield r
        finally:
            for p in r.background:
                p.kill()
            rex("kill", session)
            r.dffy("daemon", "stop")


# Scenes


@dataclass(frozen=True, slots=True)
class Frame:
    """A screen to keep, reached by pressing key, then typing typed, and
    showing expect. With again, key is pressed until expect shows, where how
    often that takes depends on the size of the screen."""

    caption: str
    key: str | None = None
    expect: str | None = None
    typed: str | None = None
    again: bool = False
    timeout: float = 8.0


@dataclass(frozen=True, slots=True)
class Press:
    """Keys pressed on the way to the next frame, whose screens aren't kept."""

    keys: tuple[str, ...]
    expect: str | None = None


@dataclass(frozen=True, slots=True)
class Do:
    """Something done outside the viewer, such as an agent's turn."""

    act: Callable[[Run], None]
    expect: str | None = None


Step = Frame | Press | Do


@dataclass(frozen=True, slots=True)
class Scene:
    name: str
    argv: Callable[[Run], list[str]]
    steps: Callable[[str], list[Step]]
    setup: Callable[[Run], None] = lambda r: None
    tree: fixture.Tree = "branch"
    agent: str = "claude"
    # Side by side on the wide variant. The fixture's lines fit a split
    # pane at 150 columns only in the files hero shows split.
    split: bool = False
    sizes: dict[str, tuple[int, int]] = field(default_factory=lambda: SIZES)


def capture(scene: Scene, variant: str, scheme: str, show: bool) -> list[tuple[Frame, list[list[Cell]]]]:
    """The scene's frames in one scheme, each with its screen."""
    cols, rows = scene.sizes[variant]
    frames: list[tuple[Frame, list[list[Cell]]]] = []
    # A layout rather than auto, so that s goes to the other one. Under 100
    # columns a configured split is drawn split all the same, so the phone
    # keeps auto.
    view = f"view = {'split' if scene.split else 'unified'}\n" if cols >= 100 else ""
    with run(scene.tree, f"{view}agent = {scene.agent}\n") as r:
        scene.setup(r)
        viewer = r.start(scene.argv(r), cols, rows, SCHEMES[scheme])
        last: list[list[Cell]] = []
        for step in scene.steps(variant):
            if isinstance(step, Do):
                step.act(r)
                viewer.settle(step.expect, 10)
                continue
            if isinstance(step, Press):
                for key in step.keys:
                    viewer.press(key)
                    viewer.settle(None, 3)
                viewer.settle(step.expect, 8)
                continue
            if step.key is not None:
                if step.expect is None:
                    raise CaptureError(f"{scene.name}: the {step.key} frame says nothing it must show")
                viewer.press(step.key)
                for _ in range(20 if step.again else 0):
                    if step.expect in plain(viewer.settle(None, 3)):
                        break
                    viewer.press(step.key)
            if step.typed is not None:
                viewer.settle(None, 3)
                viewer.type(step.typed)
            lines = viewer.frame(step.expect, step.timeout)
            if lines == last:
                raise CaptureError(f"{scene.name} {variant} {scheme}: {step.key} changed nothing on screen")
            last = lines
            frames.append((step, lines))
            print(f"  {variant} {scheme} {len(frames)} {step.key or '-'}: {step.caption}", file=sys.stderr)
            if show:
                print(plain(lines), file=sys.stderr)
    return frames


def paired(dark: list[Cell], light: list[Cell]) -> list[tuple[str, tuple[Style, ...]]] | None:
    """A row's cells with their style in each scheme, or None where the
    schemes show other text."""
    cells = list(zip_longest(trimmed(dark), trimmed(light), fillvalue=(" ", ())))
    if any(a != b for (a, _), (b, _) in cells):
        return None
    return [(ch, (style, light_style)) for (ch, style), (_, light_style) in cells]


def both(scene: Scene, variant: str, show: bool) -> dict[str, object]:
    """The variant as the mock has it, from a capture in each scheme."""
    cols, rows = scene.sizes[variant]
    styles: Styles = {}
    frames: list[dict[str, object]] = []
    dark, light = (capture(scene, variant, scheme, show) for scheme in ("dark", "light"))
    for (step, in_dark), (_, in_light) in zip(dark, light, strict=True):
        lines = []
        for y, (row, light_row) in enumerate(zip(in_dark, in_light, strict=True), start=1):
            cells = paired(row, light_row)
            if cells is None:
                raise CaptureError(
                    f"{scene.name} {variant}, frame {len(frames) + 1} ({step.key or 'first'}), line {y}: "
                    f"the schemes show different text\n  dark:  {plain([row])}\n  light: {plain([light_row])}"
                )
            lines.append(runs(cells, styles))
        frames.append({"key": step.key, "caption": step.caption, "lines": lines})
    wide = {ch for _, screen in dark for row in screen for ch, _ in row if unicodedata.east_asian_width(ch) in "WF"}
    if wide:
        print(f"  {variant}: wide characters {''.join(sorted(wide))}", file=sys.stderr)
    return {
        "cols": cols,
        "rows": rows,
        "styles": [dict(style) for style, _ in styles],
        "light": [dict(light_style) for _, light_style in styles],
        "frames": frames,
    }


def branch(path: str) -> Callable[[Run], list[str]]:
    return lambda r: ["main...", "--goto", path]


def tap(line: str, word: str) -> Do:
    return Do(lambda r: r.viewer.tap(line, word) if r.viewer else None)


QUESTION = "This rounds down: with 400ms left it says 0, and clients retry at once. Round up?"


def listen(r: Run) -> None:
    r.listen("claude")


def handed(r: Run) -> None:
    """Waits until the session that listens is handed threads."""
    listener = r.background[0]
    if listener.stdout is None:
        raise CaptureError("the listening session has no output")
    ready, _, _ = select.select([listener.stdout], [], [], 10)
    if not ready or not listener.stdout.readline().startswith("Address"):
        raise CaptureError("the listening session got no hand-over")


def claude_turn(r: Run) -> None:
    """What Claude Code does with the thread handed to it: a test that
    fails on the rounding, and a reply with the line that fixes it."""
    handed(r)
    fixture.agent_turn(r.repo)
    thread = next(c for c in r.threads() if not c.get("in_reply_to"))
    reply = {
        "in_reply_to": thread["id"],
        "text": "Yes. `int()` drops the fraction, so the last second of a window reads as 0. "
        "I added `TestRetryAfterRoundsUp`, which fails until this rounds up:",
        "suggestion": "\t\t\tsecs := int(math.Ceil(wait.Seconds()))",
    }
    r.apply([{"op": "add", "comment": reply}], author="claude")


def ask_codex(r: Run) -> None:
    """A thread of yours on the header the change starts trusting."""
    first = '\tif fwd := r.Header.Get("X-Forwarded-For"); fwd != "" {'
    comment = {**r.on("server/http.go", first, 4), "text": "Who sets this header?"}
    r.apply([{"op": "add", "comment": comment}])


def edit_test(r: Run) -> None:
    fixture.agent_turn(r.repo)


def explain_plans(r: Run) -> None:
    walkthrough = (fixture.FILES / "plans-walkthrough.json").read_text()
    r.dffy("walkthrough", "apply", "--as", "claude", stdin=walkthrough)


def edit_plans(r: Run) -> None:
    fixture.plans_turn(r.repo)


def ask_for_plans(r: Run) -> None:
    """The plans change with its walkthrough, what it was asked to do as
    Claude Code's dffy plugin keeps it, and a session that listens."""
    explain_plans(r)
    prompt = (
        "Give paying customers a higher limit than everybody else. New plans should count without a restart. "
        "Say how many requests are left in each answer, and log who runs out."
    )
    hook = {"session_id": "plans", "cwd": str(r.repo), "hook_event_name": "UserPromptSubmit", "prompt": prompt}
    r.dffy("asked", "add", "--as", "claude", stdin=json.dumps(hook))
    listen(r)


def fix_plans(r: Run) -> None:
    """What a session does with the problem handed to it: a test that fails
    because of it, the fix, and a reply that starts as dffy's prompt asks."""
    handed(r)
    fixture.plans_fix(r.repo)
    thread = next(c for c in r.threads() if "misspelled" in str(c.get("text")))
    text = (
        "Fixed, with a test. A file with `limits` for `limit` was taken before. Now `check` refuses a plan "
        "without a limit, so the plans from before stay and the log says why."
    )
    r.apply([{"op": "add", "comment": {"in_reply_to": thread["id"], "text": text}}], author="claude")


SCENES: dict[str, Scene] = {
    s.name: s
    for s in [
        Scene(
            "hero",
            branch("limit/limiter.go"),
            lambda v: [
                Frame("A branch's changes, a file at a time."),
                # A phone's status line has no room for the modes: only colors change.
                Frame("The syntax diff dims code that was only reformatted and marks code that moved.", "d",
                      "syntax" if v == "wide" else ""),
                *(
                    [Frame("One column, old lines above new.", "s", "unified")]
                    if v == "wide"
                    else []
                ),
                Frame("The next file: a test removed and one added.", "f", "limiter_test.go"),
            ],
            split=True,
        ),
        Scene(
            "walkthrough",
            lambda r: ["--watch"],
            lambda v: [
                Press((":",), "WHAT'S THIS"),
                Frame("What the change is in two sentences, then its parts, in the order to read them."),
                Frame("enter opens a part: its code alone, with what claude says of it on top.", "enter",
                      "Telling customers apart"),
                Frame("n reads on, into the part's next file.", "n", "caller.go"),
                # The status bar would go on naming the file that n went to.
                Do(lambda r: r.viewer.gone("now in") if r.viewer else None),
                Frame("f goes to the next. Lines this part isn't about stay folded, and x shows them.", "f",
                      "func (b *Book) Find"),
                Frame("Once you've seen all of the part, n says so.", "n", "that's all of it", again=True),
                Frame("n again marks it read, and opens the next part.", "n", "A limit for each plan"),
                Frame("esc goes back to the parts. The list counts those left.", "esc", "5 left"),
                Do(edit_plans, "since you read it"),
                Frame("claude changed code in a part you'd read, so it's unread again.", "k", "6 left"),
                Press(("j",) * 5),
                Frame("What no part mentions comes last. dffy works that out itself.", "j", "loadtest.py"),
            ],
            setup=explain_plans,
            tree="plans",
        ),
        Scene(
            "checking",
            lambda r: ["--watch"],
            lambda v: [
                # With the check that dffy suggests turned down, the list opens on everything.
                Press((":", *("j",) * 7, "a", "g", "j", "C"), "files for everything"),
                Frame("C lists what to look for in the change."),
                Frame("enter has your agent look for all of it. It reports what it finds, and changes nothing.", "enter",
                      "3 problems", timeout=30),
                Frame("Each problem says what happens because of it, and how it was found.", "j",
                      "The server takes it", again=True),
                Frame("f has it fixed. Say how, or leave the box empty.", "f", "what should change?"),
                Frame("enter keeps the fix, and S sends it. The next problem shows.", "enter", "2 problems"),
                Press(("S",)),
                Do(fix_plans),
                Frame("Once it's fixed the list says so, and whether a test shows it.", "j", "fixed, with a test"),
                Press(("enter",), "plan.go"),
                Frame("m goes to its thread: your agent's reply, with the fix under it.", "m", "Fixed, with a test"),
            ],
            setup=ask_for_plans,
            tree="plans",
        ),
        Scene(
            "reading",
            branch("server/http.go"),
            lambda v: [
                # Room for what uses each definition, which a narrow outline leaves out.
                Press(("1", *(("+",) * 4 if v == "wide" else ())), "Outline"),
                Frame("The outline: the code first, each file counted by the definitions it changes."),
                Frame("A file opens to the functions it changes and what uses them.", "l", "1 use: main"),
                Press(("esc", "f", "3"), "memstore.go"),
                Frame("3 hides the tests, and pressed again, the bodies of new functions too.", "3", "── 10 lines"),
                Press(("3", "F"), "clientKey"),
                Frame("File view: the file as it is now, with a bar where lines changed.", "l", "file view"),
                tap("if !l.Allow(key) {", "Allow"),
                Frame("K lists the names on the line, and typing narrows them.", "K", "› allo", typed="allo"),
                Frame("enter peeks at its definition and the lines using it, under the line.", "enter",
                      "1 definition"),
                Frame("esc closes the peek.", "esc", "rep.Record(key)"),
                Frame("/ searches the whole diff, matches lit as you type.", "/", "in this file", typed="limit"),
                # A phone's status line has no room for the match count.
                Frame("enter goes to the next match, counted across the diff; n and N go on.", "enter",
                      "match" if v == "wide" else ""),
            ],
        ),
        Scene(
            "claude",
            lambda r: ["--watch"],
            lambda v: [
                Frame("An agent's change, not committed yet."),
                tap("secs := int(", "secs"),
                Frame("c comments on the line.", "c", "new comment", typed=QUESTION),
                Frame("enter saves it as a thread under the line.", "enter", "comment saved"),
                Frame("h hands your open threads to the Claude Code session listening here.", "h",
                      "send 1 thread to"),
                # A phone's status line cuts the note; claude_turn checks the hand-over came.
                Frame("enter sends them, and takes a checkpoint first.", "enter",
                      "sent 1 thread to claude" if v == "wide" else ""),
                Do(claude_turn),
                Frame("Claude's reply, with a suggested change, in the thread.", "m", "TestRetryAfterRoundsUp"),
                Frame("x resolves the thread.", "x", "resolved"),
                Frame("' shows only what changed since the checkpoint: Claude's turn.", "'", "since checkpoint"),
            ],
            setup=listen,
            tree="work",
        ),
        Scene(
            "codex",
            branch("server/http.go"),
            lambda v: [
                Press((":",), "NOT READ YET"),
                Frame("The overview before an agent reads the change."),
                Frame("R asks before it sends the change to Codex.", "R", "enter"),
                Frame("Codex reads it twice. It explains the change in parts, and says what's left to decide.", "enter",
                      "IN 5 PARTS", timeout=30),
                Press(("j",) * 5),
                Frame("Each decision says what goes wrong, with a key for each way to settle it.", "j",
                      "with no way back"),
                Frame("f has Codex fix it. Say how, or leave the box empty.", "f", "what should change?"),
                Frame("enter keeps it until you're done here, then it goes to Codex.", "enter", "3 decisions"),
                Frame("q goes back to the diff.", "q", "http.go"),
                Frame("m goes to your thread.", "m", "Who sets this header?"),
                Frame("a asks Codex about the thread.", "a", "codex", typed="Can a client get around the limit with this?"),
                Frame("Codex answers in the thread, read-only.", "enter", "codex · just now", timeout=30),
                Frame("Its answer goes on with the change it suggests.", "ctrl+d", "suggested change"),
            ],
            setup=ask_codex,
            agent="codex",
        ),
        Scene(
            "pr",
            lambda r: ["pr", "42"],
            lambda v: [
                Frame("dffy pr 42: the pull request's diff, with its threads.", expect="PR #42"),
                Frame("m goes to the next thread.", "m", "maya"),
                Frame("And on into the next file with threads: a resolved one, folded.", "m", "devon"),
                Frame("A reviewer's question on the new report, and the author's answer.", "m", "ana"),
                Frame("The overview has the PR's CI: a required check failed.", ":", "1 of 4 failed"),
            ],
        ),
        Scene(
            "renderers",
            branch("README.md"),
            lambda v: [
                Frame("A Markdown file's diff, as lines."),
                Frame("r renders it: headings, code and tables, and its Mermaid diagram.", "r", "rendered"),
                Frame("n goes to the next changed block: the diagram, old and new.", "n", "Reporter")
                if v == "wide"
                else Frame("Under the old diagram, the new one: the reporter and where it sends the counts.",
                           "ctrl+d", "Reporter"),
            ],
        ),
        Scene(
            "rex",
            lambda r: ["--watch"],
            lambda v: [
                Frame("dffy --watch in a floating pane, beside the agent at work."),
                Do(edit_test),
                Frame("A file the agent adds shows as soon as it's written.", "f", "http_test.go"),
            ],
            tree="work",
            sizes={"wide": (120, 34), "phone": (48, 40)},
        ),
    ]
}

THEMES = [
    "dffy-dark", "dffy-light", "dffy-dusk", "dffy-matte", "dffy-sunset", "dracula", "tokyo-night",
    "catppuccin-mocha", "gruvbox-dark", "nord", "rose-pine", "kanagawa", "github-light",
]  # fmt: skip


def themes(show: bool) -> dict[str, object]:
    """The themes scene: one frame of the same hunk in each of THEMES, each
    in a block of the theme's own colors, which dffy doesn't paint itself.
    Each frame carries that background as its bg, and its styles name the
    theme's text color, so it draws the same in either scheme of the site
    and needs one table. A phone shows the same."""
    cols, rows = 72, 24
    styles: Styles = {}
    frames: list[dict[str, object]] = []
    print("themes", file=sys.stderr)
    # Unified: at 72 columns a split pane has about 29 for code, and wraps
    # nearly every line in the middle of a word.
    with run("branch", "view = unified\n") as r:
        for name in THEMES:
            colors = dict(re.findall(r"^(background|context) = (#[0-9a-f]{6})$", r.dffy("themes", "--dump", name), re.M))
            terminal = Terminal(name, rgb(colors["background"]), rgb(colors["context"]))
            viewer = r.start(["main...", "--goto", "limit/limiter.go"], cols, rows, terminal)
            lines = viewer.frame("limiter.go", 8)
            text = ("fg", hexc(terminal.fg))
            cells = [
                [(ch, (style if "fg" in dict(style) else (text, *style),)) for ch, style in trimmed(row)]
                for row in lines
            ]
            frames.append(
                {
                    "key": None,
                    "caption": name,
                    "bg": hexc(terminal.bg),
                    "lines": [runs(row, styles) for row in cells],
                }
            )
            print(f"  {len(frames)}: {name}", file=sys.stderr)
            if show:
                print(plain(lines), file=sys.stderr)
            viewer.press("q")
    variant = {"cols": cols, "rows": rows, "styles": [dict(style) for (style,) in styles], "frames": frames}
    return {"scene": "themes", "wide": variant, "phone": variant}


def record(name: str, show: bool) -> dict[str, object]:
    if name == "themes":
        return themes(show)
    scene = SCENES[name]
    print(scene.name, file=sys.stderr)
    mock: dict[str, object] = {"scene": scene.name}
    for variant in scene.sizes:
        mock[variant] = both(scene, variant, show)
    return mock


def differences(a: dict[str, object], b: dict[str, object]) -> Iterator[str]:
    for variant in SIZES:
        x, y = a.get(variant), b.get(variant)
        if not (isinstance(x, dict) and isinstance(y, dict)):
            continue
        for table in ("styles", "light"):
            if x.get(table) != y.get(table):
                yield f"{variant}: the {table} table differs"
        for i, (f, g) in enumerate(zip(x["frames"], y["frames"], strict=True), start=1):
            for row, (p, q) in enumerate(zip(f["lines"], g["lines"], strict=True), start=1):
                if p != q:
                    text = "".join(str(t) for _, t in p)
                    yield f"{variant} frame {i} ({f['key'] or 'first'}), row {row}: {text.strip()[:100]}"


def report() -> None:
    raw = packed = 0
    chars: set[str] = set()
    for path in sorted(OUT.glob("*.json")):
        data = path.read_bytes()
        raw += len(data)
        packed += len(gzip.compress(data, 9))
        mock = json.loads(data)
        for variant in SIZES:
            for frame in mock.get(variant, {}).get("frames", []):
                chars |= {ch for line in frame["lines"] for _, text in line for ch in text}
                chars |= set(frame["caption"])
    print(f"{OUT}: {raw:,} bytes, {packed:,} gzipped", file=sys.stderr)
    print(f"non-ASCII: {''.join(sorted(ch for ch in chars if ord(ch) > 127))}", file=sys.stderr)
    for u in sorted(UNMAPPED):
        print(f"no color for it, drawn in the text color: {u}", file=sys.stderr)


def main() -> None:
    names = [*SCENES, "themes"]
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("scenes", nargs="*", help=f"scenes to capture, of {', '.join(names)}; all by default")
    parser.add_argument("--show", action="store_true", help="print each frame's text")
    parser.add_argument(
        "--check", action="store_true", help="capture each scene twice and say where they differ, writing nothing"
    )
    args = parser.parse_args()
    unknown = [s for s in args.scenes if s not in names]
    if unknown:
        sys.exit(f"capture: no scene {', '.join(unknown)}; the scenes are {', '.join(names)}")
    if not (RELEASE / "dffy").exists():
        sys.exit(f"capture: no {RELEASE / 'dffy'}; run cargo build --release first")
    OUT.mkdir(parents=True, exist_ok=True)
    differ = False
    for name in args.scenes or names:
        mock = record(name, args.show)
        if args.check:
            for d in differences(mock, record(name, False)):
                differ = True
                print(f"{name} {d}", file=sys.stderr)
            continue
        (OUT / f"{name}.json").write_text(json.dumps(mock, ensure_ascii=False, separators=(",", ":")))
    if args.check:
        sys.exit(1 if differ else 0)
    report()


if __name__ == "__main__":
    try:
        main()
    except CaptureError as e:
        sys.exit(f"capture: {e}")
