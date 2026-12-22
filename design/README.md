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

## Outputs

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

Six, three light and three dark. Each sets the same names.

| Theme | Scheme | Page |
|-------|--------|------|
| `paper` | light | near-white with a warm cast, white panels. The light default. |
| `chalk` | light | paper on neutral grays. A candidate against it. |
| `night` | dark | a warm dark gray, a step under the coat. The default. |
| `graphite` | dark | night on neutral grays. A candidate against it. |
| `sand` | light | the logo's tile as the page. |
| `char` | dark | the badger's coat as the page, lower contrast. |

The style guide draws a captured dffy screen from `www/src/mocks` in each theme, to show how the
theme sits around the real thing.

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
differs: `chalk` and `sand` fall back to `paper`, `graphite` and `char` to `night`. A value is `#rrggbb`,
`oklch(L C H)` or an alias, `{group.token}`. The brand colors are hex so the logo matches them
exactly; the rest is OKLCH.

The build refuses:

- an alias that names no token, a mode that is no theme, and a color outside sRGB;
- text under 4.5:1 on `bg` or `panel`: `text`, `muted`, `dim`, `link` and the diff text shades,
  which must also pass on their own tint;
- `accent` or `ring` under 3:1 on `bg` or `panel`;
- a label under 4.5:1 on its fill: `primary-text` on `primary`, `on-fill` on a diff fill;
- a logo whose coat is under 2.5:1 on its tile, or whose mantle or eyes are under 3:1 on the coat.
