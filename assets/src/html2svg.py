"""Redraws a terminal screen as an SVG, so screenshots stay sharp at any size.

Reads the HTML that `rex capture --format=html` prints on stdin and writes the
SVG on stdout: one cell per character on a fixed grid, in JetBrains Mono, in
the colors of the dark terminal in www/capture/terminal.json, which the screen
was recorded on.
"""

import html.parser
import json
import re
import sys
from pathlib import Path


def rgb(hex_):
    return (int(hex_[1:3], 16), int(hex_[3:5], 16), int(hex_[5:7], 16))


TERMINAL = json.loads((Path(__file__).resolve().parents[2] / "www/capture/terminal.json").read_text())["dark"]
BG = rgb(TERMINAL["bg"])
FG = rgb(TERMINAL["fg"])
# The terminal's 16 colors, for what a screen draws in them rather than in the theme's own.
PALETTE = {i: rgb(c) for i, c in enumerate(TERMINAL["palette"])}

FONT = 20
CELL_W = FONT * 0.6
CELL_H = 26


def color(value):
    m = re.fullmatch(r"var\(--vt-palette-(\d+)\)", value)
    if m:
        return PALETTE.get(int(m.group(1)), FG)
    m = re.fullmatch(r"rgb\((\d+), (\d+), (\d+)\)", value)
    if m:
        return tuple(int(x) for x in m.groups())
    raise ValueError(f"unknown color {value!r}")


def mix(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def hexc(c):
    return "#%02x%02x%02x" % c


class Screen(html.parser.HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.styles = [{}]
        self.rows = [[]]

    def handle_starttag(self, tag, attrs):
        style = dict(self.styles[-1])
        for part in (dict(attrs).get("style") or "").split(";"):
            key, _, value = part.partition(":")
            key, value = key.strip(), value.strip()
            if key == "color":
                style["fg"] = color(value)
            elif key == "background-color":
                style["bg"] = color(value)
            elif key == "font-weight" and value == "bold":
                style["bold"] = True
            elif key == "font-style" and value == "italic":
                style["italic"] = True
            elif key == "opacity":
                style["dim"] = True
        self.styles.append(style)

    def handle_endtag(self, tag):
        self.styles.pop()

    def handle_data(self, data):
        style = self.styles[-1]
        for ch in data:
            if ch == "\n":
                self.rows.append([])
            else:
                self.rows[-1].append((ch, style))


screen = Screen()
screen.feed(sys.stdin.read())
rows = screen.rows
while rows and not rows[-1]:
    rows.pop()
width = max(len(r) for r in rows) * CELL_W
height = len(rows) * CELL_H

out = [
    f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:g} {height}" width="{width:g}" height="{height}">',
    f'<rect width="100%" height="100%" fill="{hexc(BG)}"/>',
    f'<g font-family="JetBrains Mono" font-size="{FONT}" xml:space="preserve">',
]
for y, row in enumerate(rows):
    x = 0
    while x < len(row):
        style = row[x][1]
        end = x
        while end < len(row) and row[end][1] is style:
            end += 1
        text = "".join(ch for ch, _ in row[x:end])
        bg = style.get("bg")
        fg = style.get("fg", FG)
        if style.get("dim"):
            fg = mix(bg or BG, fg, 0.5)
        if bg:
            # A hair wider and taller than the cells, so neighbors leave no seam.
            out.append(
                f'<rect x="{x * CELL_W:g}" y="{y * CELL_H}" width="{(end - x) * CELL_W + 0.6:g}" height="{CELL_H + 0.6:g}" fill="{hexc(bg)}"/>'
            )
        if text.strip():
            weight = ' font-weight="700"' if style.get("bold") else ""
            slant = ' font-style="italic"' if style.get("italic") else ""
            text = text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
            out.append(
                f'<text x="{x * CELL_W:g}" y="{y * CELL_H + CELL_H * 0.72:g}" fill="{hexc(fg)}"{weight}{slant}>{text}</text>'
            )
        x = end
out.append("</g></svg>")
print("\n".join(out))
