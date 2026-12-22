# Themes

dffy ships 24 themes and reads your own from `~/.config/dffy/themes/`. To pick one, set `theme` in the config, or pass `--theme` for one run:

```sh
dffy --theme dracula
```

## Picking a theme

To see every theme with a short sample diff, run `dffy themes`. The current theme has a `*`.

In the viewer, open the command panel (`space`) and press `enter` on the Theme row. The screen previews each theme as you move. `enter` keeps one, and the viewer remembers it for the next run.

| Group | Themes |
| --- | --- |
| Terminal palette | `default`, `mono` |
| Dark | `dffy-dark`, `dffy-dusk`, `dffy-matte`, `dffy-sunset`, `github-dark`, `tokyo-night`, `catppuccin-mocha`, `gruvbox-dark`, `nord`, `dracula`, `one-dark`, `solarized-dark`, `rose-pine`, `kanagawa` |
| Light | `dffy-light`, `dffy-dusk-light`, `dffy-matte-light`, `dffy-sunset-light`, `github-light`, `catppuccin-latte`, `gruvbox-light`, `solarized-light` |

`default` uses only the 16 ANSI colors, so dffy draws in your terminal's palette. `mono` uses no colors, only bold, dim, italic, underline and reverse.

The `dffy-` themes are dffy's own, in four flavors, each with a dark and a light theme:

| Flavor | Themes | Colors |
| --- | --- | --- |
| Ember | `dffy-dark`, `dffy-light` | The default, and the colors of dffy.dev: coral, amber, gold and teal on a neutral dark gray (`#212123`) or a neutral paper (`#f2f2f4`). |
| Dusk | `dffy-dusk`, `dffy-dusk-light` | Pink, purple, lemon, green and cyan pastels on a purple-tinted dark (`#22202a`) or a lavender-white (`#f4f1f7`). |
| Matte | `dffy-matte`, `dffy-matte-light` | Dusk's pastels on a neutral near-black (`#161617`) or Ember's paper. |
| Sunset | `dffy-sunset`, `dffy-sunset-light` | Ember's coral, gold and teal with Dusk's purple, on a ground between the two (`#1c1b20`, `#f3f2f5`). |

The other built-ins are truecolor and don't paint the background, so pick one that matches your terminal.

## Custom themes

A theme is a file in `~/.config/dffy/themes/`. Its name is the file name, and you select it like a built-in. A file named like a built-in replaces it.

For example, to change a few colors of `dracula`, inherit from it and set only what differs:

```
inherit = dracula
added = #8aff80
file-header = bold underline #ff79c6
```

Keys you don't set keep the inherited theme's value, or `default`'s without `inherit`.

To start from a complete file, dump a built-in and edit the copy:

```sh
dffy themes --dump dracula > ~/.config/dffy/themes/mine
```

If a line has an unknown key or a bad color, dffy skips it and warns with the file, the line and the closest key.

## Values

A value is space-separated words, in any order:

- A color sets the text color. It's a name (`black`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `white`, or the same with `bright-`, like `bright-blue`) or `#rrggbb`. `#rrggbb` needs a terminal with 24-bit color.
- `on <color>` sets the background.
- `bold`, `dim`, `italic`, `underline` and `reverse` are attributes.
- Nothing (`context =`) leaves the terminal's own style.

For example, `bold #f8f8f2 on #44475a`.

## Roles

| Keys | What they color |
| --- | --- |
| `background` | Not drawn. The background the theme is made for, which tints mix into. |
| `added-tint`, `removed-tint`, `modified-tint`, `moved-tint` | The [tint](#tints) of changed lines: one `#rrggbb` color, or nothing for dffy's own. |
| `context` | Unchanged lines. |
| `added`, `removed`, `modified` | Changed lines without syntax colors, with their signs and bars. |
| `moved` | Lines the syntax diff found moved whole. |
| `added-emph`, `removed-emph` | The changed words inside a changed line. |
| `added-line`, `removed-line`, `modified-line` | Changed lines with syntax colors. Their background is the line's tint. |
| `line-number`, `added-number`, `removed-number`, `modified-number` | Line numbers. |
| `conflict-marker` | Conflict markers in a conflicted file. |
| `file-header`, `hunk-header`, `commit-header` | File names, `@@` lines and commit lines. |
| `error`, `warn`, `ok`, `hint` | Messages, and some marks in the file tree and panels. |
| `dim` | Secondary text: borders, separators, viewed files, reformatted code. |
| `search-match`, `search-current` | Search matches, and the current one. |
| `status-tag` | The chip in the status bar naming what's compared. |
| `selection`, `selection-inactive` | The selected row of the file tree, the picker and the command panel. |
| `landed` | The line a jump landed on, until the view moves. |
| The `syntax-` keys, listed below | Code. |

The syntax keys set only the text color and attributes. They are `syntax-keyword`, `syntax-string`, `syntax-escape`, `syntax-comment`, `syntax-function`, `syntax-type`, `syntax-number`, `syntax-constant`, `syntax-operator`, `syntax-punctuation`, `syntax-property`, `syntax-variable-builtin`, `syntax-attribute`, `syntax-tag` and `syntax-label`.

## Tints

With `indicators = background`, the default on truecolor terminals, changed lines get a tinted background. Each tint is a hue mixed into the theme's `background`, or into the terminal's for themes without one.

To pick a tint yourself, set its key to the background you want on those lines:

```
inherit = gruvbox-dark
added-tint = #20352c
removed-tint = #442a28
```

The line number and the changed words get stronger steps of the same color, and conflict markers take `added-tint`. A tint key you leave empty keeps the mixed hue. The keys do nothing with the other `indicators`.

To set each background yourself, give the roles one. It's drawn with every value of `indicators`, and a role with its own background gets no tint:

```
inherit = github-dark
added-line = on #12261e
removed-line = on #25171c
added-number = #3fb950 on #1b4721
removed-number = #f85149 on #4c1a1e
added-emph = on #238636
removed-emph = on #b62324
```
