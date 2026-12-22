// crates/dffy/src/theme/dffy.rs: the app's dffy themes, one dark and one light for each flavor,
// as the palettes theme.rs lays onto its roles. The app draws them on the terminal's own
// background, so only text colors, a few roles of their own and the background they are made for
// go across.

import { appTheme, FLAVORS, type Flavor, hexOf, type Scheme, SHIPPED, type Tokens } from "./tokens.ts";

/** A field of theme.rs's `Palette`, and the token that fills it. */
const SLOTS = [
  ["bg", "bg"],
  ["fg", "text"],
  ["gutter", "gutter"],
  ["muted", "dim"],
  ["green", "added"],
  ["red", "removed"],
  ["yellow", "type"],
  ["blue", "function"],
  ["cyan", "hint"],
  ["purple", "moved"],
  ["orange", "current-bg"],
] as const;

/** Lines the themes set themselves, where the rule theme.rs shares between palettes doesn't suit
 * them: the tints of changed lines, the landed line in a yellow no changed line has, and chips
 * as solid as the dark themes' in the light ones, whose accents that rule would thin out.
 * `{name}` is a token. */
const OWN = {
  dark: [
    ["added-tint", "{added-bg}"],
    ["removed-tint", "{removed-bg}"],
    ["modified-tint", "{changed-bg}"],
    ["moved-tint", "{moved-bg}"],
    ["search-match", "{bg} on {type}"],
    ["search-current", "bold {bg} on {current-bg}"],
    ["status-tag", "{bg} on {function}"],
    ["landed", "on {landed-bg}"],
  ],
  light: [
    ["added-tint", "{added-bg}"],
    ["removed-tint", "{removed-bg}"],
    ["modified-tint", "{changed-bg}"],
    ["moved-tint", "{moved-bg}"],
    ["search-match", "{text} on {match-bg}"],
    ["search-current", "bold {text} on {current-bg}"],
    ["status-tag", "{bg} on {function}"],
    ["landed", "on {landed-bg}"],
  ],
} as const;

/** A `syntax-` key of a theme file, the token that colors it, and an attribute. Without a token
 * the key is left empty, which is the text color. */
export const SYNTAX: readonly (readonly [key: string, token?: string, attribute?: string])[] = [
  ["keyword", "keyword"],
  ["string", "string"],
  ["escape", "keyword"],
  ["comment", "dim", "italic"],
  ["function", "function"],
  ["type", "type"],
  ["number", "number"],
  ["constant", "number"],
  ["operator", "muted"],
  ["punctuation", "muted"],
  ["property"],
  ["variable-builtin", "keyword", "italic"],
  ["attribute", "type"],
  ["tag", "keyword"],
  ["label", "hint"],
];

/** The name of a flavor's palette in the generated file: `DARK` and `LIGHT` for the default. */
export const constant = (flavor: Flavor, scheme: Scheme) =>
  appTheme(flavor, scheme).replace("dffy-", "").replace(/-/g, "_").toUpperCase();

function palette(tokens: Tokens, flavor: Flavor, scheme: Scheme): string {
  const theme = flavor[scheme];
  const slots = SLOTS.map(([field, token]) => `    ${field}: "${hexOf(tokens, token, theme)}",`);
  const own = OWN[scheme].map(
    ([key, value]) => `${key} = ${value.replace(/\{([a-z0-9-]+)\}/g, (_, token: string) => hexOf(tokens, token, theme))}`
  );
  const syntax = SYNTAX.map(([key, token, attribute]) =>
    [`syntax-${key} =`, attribute, token && hexOf(tokens, token, theme)].filter(Boolean).join(" ")
  );
  return `pub(super) const ${constant(flavor, scheme)}: Palette = Palette {
    name: "${appTheme(flavor, scheme)}",
${slots.join("\n")}
    own: "${own.join("\n")}",
    syntax: "${syntax.join("\n")}",
};`;
}

export function renderAppThemes(tokens: Tokens): string {
  const palettes = (["dark", "light"] as const).flatMap((scheme) => FLAVORS.map((flavor) => palette(tokens, flavor, scheme)));
  return `// Generated from design/tokens. Do not edit; edit the tokens and run \`task design:build\`.
// \`${constant(SHIPPED, "dark")}\` and \`${constant(SHIPPED, "light")}\` are the default flavor, ${SHIPPED.name}.

use super::Palette;

${palettes.join("\n\n")}
`;
}
