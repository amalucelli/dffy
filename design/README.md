# Design

The one source for dffy's logo and colors. The colors live in `design/tokens/*.tokens.json`, the
logo's shapes in `design/src/logo.ts`, and a small generator in `design/src` writes every file
that shows them.

```bash
task design:build   # write every output
task design:check   # fail if a committed output is stale, or a color fails the contrast gate
task design:test    # the generator's tests
```

The generator is TypeScript run with Bun, with no dependencies. The PNGs are drawn with
`rsvg-convert`, which `assets/src/render.sh` needs too.

## Outputs

| Output | What |
|--------|------|
| `assets/logo*.svg`, `assets/logo*.png` | the logo, and `logo-alt` on its dark tile |
| `www/public/favicon.svg`, `icon.svg`, `apple-touch-icon.png` | the site's icons |
| `www/src/styles/tokens.css` | the scales and the site's two themes, as custom properties |
| `crates/dffy/src/theme/dffy.rs` | the app's `dffy-dark` and `dffy-light` themes |
| `www/capture/terminal.json` | the terminal the site's mocks and the README's images are recorded in, for each of the two themes |
| `www/src/lib/code-theme-*.json` | the themes the site's code blocks are highlighted with |
| `design/ports/ghostty/dffy-*` | the dffy theme for Ghostty |
| `design/dist` | the style guide, `palette.json` and `tokens.css` with every theme. Not committed. |

Never edit an output by hand: the next build overwrites it, and `design:check` fails until it
does. `--check` compares the committed text outputs only, because `rsvg-convert` draws a PNG
differently from one version to the next.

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
| `paper` | light | near-white with a warm cast, white panels. |
| `chalk` | light | paper on neutral grays. A candidate against it. |
| `night` | dark | a warm dark gray, a step under the coat. |
| `graphite` | dark | night on neutral grays. A candidate against it. |
| `sand` | light | the logo's tile as the page. Shipped. |
| `char` | dark | the badger's coat as the page, lower contrast. Shipped. |

dffy ships in two of them, `SHIPPED` in `design/src/tokens.ts`: dffy.dev is char, and sand where
the system asks for light, and the app's `dffy-dark` and `dffy-light` themes are the same two.
The app draws on the terminal's own background, so its themes take the text colors and the
background they are made for, not the surfaces.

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
| `moved-bg`, `landed-bg` | the app only: the line tints of moved code and of the line a jump lands on |
| `gold`, `pink`, `purple`, `cyan`, `peach` | the dffy theme's accents, for code and the viewer's own text. Gold is honey as text |
| `gutter` | line numbers |

## The dffy theme

The two shipped themes are also one palette another tool can take, `design/src/theme.ts`:
thirteen named colors (`background`, `surface`, `selection`, `comment`, `foreground`, `red`,
`green`, `blue`, `gold`, `purple`, `pink`, `cyan`, `peach`) and the terminal's sixteen, dark and
light. The accents are pastels on the dark ground and their deep shades on the light one. In the
terminal's sixteen, blue is `purple` and magenta is `pink`; `blue` is kept for changed lines.

The app's themes, the site, its code blocks and the ports in `design/ports` are all renderers of
it. A new port is one more renderer: the steps are at the top of `theme.ts`.

## Tokens

A token's `$value` is its color in `paper`. `$extensions.mode` holds the themes where it
differs: `chalk` and `sand` fall back to `paper`, `graphite` and `char` to `night`. A value is `#rrggbb`,
`oklch(L C H)` or an alias, `{group.token}`. The brand colors are hex so the logo matches them
exactly; the rest is OKLCH.

The build refuses:

- an alias that names no token, a mode that is no theme, and a color outside sRGB;
- text under 4.5:1 on `bg` or `panel`: `text`, `muted`, `dim`, `link` and the diff text shades,
  which must also pass on their own tint;
- an accent of the dffy theme under 4.5:1 on `bg`, or `gutter` under 3:1;
- `accent` or `ring` under 3:1 on `bg` or `panel`;
- a label under 4.5:1 on its fill: `primary-text` on `primary`, `on-fill` on a diff fill;
- a logo whose coat is under 2.5:1 on its tile, or whose mantle or eyes are under 3:1 on the coat.
