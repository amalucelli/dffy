// The scales and the themes as custom properties: dist/tokens.css for design tools, with every
// theme by name, and www/src/styles/tokens.css for the site, with only the two it draws in.

import { toHex } from "./color.ts";
import { CODE, DIFFS, THEME_KEYS } from "./palette.ts";
import { resolved, SHIPPED, THEMES, type ThemeName, type Tokens } from "./tokens.ts";

const HEADER = "/* Generated from design/tokens. Do not edit; edit the tokens and run `task design:build`. */";
// Without the line numbers' color: a page has none to draw, and the site's own `--gutter` is
// its margin.
const ACCENTS = CODE.filter((name) => name !== "gutter");
const NAMES = [...THEME_KEYS, ...DIFFS.flatMap((d) => [d, `${d}-fill`, `${d}-bg`]), "on-fill", ...ACCENTS];

const theme = (tokens: Tokens, name: ThemeName, indent: string) =>
  NAMES.map((n) => `${indent}--${n}: ${resolved(tokens, n, name)};`).join("\n");

function scales(tokens: Tokens): string {
  const steps = ["brand", "honey", "ash"]
    .flatMap((g) => tokens.groups.get(g)?.tokens ?? [])
    .map((t) => `  --${t.group === "brand" ? `brand-${t.name}` : t.name}: ${toHex(resolved(tokens, t.name, "paper"))};`);
  return `:root {\n${steps.join("\n")}\n}`;
}

export function renderTokensCss(tokens: Tokens): string {
  const named = THEMES.map(
    (t) => `[data-theme='${t.name}'] {\n  color-scheme: ${t.scheme};\n${theme(tokens, t.name, "  ")}\n}`
  ).join("\n\n");
  return `${HEADER}

${scales(tokens)}

/* ${SHIPPED.dark} is the default and ${SHIPPED.light} follows the system; data-theme picks any theme by name. */
:root {
  color-scheme: dark light;
${theme(tokens, SHIPPED.dark, "  ")}
}

@media (prefers-color-scheme: light) {
  :root {
${theme(tokens, SHIPPED.light, "    ")}
  }
}

${named}
`;
}

/** The site's two themes in one block: each name is `light-dark()` of its two colors, so an
 * element takes the theme its own `color-scheme` asks for, and a part of a page can be in the
 * other one. */
export function renderSiteCss(tokens: Tokens): string {
  const names = NAMES.map((n) => {
    const [light, dark] = [resolved(tokens, n, SHIPPED.light), resolved(tokens, n, SHIPPED.dark)];
    return `  --${n}: ${light === dark ? light : `light-dark(${light}, ${dark})`};`;
  });
  return `${HEADER}

${scales(tokens)}

/* ${SHIPPED.light} where color-scheme is light, ${SHIPPED.dark} where it is dark. */
:root {
  color-scheme: light dark;
${names.join("\n")}
}
`;
}
