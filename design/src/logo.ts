// The logo: a honey badger's head and shoulders on a tile. Flat shapes in a 512 box, no clips,
// gradients or strokes, in three layers (tile, animal, accent) so an icon tool can take them
// apart. The colors come from the logo tokens.

import { hexOf, type Tokens } from "./tokens.ts";

export const TILE = { size: 512, radius: 116 } as const;

// The outline, clockwise from the forehead. The coat and the mantle share these edges, so the
// two stay flush. The tile cuts the shoulder at the right and the chest at the bottom.
const FOREHEAD_TO_CROWN =
  "C141.1 172 145.8 165.4 151.4 159.5 C159.8 150.4 169.1 142.4 179.1 135.2 C201.5 118.7 221.5 109.6 248.3 102.5 C263 98.4 278.1 95.5 298 94.5";
const CROWN_TO_NAPE =
  "C310.8 94.5 323.5 95.7 335.9 97.8 C344.7 99.3 353.2 101.3 361.8 103.9 C376.8 108.5 391.1 115 404.5 122.4 C421.4 131.6 436 143.2 447.3 163.2 C444.1 166.3 440.2 168.1 436.7 170.8 C451.1 192.3 466.4 210.7 469.6 237.6 C470.1 243 470 248.4 470 253.9 C470 260.9 470.5 268.5 468 275.1 C466.4 279.5 462.4 282.2 461.6 286.9 C460.1 295.4 461.7 304.3 460.6 312.9";
const NAPE_TO_SHOULDER = "C458 350.6 461.8 359.9 467.1 368.3 C472 376.1 478.1 383.1 483.5 390.3";
const CHEST_TO_FOREHEAD =
  "C127.6 466.2 149.6 445.7 170.9 424.1 C176.3 418.7 181.7 413.3 187 407.9 C191.4 403.4 198.9 396.9 202.4 387.8 C201 381.9 199.3 375 194.4 370.9 C189.8 367.1 183.2 366.7 177.5 365.8 C165.8 363.9 154 363.3 142.7 359.9 C130.5 356.3 122.9 350.2 112.3 343.9 C106.2 340.1 99.1 337.9 93.3 333.7 C88.5 330.2 85 325.4 81.3 320.9 C71.1 309 66 303.9 62 288.3 C66.4 274.4 81 267.6 92 259.4 C95.9 256.5 99.4 253.1 103.2 249.9 C111.1 243 119.3 237.2 123.8 227.3 C126.2 222.2 126.3 216.4 127.2 210.8 C128.7 205.5 128.8 200.3 129.6 194.9 C130.6 188.9 133.3 183.6 136.1 178.4";

// The mantle's inner edges, against the coat.
const NAPE_TO_FOREHEAD =
  "C457.9 305.3 458.4 279.5 460 265.3 C458 258.7 454.6 252.4 451.3 246.3 C447.4 239.1 441.6 230.8 435.7 225.1 C432.3 221.9 428.4 219.3 425.4 215.7 C414.2 202.5 411.1 189.8 391.6 186.8 C376.2 184.4 364.5 191.2 350.9 196.8 C343.3 194.3 336 191.2 328.4 188.6 C312.1 183.2 287.1 177.7 269.9 177.3 C234.4 176.4 203.5 190.9 171.6 204.5 C163 208.1 154.3 210.8 145.8 214.5 C143.4 211.1 144.2 206.9 143.6 202.9 C142.5 196.2 138.7 188.4 136.1 178.4";
const SHOULDER_TO_NAPE =
  "C465 452.4 447.6 442.9 429.6 436.3 C422.5 433.6 418.3 430.5 417.1 423.5 C417.2 419.3 418.4 416 419.5 411.9 C420 409.6 420.1 407.2 420.8 405 C422.2 399.8 425.4 394.8 427.8 390.1 C430.4 384.9 432.5 379.7 435.6 374.8 C438.7 369.5 442.7 364.6 445.7 359.3 C449.2 353.6 451.8 347.3 454 341.5";

const coat = (tileEdge: string) =>
  `M136.1 178.4 ${FOREHEAD_TO_CROWN} ${CROWN_TO_NAPE} C459.6 322.6 456 332 454 341.5 ${NAPE_TO_SHOULDER} ${tileEdge} ${CHEST_TO_FOREHEAD} Z`;
const mantle = (tileEdge: string) =>
  `M136.1 178.4 ${FOREHEAD_TO_CROWN} ${CROWN_TO_NAPE} ${NAPE_TO_FOREHEAD} Z M454 341.5 ${NAPE_TO_SHOULDER} ${tileEdge} ${SHOULDER_TO_NAPE} Z`;

export const BADGER = {
  /** The coat, with the tile's bottom corners built in. */
  coat: coat(
    "C492.2 401.9 500.8 414 507.9 426.7 A116 116 0 0 1 396 512 L116 512 A116 116 0 0 1 105.3 511.5 C107.6 505.4 110.6 499.4 113.6 493.6",
  ),
  /** The coat on a square tile, for the icon the system rounds itself. */
  coatSquare: coat("C494 404.3 504.4 419 512 434.7 L512 512 L105.1 512 C107.4 505.7 110.5 499.5 113.6 493.6"),
  /** The mantle: a pale cap over the crown, and the sweep down the back of the neck. */
  mantle: mantle("C492.2 401.9 500.8 414 507.9 426.7 A116 116 0 0 1 485.6 469.6 C483.9 468.1 482.1 466.5 480.3 465.1"),
  /** The mantle on a square tile. */
  mantleSquare: mantle("C494 404.3 504.4 419 512 434.7 L512 500.1 C503.2 486.7 492.4 475 480.3 465.1"),
  /** One slanted honey eye, with a calm level gaze. */
  eye: "M218.4 244.6 C221.6 238.3 230 231.2 241.4 228.8 C251.4 226.7 260.1 229 263.8 232.7 C259.9 236.4 253.5 243 245.3 247.5 C236.4 252.5 224.8 250.4 218.4 244.6 Z",
} as const;

export interface LogoColors { tile: string; coat: string; mantle: string; eyes: string }

export function logoColors(tokens: Tokens, dark = false): LogoColors {
  const hex = (name: string) => hexOf(tokens, name, dark ? "night" : "paper");
  return { tile: hex("logo-tile"), coat: hex("logo-coat"), mantle: hex("logo-mantle"), eyes: hex("logo-eyes") };
}

/** The three layers, in the 512 box. `square` leaves the tile's corners to whoever shows it. */
export function layers(colors: LogoColors, indent: string, square = false): string {
  const radius = square ? "" : ` rx="${TILE.radius}"`;
  return [
    `<g id="tile"><rect width="${TILE.size}" height="${TILE.size}"${radius} fill="${colors.tile}"/></g>`,
    `<g id="animal">`,
    `  <path fill="${colors.coat}" d="${square ? BADGER.coatSquare : BADGER.coat}"/>`,
    `  <path fill="${colors.mantle}" d="${square ? BADGER.mantleSquare : BADGER.mantle}"/>`,
    `</g>`,
    `<g id="accent" fill="${colors.eyes}"><path d="${BADGER.eye}"/></g>`,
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
