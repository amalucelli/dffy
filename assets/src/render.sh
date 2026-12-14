#!/bin/sh
# Draws the README's screenshots, assets/view.png and assets/ai.png, and the
# repository's social preview, assets/social.png, from a real dffy viewer.
#
# Runs `dffy show` in a background Rex window at a fixed size, reads its screen
# through Rex as HTML and redraws it as vector art, so the images stay sharp
# and come out the same whatever terminal, font or theme runs this. Each viewer
# reads a comments file of its own, never the repository's review.
#
# Needs Rex, dffy, jq, python3, rsvg-convert, ImageMagick and the JetBrains Mono font.
set -eu

src=$(cd "$(dirname "$0")" && pwd)
repo=$(git -C "$src" rev-parse --show-toplevel)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

commit=5484586
file=crates/dffy-core/src/git/tree.rs

mkdir -p "$work/config/dffy"
cat >"$work/config/dffy/config" <<'EOF'
context = 3
wrap = true
ignore-all-space = true
syntax-diff = false
indicators = background
modified-lines = added-removed
EOF

# capture NAME LAYOUT COLUMNS ROWS LINE draws the viewer on $file at LINE, with
# the file tree open and the threads of $work/NAME.json, into $work/NAME.svg.
capture() {
	# A config and state of its own, so neither your settings nor the viewer's
	# remembered ones change the picture.
	block=$(rex run --focus=false -- env XDG_CONFIG_HOME="$work/config" XDG_STATE_HOME="$work/state" \
		dffy -C "$repo" --comments "$work/$1.json" show "--$2" "$commit")
	rex block call -b "$block" resize "{\"columns\":$3,\"rows\":$4}" >/dev/null
	rex block call -b "$block" set_theme '{"background":"#171717","foreground":"#d4d4d4"}' >/dev/null
	sleep 2
	# Rex holds a resize back while a client shows the window.
	size=$(rex block call -b "$block" size | jq -r '"\(.columns)x\(.rows)"')
	if [ "$size" != "$3x$4" ]; then
		rex send -b "$block" q
		echo "render.sh: the $1 viewer is $size, not $3x$4; keep its Rex window out of view" >&2
		exit 1
	fi
	# Other viewers may run in the working tree, so find this one by its process.
	pid=$(rex block call -b "$block" process | jq '.child.pid')
	view=$(dffy -C "$repo" ctl --json views | jq --argjson pid "$pid" '.views[] | select(.pid == $pid) | .view')
	(cd "$repo" && dffy ctl --view "$view" open "$file:$5" >/dev/null)
	rex send-key -b "$block" tab
	sleep 1
	rex capture -b "$block" --format=html | python3 -I "$src/html2svg.py" >"$work/$1.svg"
	rex send -b "$block" q
}

# window NAME puts $work/NAME.svg, a 236x56 screen of 12x26 cells, in a window
# frame, into assets/NAME.png.
window() {
	cat >"$work/window.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 3000 1656" width="3000" height="1656">
  <defs>
    <filter id="shadow" x="-5%" y="-5%" width="110%" height="115%">
      <feDropShadow dx="0" dy="16" stdDeviation="22" flood-color="#000000" flood-opacity="0.45"/>
    </filter>
  </defs>
  <rect x="64" y="64" width="2872" height="1528" rx="20" fill="#171717" filter="url(#shadow)"/>
  <rect x="64.5" y="64.5" width="2871" height="1527" rx="19.5" fill="none" stroke="#2e2e2e"/>
  <circle cx="96" cy="90" r="9" fill="#ff5f57"/>
  <circle cx="124" cy="90" r="9" fill="#febc2e"/>
  <circle cx="152" cy="90" r="9" fill="#28c840"/>
  <image x="84" y="116" width="2832" height="1456" xlink:href="$1.svg"/>
</svg>
EOF
	rsvg-convert -z 1.25 "$work/window.svg" -o "$repo/assets/$1.png"
}

capture view split 236 56 241
window view

# A thread on the new skip condition, with an agent's reply that suggests a change.
dffy --comments "$work/ai.json" comments apply >/dev/null <<'EOF'
[{"op":"add","comment":{"path":"crates/dffy-core/src/git/tree.rs","side":"new","start":{"old":null,"new":250},"end":{"old":null,"new":250},
"text":"is this `(old == new && !unmerged) || !matches`? a conflict outside the filter must still be skipped",
"anchor":{"before":["                (None, false)","            };"],"lines":["        if old == new && !unmerged || !self.filter.matches(path) {"],"after":["            return ControlFlow::Continue(());","        }"]}}}]
EOF
thread=$(dffy --comments "$work/ai.json" comments --json | jq -r '.comments[0].id')
dffy --comments "$work/ai.json" comments apply --as claude >/dev/null <<EOF
[{"op":"add","comment":{"in_reply_to":"$thread",
"text":"Yes. \`&&\` binds tighter than \`||\`, so a path the filter leaves out is skipped even when it's unmerged, and an unmerged path is never skipped for being unchanged.\n\nParentheses would say so without anyone checking the precedence:",
"suggestion":"        if (old == new && !unmerged) || !self.filter.matches(path) {"}}]
EOF
capture ai split 236 56 241
window ai

capture social unified 176 61 241
rsvg-convert -z 3 "$work/social.svg" -o "$work/social.png"
rsvg-convert -z 3 "$src/badge.svg" -o "$work/badge.png"
# Tilts the screen 8 degrees around the tree's edge, at 0.8 of its size, into a
# 3840x1920 frame, then scales it to 2048x1024: GitHub refuses a social preview
# over 1 MB, which this PNG nears, and shows it at 1280x640.
magick "$work/social.png" -virtual-pixel background -background '#0e0e0e' \
	-set option:distort:viewport 3840x1920+0+0 -filter Lanczos \
	-distort SRT '2580,1260 0.8 8 1920,960' +repage \
	"$work/badge.png" -composite \
	-resize 2048x1024 -strip -define png:compression-level=9 "$repo/assets/social.png"
