# Design

The one source for dffy's logo and colors. The colors live in `design/tokens/*.tokens.json`, the
logo's shapes in `design/src/logo.ts`, and a small generator in `design/src` writes every file
that shows them.

```bash
task design:build   # write every output
task design:check   # fail if a logo SVG is stale, or a color fails the contrast gate
task design:test    # the generator's tests
```

The generator is TypeScript run with Bun, with no dependencies. The PNGs are drawn with
`rsvg-convert`, which `assets/src/render.sh` needs too.

## Layout

```
design/
  tokens/
    core.tokens.json       brand colors, the logo's fills, the honey scale, the ash neutrals
    semantic.tokens.json   surfaces, text, honey in use, and the diff colors, in four themes
  src/
    build.ts               CLI: bun design/src/build.ts [logo|guide|all] | --check
    tokens.ts              loads the token files, checks them, resolves aliases and themes
    color.ts               oklch to hex and back, WCAG contrast
    palette.ts             the resolved colors and ratios, palette.json, the contrast gate
    logo.ts                the badger's shapes and the SVG files drawn from them
    css.ts                 dist/tokens.css
    guide.ts, guide.css    the style guide page
  test/                    bun tests for the color math, the tokens, the gate and the logo
  dist/                    gitignored: index.html, palette.json, tokens.css
```

| Output | Committed | Used by |
|--------|-----------|---------|
| `assets/logo.svg`, `assets/logo.png` | yes | the README header |
| `assets/logo-alt.svg`, `assets/logo-alt.png` | yes | the logo on a dark tile |
| `www/public/favicon.svg` | yes | the site's pages |
| `www/public/icon.svg`, `www/public/apple-touch-icon.png` | yes | browser tabs, search results, home screens |
| `design/dist/index.html` | no | the style guide: open it from disk |
| `design/dist/palette.json` | no | design tools |
| `design/dist/tokens.css` | no | the scales and the themes as custom properties |

Never edit an output by hand: the next build overwrites it, and `design:check` fails until it
does. `--check` compares the SVGs only, because `rsvg-convert` draws a PNG differently from one
version to the next.

## Logo

A honey badger's head and shoulders on a tile: a pale mantle over a dark coat, with one line
between them, and honey eyes.

- Flat shapes in a 512 box. No clip, gradient, shadow, outline or text.
- Three layers, `tile`, `animal` and `accent`, so an icon tool can take them apart.
- Its colors are the brand colors, through the `logo-*` tokens. `logo-alt` is the `night` mode:
  its tile is ash-600, dark on a light page and still lighter than the coat and a dark page.
- The tile is part of it: a charcoal animal has no edge on a dark page without one.
- `icon.svg` has no margin, because search engines crop it to a circle on white.
  `apple-touch-icon.png` is square, because the system rounds it.

## Colors

- **Brand** is the logo: honey, char, paper, bone and night. Honey is the only accent.
- **Honey** and **ash** are the accent's scale and the warm neutrals, 50 to 950. The brand colors
  sit on them: honey is honey-400, paper ash-100, bone ash-300, char ash-900, night ash-950.
- **Diff** colors say added, removed and changed. They are not brand colors, the logo never uses
  them, and a sign or a word always goes with the color.

## Themes

Four, two light and two dark. Each sets the same names.

| Theme | Scheme | Page |
|-------|--------|------|
| `paper` | light | near-white with a warm cast, white panels. The light default. |
| `sand` | light | the logo's tile as the page. |
| `night` | dark | a warm dark gray, a step under the coat. The default. |
| `char` | dark | the badger's coat as the page, lower contrast. |

| Name | For |
|------|-----|
| `bg-sunk`, `bg`, `panel`, `bg-raised` | surfaces, from the lowest to the highest |
| `line`, `line-strong` | borders |
| `text`, `muted`, `dim` | text, by weight |
| `primary`, `primary-text` | the main button and its label |
| `accent`, `ring` | a honey fill or mark, and the focus ring. Not text |
| `link` | honey as text |
| `added`, `removed`, `changed` | a diff's text shades, each with a `-fill` and a `-bg` line tint |
| `on-fill` | the label on a diff fill |

## Tokens

A token's `$value` is its color in `paper`. `$extensions.mode` holds the themes where it
differs: `sand` falls back to `paper`, and `char` to `night`. A value is `#rrggbb`,
`oklch(L C H)` or an alias, `{group.token}`. The brand colors are hex so the logo matches them
exactly; the rest is OKLCH.

The build refuses:

- an alias that names no token, a mode that is no theme, and a color outside sRGB;
- text under 4.5:1 on `bg` or `panel`: `text`, `muted`, `dim`, `link` and the diff text shades,
  which must also pass on their own tint;
- `accent` or `ring` under 3:1 on `bg` or `panel`;
- a label under 4.5:1 on its fill: `primary-text` on `primary`, `on-fill` on a diff fill;
- a logo whose coat is under 2.5:1 on its tile, or whose mantle or eyes are under 3:1 on the coat.
