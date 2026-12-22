// The dffy theme as a palette another tool can take: thirteen named colors and the terminal's
// sixteen, once per shipped theme. The app's themes, the site and the ports are all this palette
// laid onto what each of them calls its colors, so a port is a renderer here and nothing else.
//
// To port it to another tool:
// 1. Write a renderer that takes `spec(tokens, scheme)` and returns the tool's theme file.
// 2. Add its files to `committedOutputs` in build.ts, under design/ports/<tool>/.
// 3. Map by name, not by look: a tool's "blue" is `purple` here, as in the ANSI order below.

import { hexOf, SHIPPED, type Tokens } from "./tokens.ts";

export type Scheme = keyof typeof SHIPPED;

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
  ["gold", "gold", "Honey as text: strings, warnings, search matches."],
  ["purple", "purple", "Functions, file names, the status chip, moved code."],
  ["pink", "pink", "Keywords, tags."],
  ["cyan", "cyan", "Types, hunk headers, hints."],
  ["peach", "peach", "Numbers, constants, attributes."],
] as const;

export type Name = (typeof NAMED)[number][0];

// The terminal's 16 colors by what programs use them for, not by name: black is a surface a step
// off the background and white is text, so a screen reads in the light theme too. Blue is purple
// and magenta is pink, the order the theme's relatives use, so a program that asks for blue gets
// the theme's accent rather than the color of a changed line.
const ANSI = (surface: string) => [
  surface, "removed", "added", "gold", "purple", "pink", "cyan", "muted",
  "dim", "removed", "added", "gold", "purple", "pink", "cyan", "text",
];
const SURFACE = { dark: "bg-raised", light: "bg-sunk" } as const;

export interface Spec {
  name: string;
  scheme: Scheme;
  colors: Record<Name, string>;
  ansi: string[];
}

export function spec(tokens: Tokens, scheme: Scheme): Spec {
  const hex = (token: string) => hexOf(tokens, token, SHIPPED[scheme]);
  return {
    name: `dffy-${scheme}`,
    scheme,
    colors: Object.fromEntries(NAMED.map(([name, token]) => [name, hex(token)])) as Spec["colors"],
    ansi: ANSI(SURFACE[scheme]).map(hex),
  };
}

/** www/capture/terminal.json: the terminal the site's mocks and the README's images are recorded
 * in, for each theme. The app's themes paint no background, so a recording needs the terminal's
 * own colors too; `line` is the hairline around a window drawn for one. */
export function renderTerminal(tokens: Tokens): string {
  const terminal = (scheme: Scheme) => {
    const { name, colors, ansi } = spec(tokens, scheme);
    return { theme: name, bg: colors.background, fg: colors.foreground, line: colors.selection, palette: ansi };
  };
  return `${JSON.stringify({ dark: terminal("dark"), light: terminal("light") }, null, 2)}\n`;
}

/** design/ports/ghostty/dffy-{dark,light}: a Ghostty theme file. */
export function renderGhostty(tokens: Tokens, scheme: Scheme): string {
  const { colors, ansi } = spec(tokens, scheme);
  return `${[
    ...ansi.map((color, i) => `palette = ${i}=${color}`),
    `background = ${colors.background}`,
    `foreground = ${colors.foreground}`,
    `cursor-color = ${colors.gold}`,
    `cursor-text = ${colors.background}`,
    `selection-background = ${colors.selection}`,
    `selection-foreground = ${colors.foreground}`,
  ].join("\n")}\n`;
}
