// The resolved colors the style guide shows and palette.json exports, as hex with their contrast
// ratios, and the contrast gate. One computation for all three, so they can't disagree.

import { contrast, toOklch } from "./color.ts";
import { type LogoColors, logoColors } from "./logo.ts";
import { hexOf, THEMES, type ThemeName, type Tokens } from "./tokens.ts";

export const THEME_KEYS = [
  "bg", "bg-sunk", "panel", "bg-raised", "line", "line-strong",
  "text", "muted", "dim",
  "primary", "primary-text", "accent", "link", "ring",
] as const;
export const DIFFS = ["added", "removed", "changed"] as const;
export const CODE = ["gutter", "keyword", "function", "type", "string", "number", "hint"] as const;

export interface Step { step: string; hex: string; oklch: string; onPaper: number; onNight: number }
export interface DiffColor { text: string; fill: string; onFill: string; bg: string; textOnBg: number; textOnPanel: number; textOnTint: number; labelOnFill: number }
export interface ThemePalette {
  name: ThemeName;
  scheme: "light" | "dark";
  colors: Record<(typeof THEME_KEYS)[number], string>;
  diff: Record<(typeof DIFFS)[number], DiffColor>;
  code: Record<(typeof CODE)[number], string>;
}
export interface Palette {
  brand: Record<string, { hex: string; oklch: string }>;
  /** The logo's fills: on its own tile, and logo-alt on the dark one. */
  logo: { light: LogoColors; dark: LogoColors };
  honey: Step[];
  ash: Step[];
  themes: ThemePalette[];
}

const ratio = (a: string, b: string) => Number(contrast(a, b).toFixed(2));

export function buildPalette(tokens: Tokens): Palette {
  const brand: Palette["brand"] = {};
  for (const t of tokens.groups.get("brand")?.tokens ?? []) {
    const hex = hexOf(tokens, t.name);
    brand[t.name] = { hex, oklch: toOklch(hex) };
  }
  const paper = hexOf(tokens, "bg", "paper");
  const night = hexOf(tokens, "bg", "night");
  const scale = (group: string): Step[] =>
    (tokens.groups.get(group)?.tokens ?? []).map((t) => {
      const hex = hexOf(tokens, t.name);
      return { step: t.name.slice(group.length + 1), hex, oklch: toOklch(hex), onPaper: ratio(hex, paper), onNight: ratio(hex, night) };
    });
  const themes = THEMES.map((theme): ThemePalette => {
    const hex = (name: string) => hexOf(tokens, name, theme.name);
    const colors = Object.fromEntries(THEME_KEYS.map((k) => [k, hex(k)])) as ThemePalette["colors"];
    const diff = Object.fromEntries(
      DIFFS.map((d) => {
        const [text, fill, bg, onFill] = [hex(d), hex(`${d}-fill`), hex(`${d}-bg`), hex("on-fill")];
        return [d, {
          text, fill, onFill, bg,
          textOnBg: ratio(text, colors.bg),
          textOnPanel: ratio(text, colors.panel),
          textOnTint: ratio(text, bg),
          labelOnFill: ratio(onFill, fill),
        }];
      })
    ) as ThemePalette["diff"];
    const code = Object.fromEntries(CODE.map((k) => [k, hex(k)])) as ThemePalette["code"];
    return { name: theme.name, scheme: theme.scheme, colors, diff, code };
  });
  const logo = { light: logoColors(tokens), dark: logoColors(tokens, true) };
  return { brand, logo, honey: scale("honey"), ash: scale("ash"), themes };
}

/** What fails the contrast rules: text at 4.5:1, marks and outlines at 3:1, and the logo's
 * shapes against each other. Empty when all pass. */
export function contrastFailures(palette: Palette): string[] {
  const failures: string[] = [];
  const need = (what: string, a: string, b: string, min: number) => {
    const r = contrast(a, b);
    if (r < min) failures.push(`${what}: ${a} on ${b} is ${r.toFixed(2)}:1, under ${min}:1`);
  };
  for (const [cut, c] of Object.entries(palette.logo)) {
    need(`logo (${cut}): coat on tile`, c.coat, c.tile, 2.5);
    need(`logo (${cut}): mantle on coat`, c.mantle, c.coat, 3);
    need(`logo (${cut}): eyes on coat`, c.eyes, c.coat, 3);
  }
  for (const { name, colors, diff, code } of palette.themes) {
    for (const key of CODE) need(`${name}: ${key} on bg`, code[key], colors.bg, key === "gutter" ? 3 : 4.5);
    for (const surface of ["bg", "panel"] as const) {
      for (const key of ["text", "muted", "dim", "link"] as const) {
        need(`${name}: ${key} on ${surface}`, colors[key], colors[surface], 4.5);
      }
      for (const key of ["accent", "ring"] as const) {
        need(`${name}: ${key} on ${surface}`, colors[key], colors[surface], 3);
      }
    }
    need(`${name}: text on bg-sunk`, colors.text, colors["bg-sunk"], 4.5);
    need(`${name}: muted on bg-sunk`, colors.muted, colors["bg-sunk"], 4.5);
    need(`${name}: primary-text on primary`, colors["primary-text"], colors.primary, 4.5);
    for (const [d, c] of Object.entries(diff)) {
      need(`${name}: ${d} on bg`, c.text, colors.bg, 4.5);
      need(`${name}: ${d} on panel`, c.text, colors.panel, 4.5);
      need(`${name}: ${d} on ${d}-bg`, c.text, c.bg, 4.5);
      need(`${name}: text on ${d}-bg`, colors.text, c.bg, 4.5);
      need(`${name}: on-fill on ${d}-fill`, c.onFill, c.fill, 4.5);
    }
  }
  return failures;
}

export function renderPaletteJson(palette: Palette): string {
  const themes = Object.fromEntries(palette.themes.map((t) => [t.name, { scheme: t.scheme, ...t.colors, diff: t.diff, code: t.code }]));
  const steps = (scale: Step[]) =>
    Object.fromEntries(scale.map((s) => [s.step, { hex: s.hex, oklch: s.oklch, contrastOnPaper: s.onPaper, contrastOnNight: s.onNight }]));
  return `${JSON.stringify({ brand: palette.brand, logo: palette.logo, honey: steps(palette.honey), ash: steps(palette.ash), themes }, null, 2)}\n`;
}
