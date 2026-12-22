// dist/tokens.css: the scales and the four themes as custom properties, for the site and for
// design tools. Dark is the default, as on dffy.dev; data-theme picks a theme by name.

import { toHex } from "./color.ts";
import { DIFFS, THEME_KEYS } from "./palette.ts";
import { resolved, THEMES, type ThemeName, type Tokens } from "./tokens.ts";

export function renderTokensCss(tokens: Tokens): string {
  const scale = ["brand", "honey", "ash"]
    .flatMap((g) => tokens.groups.get(g)?.tokens ?? [])
    .map((t) => `  --${t.group === "brand" ? `brand-${t.name}` : t.name}: ${toHex(resolved(tokens, t.name, "paper"))};`);
  const names = [...THEME_KEYS, ...DIFFS.flatMap((d) => [d, `${d}-fill`, `${d}-bg`]), "on-fill"];
  const theme = (name: ThemeName, indent: string) =>
    names.map((n) => `${indent}--${n}: ${resolved(tokens, n, name)};`).join("\n");
  const scheme = (name: ThemeName) => THEMES.find((t) => t.name === name)?.scheme;
  const named = THEMES.map(
    (t) => `[data-theme='${t.name}'] {\n  color-scheme: ${scheme(t.name)};\n${theme(t.name, "  ")}\n}`
  ).join("\n\n");
  return `/* Generated from design/tokens. Do not edit; edit the tokens and run \`task design:build\`. */

:root {
${scale.join("\n")}
}

/* Night is the default and paper follows the system; data-theme picks any of the four. */
:root {
  color-scheme: dark light;
${theme("night", "  ")}
}

@media (prefers-color-scheme: light) {
  :root {
${theme("paper", "    ")}
  }
}

${named}
`;
}
