// www/src/lib/code-theme-{light,dark}.json: the TextMate themes the site's code blocks are
// highlighted with, one per shipped theme. The roles take the same tokens as the app's syntax
// colors in app.ts, so code reads the same on a page as in a dffy screen beside it.

import { hexOf, SHIPPED, type Tokens } from "./tokens.ts";

/** Scopes, the token that colors them, and an attribute. Between two scopes that both match, the
 * more specific one wins, whatever the order here. */
const SCOPES: readonly (readonly [token: string, scopes: readonly string[], attribute?: string])[] = [
  ["dim", ["comment", "punctuation.definition.comment"], "italic"],
  ["pink", ["keyword", "storage", "variable.language", "entity.name.tag", "constant.character.escape"]],
  ["gold", ["string", "punctuation.definition.string", "markup.inline.raw"]],
  ["cyan", ["entity.name.type", "entity.name.class", "support.type", "support.class"]],
  ["peach", ["constant", "entity.other.attribute-name"]],
  ["purple", ["entity.name.function", "entity.name.command", "support.function", "entity.name.section", "markup.heading"]],
  ["muted", ["punctuation", "keyword.operator"]],
  ["text", ["variable", "support.type.property-name"]],
  ["added", ["markup.inserted"]],
  ["removed", ["markup.deleted"]],
  ["changed", ["markup.changed"]],
];

export function renderCodeTheme(tokens: Tokens, scheme: keyof typeof SHIPPED): string {
  const hex = (name: string) => hexOf(tokens, name, SHIPPED[scheme]);
  const theme = {
    name: `dffy-${scheme}`,
    type: scheme,
    colors: { "editor.background": hex("bg"), "editor.foreground": hex("text") },
    tokenColors: SCOPES.map(([token, scope, fontStyle]) => ({ scope, settings: { foreground: hex(token), fontStyle } })),
  };
  return `${JSON.stringify(theme, null, 2)}\n`;
}
