// crates/dffy/src/theme/dffy.rs: the app's `dffy-dark` and `dffy-light` themes, as the palettes
// theme.rs lays onto its roles. The app draws them on the terminal's own background, so only
// text colors, a few roles of their own and the background they are made for go across.

import { hexOf, SHIPPED, type Tokens } from "./tokens.ts";

/** A field of theme.rs's `Palette`, and the token that fills it. */
const SLOTS = [
  ["bg", "bg"],
  ["fg", "text"],
  ["gutter", "gutter"],
  ["muted", "dim"],
  ["green", "added"],
  ["red", "removed"],
  ["yellow", "gold"],
  ["blue", "purple"],
  ["cyan", "cyan"],
  ["purple", "purple"],
  ["orange", "peach"],
] as const;

/** Lines the themes set themselves, where the rule theme.rs shares between palettes doesn't suit
 * them: the tints of changed lines, the landed line in honey, and chips as solid as the dark
 * theme's in the light one, whose accents that rule would thin out. `{name}` is a token. */
const OWN = {
  dark: [
    ["added-tint", "{added-bg}"],
    ["removed-tint", "{removed-bg}"],
    ["modified-tint", "{changed-bg}"],
    ["moved-tint", "{moved-bg}"],
    ["search-match", "{bg} on {gold}"],
    ["search-current", "bold {bg} on {peach}"],
    ["status-tag", "{bg} on {purple}"],
    ["landed", "on {landed-bg}"],
  ],
  light: [
    ["added-tint", "{added-bg}"],
    ["removed-tint", "{removed-bg}"],
    ["modified-tint", "{changed-bg}"],
    ["moved-tint", "{moved-bg}"],
    ["search-match", "{text} on {honey-300}"],
    ["search-current", "bold {text} on {honey-400}"],
    ["status-tag", "{bg} on {purple}"],
    ["landed", "on {landed-bg}"],
  ],
} as const;

/** A `syntax-` key of a theme file, the token that colors it, and an attribute. Without a token
 * the key is left empty, which is the text color. */
export const SYNTAX: readonly (readonly [key: string, token?: string, attribute?: string])[] = [
  ["keyword", "pink"],
  ["string", "gold"],
  ["escape", "pink"],
  ["comment", "dim", "italic"],
  ["function", "purple"],
  ["type", "cyan"],
  ["number", "peach"],
  ["constant", "peach"],
  ["operator", "muted"],
  ["punctuation", "muted"],
  ["property"],
  ["variable-builtin", "pink", "italic"],
  ["attribute", "peach"],
  ["tag", "pink"],
  ["label", "cyan"],
];

function palette(tokens: Tokens, scheme: keyof typeof SHIPPED): string {
  const theme = SHIPPED[scheme];
  const slots = SLOTS.map(([field, token]) => `    ${field}: "${hexOf(tokens, token, theme)}",`);
  const own = OWN[scheme].map(
    ([key, value]) => `${key} = ${value.replace(/\{([a-z0-9-]+)\}/g, (_, token: string) => hexOf(tokens, token, theme))}`
  );
  const syntax = SYNTAX.map(([key, token, attribute]) =>
    [`syntax-${key} =`, attribute, token && hexOf(tokens, token, theme)].filter(Boolean).join(" ")
  );
  return `pub(super) const ${scheme.toUpperCase()}: Palette = Palette {
    name: "dffy-${scheme}",
${slots.join("\n")}
    own: "${own.join("\n")}",
    syntax: "${syntax.join("\n")}",
};`;
}

export function renderAppThemes(tokens: Tokens): string {
  return `// Generated from design/tokens. Do not edit; edit the tokens and run \`task design:build\`.

use super::Palette;

${palette(tokens, "dark")}

${palette(tokens, "light")}
`;
}
