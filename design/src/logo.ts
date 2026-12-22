// The logo: a honey badger's head and shoulders on a tile. Flat shapes in a 512 box, no clips,
// gradients or strokes, in three layers (tile, animal, accent) so an icon tool can take them
// apart. The colors come from the logo tokens.

import { hexOf, type Tokens } from "./tokens.ts";

export const TILE = { size: 512, radius: 116 } as const;

// The silhouette, clockwise from the nose. The tile cuts it at the right and at the bottom.
const NOSE_TO_BACK =
  "M92 322 C92 312 90 306 92 300 C120 262 150 236 176 214 C205 188 240 172 282 170 C318 168 345 176 368 184 C400 196 450 160 512 150";
const CHEST_TO_NOSE =
  "L150 512 C160 460 178 420 170 392 C150 382 124 372 106 352 C98 346 90 336 92 322 Z";

export const BADGER = {
  /** The coat, with the tile's bottom-right corner built in. */
  coat: `${NOSE_TO_BACK} L512 396 A116 116 0 0 1 396 512 ${CHEST_TO_NOSE}`,
  /** The coat on a square tile, for the icon the system rounds itself. */
  coatSquare: `${NOSE_TO_BACK} L512 512 ${CHEST_TO_NOSE}`,
  /** The mantle: from above the eyes to the back, its lower edge one line. */
  mantle:
    "M144.2 242 C155.1 231.7 165.9 222.6 176 214 C205 188 240 172 282 170 C318 168 345 176 368 184 C400 196 450 160 512 150 L512 334.3 C445.4 320.1 387.7 296.6 330 262 C271.4 226.8 203.2 214.6 144.2 242 Z",
  eyes: [
    { cx: 146, cy: 272, r: 9 },
    { cx: 222, cy: 258, r: 10 },
  ],
} as const;

export interface LogoColors { tile: string; coat: string; mantle: string; eyes: string }

export function logoColors(tokens: Tokens, dark = false): LogoColors {
  const hex = (name: string) => hexOf(tokens, name, dark ? "night" : "paper");
  return { tile: hex("logo-tile"), coat: hex("logo-coat"), mantle: hex("logo-mantle"), eyes: hex("logo-eyes") };
}

/** The three layers, in the 512 box. `square` leaves the tile's corners to whoever shows it. */
export function layers(colors: LogoColors, indent: string, square = false): string {
  const radius = square ? "" : ` rx="${TILE.radius}"`;
  const eyes = BADGER.eyes.map((e) => `<circle cx="${e.cx}" cy="${e.cy}" r="${e.r}"/>`).join("");
  return [
    `<g id="tile"><rect width="${TILE.size}" height="${TILE.size}"${radius} fill="${colors.tile}"/></g>`,
    `<g id="animal">`,
    `  <path fill="${colors.coat}" d="${square ? BADGER.coatSquare : BADGER.coat}"/>`,
    `  <path fill="${colors.mantle}" d="${BADGER.mantle}"/>`,
    `</g>`,
    `<g id="accent" fill="${colors.eyes}">${eyes}</g>`,
  ]
    .map((line) => `${indent}${line}\n`)
    .join("");
}

const OPEN = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512" role="img" aria-label="dffy">\n`;
const GENERATED = "Generated from design/. Do not edit; edit design/ and run `task design:build`.";

/** The logo with a margin around the tile, as the README and the site's pages show it. */
export function renderLogo(colors: LogoColors, note: string): string {
  return `${OPEN}  <!-- ${note} ${GENERATED} -->\n  <g transform="translate(32 32) scale(.875)">\n${layers(colors, "    ")}  </g>\n</svg>\n`;
}

/** The logo for tabs and search results: no margin. */
export function renderIcon(colors: LogoColors): string {
  return `${OPEN}  <!-- The logo for tabs and search results. The tile touches every edge because
       search engines crop the icon to a circle on white, where a margin shows.
       ${GENERATED} -->\n${layers(colors, "  ")}</svg>\n`;
}

/** The square, full-bleed drawing the apple-touch-icon PNG is rendered from. */
export function renderTouch(colors: LogoColors): string {
  return `${OPEN}${layers(colors, "  ", true)}</svg>\n`;
}

/** The logo inline in a page, at a size, with no ids to collide. */
export function inlineLogo(colors: LogoColors, size: number): string {
  const body = layers(colors, "").replace(/ id="[a-z]+"/g, "").replace(/\n\s*/g, "");
  return `<svg viewBox="0 0 512 512" width="${size}" height="${size}" role="img" aria-label="dffy logo">${body}</svg>`;
}
