import { expect, test } from "bun:test";
import { join } from "node:path";
import { renderAppThemes } from "../src/app.ts";
import { renderSiteCss } from "../src/css.ts";
import { logoColors, renderIcon, renderLogo } from "../src/logo.ts";
import { buildPalette, contrastFailures } from "../src/palette.ts";
import { hexOf, loadTokens, parseTokens, resolved, SHIPPED, THEMES } from "../src/tokens.ts";

const tokens = loadTokens(join(import.meta.dir, "../tokens"));

const sample = (bg: unknown) => ({
  "a.tokens.json": {
    brand: { paper: { $value: "#f4efe3" }, char: { $value: "#25221e" } },
    surface: { bg },
  },
});

test("a token resolves through its alias", () => {
  const t = parseTokens(sample({ $value: "{brand.paper}" }));
  expect(resolved(t, "bg", "paper")).toBe("#f4efe3");
});

test("a theme takes a missing mode from its base, then from $value", () => {
  const t = parseTokens(sample({ $value: "{brand.paper}", $extensions: { mode: { night: "{brand.char}" } } }));
  expect(resolved(t, "bg", "sand")).toBe("#f4efe3");
  expect(resolved(t, "bg", "night")).toBe("#25221e");
  expect(resolved(t, "bg", "char")).toBe("#25221e");
  expect(resolved(t, "bg", "chalk")).toBe("#f4efe3");
  expect(resolved(t, "bg", "graphite")).toBe("#25221e");
});

test("an alias to nothing, a mode that is no theme and a color outside sRGB are refused", () => {
  expect(() => parseTokens(sample({ $value: "{brand.missing}" }))).toThrow("names no token");
  expect(() => parseTokens(sample({ $value: "#ffffff", $extensions: { mode: { noon: "#000000" } } }))).toThrow("mode noon");
  expect(() => parseTokens(sample({ $value: "oklch(0.95 0.2 25)" }))).toThrow("outside sRGB");
});

test("the tokens pass the contrast gate in every theme", () => {
  const palette = buildPalette(tokens);
  expect(palette.themes.map((t) => t.name)).toEqual(THEMES.map((t) => t.name));
  expect(contrastFailures(palette)).toEqual([]);
});

test("the gate names a text color that is too faint", () => {
  const palette = buildPalette(tokens);
  const paper = palette.themes[0];
  if (!paper) throw new Error("no theme");
  paper.colors.dim = paper.colors.line;
  expect(contrastFailures(palette).some((f) => f.startsWith("paper: dim on bg"))).toBe(true);
});

test("the gate names a code color that is too faint", () => {
  const palette = buildPalette(tokens);
  const paper = palette.themes[0];
  if (!paper) throw new Error("no theme");
  paper.code.keyword = paper.colors.line;
  expect(contrastFailures(palette).some((f) => f.startsWith("paper: keyword on bg"))).toBe(true);
});

test("the site takes the light shipped theme, then the dark one, in each name", () => {
  const [light, dark] = [resolved(tokens, "bg", SHIPPED.light), resolved(tokens, "bg", SHIPPED.dark)];
  expect(renderSiteCss(tokens)).toContain(`--bg: light-dark(${light}, ${dark});`);
});

test("the app's themes are the shipped themes, on their backgrounds", () => {
  const rust = renderAppThemes(tokens);
  expect(rust).toContain(`name: "dffy-dark",\n    bg: "${hexOf(tokens, "bg", SHIPPED.dark)}",`);
  expect(rust).toContain(`name: "dffy-light",\n    bg: "${hexOf(tokens, "bg", SHIPPED.light)}",`);
  expect(rust).toContain(`syntax-comment = italic ${hexOf(tokens, "dim", SHIPPED.light)}\n`);
  expect(rust).toContain(`added-tint = ${hexOf(tokens, "added-bg", SHIPPED.dark)}\n`);
});

test("the gate names a logo whose coat is lost on its tile", () => {
  const palette = buildPalette(tokens);
  palette.logo.dark.tile = "#2b2824";
  expect(contrastFailures(palette)).toEqual([
    "logo (dark): coat on tile: #0e0d0c on #2b2824 is 1.32:1, under 2.5:1",
  ]);
});

test("the scales keep the brand colors at their steps", () => {
  expect(hexOf(tokens, "honey-400")).toBe(hexOf(tokens, "honey"));
  expect(hexOf(tokens, "ash-100")).toBe(hexOf(tokens, "paper"));
  expect(hexOf(tokens, "ash-900")).toBe(hexOf(tokens, "char"));
});

test("the logo is flat shapes in the brand colors", () => {
  const svg = renderLogo(logoColors(tokens), "note");
  for (const banned of ["clipPath", "Gradient", "filter", "stroke", "<text"]) expect(svg).not.toContain(banned);
  for (const name of ["paper", "char", "bone", "honey"]) expect(svg).toContain(hexOf(tokens, name));
  expect(renderIcon(logoColors(tokens, true))).toContain(hexOf(tokens, "night"));
});
