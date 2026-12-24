#!/bin/sh
# Writes the site's three fonts, subset to what the pages draw, into
# src/assets/fonts. JetBrains Mono keeps ASCII and every character in the
# captured mocks: a glyph missing from the subset falls back to another font
# with another width, and the mock's cell grid breaks. Inter keeps ASCII and
# punctuation, at weights 400 to 700; an accented letter falls back to the
# system's font. Inter Tight, which draws the page titles and large headings,
# keeps letters, digits and the punctuation of prose, at their one weight;
# anything else in a heading falls back to Inter.
#
# Needs curl, unzip, python3 and fonttools (pyftsubset) with brotli.
set -eu

site=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
out="$site/src/assets/fonts"
mkdir -p "$out"

mono_version=2.304
curl -fsSL -o "$work/mono.zip" \
	"https://github.com/JetBrains/JetBrainsMono/releases/download/v$mono_version/JetBrainsMono-$mono_version.zip"
unzip -q -j "$work/mono.zip" 'fonts/variable/*' -d "$work"

# Box drawing, blocks, arrows and the marks dffy draws, on top of what the
# mocks hold, so a recapture that adds one of them still renders.
python3 -I - "$site/src/mocks" >"$work/mono.txt" <<'EOF'
import json, pathlib, sys
chars = {chr(c) for c in range(0x20, 0x7F)}
chars |= {chr(c) for c in range(0x2500, 0x25A0)}
chars |= set("←↑→↓↵⏎»«·•…–—✓✗✔✘●○◆◇▸▾▶▼⋯│┃")
# The site's own key labels, drawn in the mono font next to the mocks.
chars |= set("⇥⇤⌃⌫␣⌘⇧")
for path in pathlib.Path(sys.argv[1]).glob("*.json"):
    def visit(node):
        if isinstance(node, str):
            chars.update(node)
        elif isinstance(node, list):
            for item in node:
                visit(item)
        elif isinstance(node, dict):
            for key, value in node.items():
                if key in ("frames", "lines", "wide", "phone"):
                    visit(value)
    visit(json.loads(path.read_text()))
print(",".join(f"U+{ord(c):04X}" for c in sorted(chars)))
EOF

pyftsubset "$work/JetBrainsMono[wght].ttf" --unicodes-file="$work/mono.txt" \
	--layout-features='kern' --flavor=woff2 --output-file="$out/jetbrains-mono.woff2"

fonttools varLib.instancer -q -o "$work/inter.ttf" \
	"$site/node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2" wght=400:700
pyftsubset "$work/inter.ttf" \
	--unicodes='U+0020-007E,U+00A0,U+00AB,U+00B1,U+00B7,U+00BB,U+00D7,U+2010-2027,U+2032-2033,U+2190-2193,U+2212' \
	--layout-features='kern,liga,calt,tnum,ss01,cv11' --flavor=woff2 --output-file="$out/inter.woff2"

fonttools varLib.instancer -q -o "$work/inter-tight.ttf" \
	"$site/node_modules/@fontsource-variable/inter-tight/files/inter-tight-latin-wght-normal.woff2" wght=450
pyftsubset "$work/inter-tight.ttf" \
	--unicodes='U+0020-0022,U+0026-0029,U+002B-003B,U+003F,U+0041-005A,U+0061-007A,U+2013,U+2014,U+2018,U+2019,U+201C,U+201D' \
	--layout-features='kern' --flavor=woff2 --output-file="$out/inter-tight.woff2"

ls -l "$out"
