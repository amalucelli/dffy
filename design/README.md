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

A honey badger's head and shoulders on a tile, facing left: a pale mantle over a dark coat,
and one honey eye. The tile cuts the chest at the bottom and the shoulder at the right.

- Flat shapes in a 512 box. No clip, gradient, shadow, outline or text. The coat and the mantle
  have the tile's edge built in, once for the rounded tile and once for the square one.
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

Fourteen, seven light and seven dark. Each sets the same names.

| Theme | Scheme | Page |
|-------|--------|------|
| `paper` | light | near-white with a warm cast, white panels. |
| `chalk` | light | paper on neutral grays. A candidate against it. |
| `night` | dark | a warm dark gray, a step under the coat. |
| `graphite` | dark | night on neutral grays. A candidate against it. |
| `sand` | light | the logo's tile as the page. |
| `char` | dark | the badger's coat as the page, lower contrast. |
| `dawn` | light | lavender-white, plum ink and mauve grays. |
| `dusk` | dark | a purple-tinted dark with mauve grays and pastel accents. |
| `matte-light` | light | a neutral paper with gray text. |
| `matte` | dark | a neutral near-black with gray text and dusk's pastels. |
| `ember-light` | light | matte's paper with the warm accents in their deep shades. |
| `ember` | dark | a neutral dark gray, two steps lighter than matte's, with warm accents: coral, amber, gold and teal. |
| `sunset-light` | light | a faintly cool paper. |
| `sunset` | dark | a ground between dusk and matte, with ember's coral, gold and teal and dusk's purple. |

The last eight are the four flavors of the dffy theme, `FLAVORS` in `design/src/tokens.ts`: ember,
dusk (with dawn as its light), matte and sunset. The app has a dark and a light theme for each:
`dffy-dusk` and `dffy-dusk-light`, and so on. The first flavor, ember, is the default: dffy.dev is
its light theme, and its dark one from the toggle, and the app's `dffy-dark` and `dffy-light` are
the same two. The logo keeps the brand colors on any of them.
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
| `moved`, `moved-bg` | the app only: the text and the line tint of code that only moved |
| `landed-bg`, `match-bg`, `current-bg` | the app only: the line a jump lands on, a search match in the light themes, and the current match |
| `keyword`, `function`, `type`, `string`, `number` | a flavor's accents, named by the code they color |
| `hint` | the viewer's hunk headers and hints |
| `gutter` | line numbers |

## The dffy theme

Each flavor is also a palette another tool can take, `design/src/theme.ts`: fourteen named colors
(`background`, `surface`, `selection`, `comment`, `foreground`, `red`, `green`, `blue`, `keyword`,
`function`, `type`, `string`, `number`, `hint`) and the terminal's sixteen, dark and light. The
accents are named by what they color, since a flavor's keywords are pink in one and coral in
another. They are light on the dark ground and their deep shades on the light one. In the
terminal's sixteen, yellow is `type`, blue is `function` and magenta is `keyword`; `blue` is kept
for changed lines.

The app's themes, the site, its code blocks and the ports in `design/ports` are all renderers of
it. A new port is one more renderer: the steps are at the top of `theme.ts`.

## Tokens

A token's `$value` is its color in `paper`. `$extensions.mode` holds the themes where it
differs. A theme falls back to its base, and that one to its own: `chalk`, `sand`, `dawn`,
`matte-light` and `sunset-light` to `paper`, `graphite`, `char`, `dusk`, `matte` and `sunset` to
`night`, and `ember` and `ember-light` to `matte` and `matte-light`. A value is `#rrggbb`,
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
