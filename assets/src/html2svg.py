"""Redraws a terminal screen as an SVG, so screenshots stay sharp at any size.

Reads the HTML that `rex capture --format=html` prints on stdin and writes the
SVG on stdout: one cell per character on a fixed grid, in JetBrains Mono.
"""

import html.parser
import re
import sys

BG = (23, 23, 23)
FG = (212, 212, 212)
# The terminal's 16 colors, which dffy's default theme draws syntax and chrome in.
PALETTE = {
    0: (212, 212, 212),
    1: (240, 122, 116),
    2: (92, 201, 138),
    3: (229, 192, 123),
    4: (124, 183, 255),
    5: (232, 163, 102),
    6: (92, 92, 92),
    8: (42, 42, 42),
}
# Where dffy fills a background with one of those colors: the status line's
# badge and the cursor row. Dark grays, with palette color 0 as light text on them.
BG_PALETTE = {
    4: (58, 58, 58),
    12: (34, 34, 34),
}
# The default theme's own diff backgrounds, moved onto the logo's red and green.
# A color missing here is drawn as dffy sent it, so a theme change shows up as
# off-palette rows rather than failing.
RGB_MAP = {
    (58, 41, 54): (57, 35, 34),
    (96, 55, 64): (92, 50, 48),
    (76, 48, 59): (72, 42, 41),
    (255, 158, 150): (255, 160, 152),
    (37, 50, 53): (30, 46, 36),
    (45, 77, 61): (38, 74, 52),
    (41, 63, 57): (34, 58, 43),
    (139, 210, 141): (130, 214, 160),
}

FONT = 20
CELL_W = FONT * 0.6
CELL_H = 26


def color(value, background=False):
    m = re.fullmatch(r"var\(--vt-palette-(\d+)\)", value)
    if m:
        index = int(m.group(1))
        if background and index in BG_PALETTE:
            return BG_PALETTE[index]
        return PALETTE.get(index, FG)
    m = re.fullmatch(r"rgb\((\d+), (\d+), (\d+)\)", value)
    if m:
        rgb = tuple(int(x) for x in m.groups())
        return RGB_MAP.get(rgb, rgb)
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
                style["bg"] = color(value, background=True)
            elif key == "font-weight" and value == "bold":
                style["bold"] = True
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
            text = text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
            out.append(
                f'<text x="{x * CELL_W:g}" y="{y * CELL_H + CELL_H * 0.72:g}" fill="{hexc(fg)}"{weight}>{text}</text>'
            )
        x = end
out.append("</g></svg>")
print("\n".join(out))
