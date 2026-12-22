// The dffy theme as a palette another tool can take: fourteen named colors and the terminal's
// sixteen, for the dark and the light theme of each flavor. The app's themes, the site and the
// ports are all this palette laid onto what each of them calls its colors, so a port is a
// renderer here and nothing else.
//
// To port it to another tool:
// 1. Write a renderer that takes `spec(tokens, flavor, scheme)` and returns the tool's theme file.
// 2. Add its files to `committedOutputs` in build.ts, under design/ports/<tool>/.
// 3. Map by what a color is for, not by its name in the tool: a flavor's keyword color is pink
//    in one and coral in another, and the ANSI order below says which of the sixteen it takes.

import { appTheme, type Flavor, hexOf, type Scheme, SHIPPED, type Tokens } from "./tokens.ts";

/** The named colors, the token each one is, and what it is for. */
export const NAMED = [
  ["background", "bg", "The ground: a terminal's background, a page."],
  ["surface", "panel", "A step above the ground: the current line, a panel, a popup."],
  ["selection", "line", "Selected text and the selected row."],
  ["comment", "dim", "Comments, line numbers' neighbors, what can wait."],
  ["foreground", "text", "Text."],
  ["red", "removed", "Removed lines, errors."],
  ["green", "added", "Added lines, success."],
  ["blue", "changed", "Changed lines. Not a syntax color."],
  ["keyword", "keyword", "Keywords, tags."],
  ["function", "function", "Functions, file names, the status chip."],
  ["type", "type", "Types, attributes, warnings, search matches."],
  ["string", "string", "Strings."],
  ["number", "number", "Numbers, constants."],
  ["hint", "hint", "The viewer's hunk headers and hints."],
] as const;

export type Name = (typeof NAMED)[number][0];

// The terminal's 16 colors by what programs use them for, not by name: black is a surface a step
// off the background and white is text, so a screen reads in the light theme too. Yellow, blue
// and magenta are the flavor's type, function and keyword colors, so a program that asks for
// blue gets the flavor's accent rather than the color of a changed line.
const ANSI = (surface: string) => [
  surface, "removed", "added", "type", "function", "keyword", "hint", "muted",
  "dim", "removed", "added", "type", "function", "keyword", "hint", "text",
];
const SURFACE = { dark: "bg-raised", light: "bg-sunk" } as const;

export interface Spec {
  name: string;
  scheme: Scheme;
  colors: Record<Name, string>;
  ansi: string[];
}

export function spec(tokens: Tokens, flavor: Flavor, scheme: Scheme): Spec {
  const hex = (token: string) => hexOf(tokens, token, flavor[scheme]);
  return {
    name: appTheme(flavor, scheme),
    scheme,
    colors: Object.fromEntries(NAMED.map(([name, token]) => [name, hex(token)])) as Spec["colors"],
    ansi: ANSI(SURFACE[scheme]).map(hex),
  };
}

/** www/capture/terminal.json: the terminal the site's mocks and the README's images are recorded
 * in, for each theme of the default flavor. The app's themes paint no background, so a recording
 * needs the terminal's own colors too; `line` is the hairline around a window drawn for one. */
export function renderTerminal(tokens: Tokens): string {
  const terminal = (scheme: Scheme) => {
    const { name, colors, ansi } = spec(tokens, SHIPPED, scheme);
    return { theme: name, bg: colors.background, fg: colors.foreground, line: colors.selection, palette: ansi };
  };
  return `${JSON.stringify({ dark: terminal("dark"), light: terminal("light") }, null, 2)}\n`;
}

/** design/ports/ghostty/<theme>: a flavor's theme as a Ghostty theme file. */
export function renderGhostty(tokens: Tokens, flavor: Flavor, scheme: Scheme): string {
  const { colors, ansi } = spec(tokens, flavor, scheme);
  return `${[
    ...ansi.map((color, i) => `palette = ${i}=${color}`),
    `background = ${colors.background}`,
    `foreground = ${colors.foreground}`,
    `cursor-color = ${colors.function}`,
    `cursor-text = ${colors.background}`,
    `selection-background = ${colors.selection}`,
    `selection-foreground = ${colors.foreground}`,
  ].join("\n")}\n`;
}
