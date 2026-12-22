// Loads design/tokens/*.tokens.json, checks them and resolves a token's value in a theme.
//
// A file holds groups; a group holds tokens. A token's $value is its color in the paper theme,
// and $extensions.mode holds the themes where it differs, by name. A value is `#rrggbb`, `oklch(L C H)`
// or an alias, `{group.token}`.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { inGamut, toHex } from "./color.ts";

/** The themes, light and dark. A theme that leaves a token out takes it from `base`. Chalk and
 * graphite are paper and night on neutral grays: candidates, listed beside the one they rival. */
export const THEMES = [
  { name: "paper", scheme: "light", base: null, title: "Paper", note: "The light default: near-white with a warm cast, white panels." },
  { name: "chalk", scheme: "light", base: "paper", title: "Chalk", note: "Paper on neutral grays. A candidate: honey is the only warm thing on the page." },
  { name: "night", scheme: "dark", base: null, title: "Night", note: "The dark default: a warm dark gray, a step under the badger's coat." },
  { name: "graphite", scheme: "dark", base: "night", title: "Graphite", note: "Night on neutral grays. A candidate: honey is the only warm thing on the page." },
  { name: "sand", scheme: "light", base: "paper", title: "Sand", note: "The warm light one: the logo's tile as the page." },
  { name: "char", scheme: "dark", base: "night", title: "Char", note: "The soft dark one: the badger's coat as the page, lower contrast." },
  { name: "dawn", scheme: "light", base: "paper", title: "Dawn", note: "Dusk's light: lavender-white, plum ink and mauve grays." },
  { name: "dusk", scheme: "dark", base: "night", title: "Dusk", note: "A purple-tinted dark with mauve grays and pastel accents, in the family of Dracula and Rosé Pine." },
  { name: "matte-light", scheme: "light", base: "paper", title: "Matte light", note: "Matte's light: a neutral paper with gray text." },
  { name: "matte", scheme: "dark", base: "night", title: "Matte", note: "A neutral near-black with gray text and dusk's pastel accents." },
  { name: "ember-light", scheme: "light", base: "matte-light", title: "Ember light", note: "Ember's light: matte's paper with the warm accents in their deep shades." },
  { name: "ember", scheme: "dark", base: "matte", title: "Ember", note: "The default: a neutral dark gray, two steps lighter than matte's ground, with warm accents, coral to amber to gold, and teal." },
  { name: "sunset-light", scheme: "light", base: "paper", title: "Sunset light", note: "Sunset's light: a faintly cool paper." },
  { name: "sunset", scheme: "dark", base: "night", title: "Sunset", note: "A ground between dusk and matte, with ember's coral, gold and teal and dusk's purple." },
] as const;

export type Theme = (typeof THEMES)[number];
export type ThemeName = Theme["name"];

/** The flavors of the dffy theme: each is a dark and a light theme that go together. The first
 * is the default, which dffy.dev's pages and the app's `dffy-dark` and `dffy-light` are. */
export const FLAVORS = [
  { name: "ember", dark: "ember", light: "ember-light" },
  { name: "dusk", dark: "dusk", light: "dawn" },
  { name: "matte", dark: "matte", light: "matte-light" },
  { name: "sunset", dark: "sunset", light: "sunset-light" },
] as const satisfies readonly { name: string; dark: ThemeName; light: ThemeName }[];

export type Flavor = (typeof FLAVORS)[number];
export type Scheme = "dark" | "light";

/** The default flavor's two themes. */
export const SHIPPED = FLAVORS[0];

/** The name the app gives a flavor's theme: the default's are `dffy-dark` and `dffy-light`. */
export const appTheme = (flavor: Flavor, scheme: Scheme) =>
  flavor === SHIPPED ? `dffy-${scheme}` : `dffy-${flavor.name}${scheme === "light" ? "-light" : ""}`;

export interface Token {
  name: string;
  group: string;
  value: string;
  modes: Partial<Record<ThemeName, string>>;
  description?: string;
}

export interface Group {
  name: string;
  description?: string;
  tokens: Token[];
}

export interface Tokens {
  groups: Map<string, Group>;
  byName: Map<string, Token>;
}

type Json = Record<string, unknown>;
const isObject = (x: unknown): x is Json => typeof x === "object" && x !== null && !Array.isArray(x);

export function parseTokens(files: Record<string, unknown>): Tokens {
  const groups = new Map<string, Group>();
  const byName = new Map<string, Token>();
  for (const [file, json] of Object.entries(files)) {
    if (!isObject(json)) throw new Error(`${file}: not an object`);
    for (const [groupName, raw] of Object.entries(json)) {
      if (!isObject(raw)) throw new Error(`${file}: group ${groupName} is not an object`);
      if (groups.has(groupName)) throw new Error(`${file}: group ${groupName} is defined twice`);
      const group: Group = { name: groupName, description: text(raw.$description), tokens: [] };
      for (const [name, entry] of Object.entries(raw)) {
        if (name.startsWith("$")) continue;
        if (!isObject(entry) || typeof entry.$value !== "string") {
          throw new Error(`${file}: ${groupName}.${name} has no $value`);
        }
        if (byName.has(name)) throw new Error(`${file}: token ${name} is defined twice`);
        const token: Token = {
          name,
          group: groupName,
          value: entry.$value,
          modes: modesOf(entry, `${file}: ${groupName}.${name}`),
          description: text(entry.$description),
        };
        group.tokens.push(token);
        byName.set(name, token);
      }
      groups.set(groupName, group);
    }
  }
  const tokens = { groups, byName };
  for (const token of byName.values()) {
    for (const theme of THEMES) {
      const value = resolved(tokens, token.name, theme.name);
      toHex(value); // throws on a value that is not a color
      if (!inGamut(value)) throw new Error(`${token.name} (${theme.name}): ${value} is outside sRGB`);
    }
  }
  return tokens;
}

function modesOf(entry: Json, where: string): Token["modes"] {
  const extensions = entry.$extensions;
  const mode = isObject(extensions) ? extensions.mode : undefined;
  if (mode === undefined) return {};
  if (!isObject(mode)) throw new Error(`${where}: mode is not an object`);
  const modes: Token["modes"] = {};
  for (const [name, value] of Object.entries(mode)) {
    const theme = THEMES.find((t) => t.name === name);
    if (!theme || theme.name === "paper" || typeof value !== "string") {
      throw new Error(`${where}: mode ${name} is not a theme other than paper, with a string value`);
    }
    modes[theme.name] = value;
  }
  return modes;
}

const text = (x: unknown) => (typeof x === "string" ? x : undefined);

export function loadTokens(dir: string): Tokens {
  const files: Record<string, unknown> = {};
  for (const file of readdirSync(dir).filter((f) => f.endsWith(".tokens.json")).sort()) {
    files[file] = JSON.parse(readFileSync(join(dir, file), "utf8"));
  }
  return parseTokens(files);
}

export function tokenNamed(tokens: Tokens, name: string): Token {
  const token = tokens.byName.get(name);
  if (!token) throw new Error(`no token named ${name}`);
  return token;
}

/** A token's value in a theme, with aliases followed: `#rrggbb` or `oklch(L C H)`. */
export function resolved(tokens: Tokens, name: string, themeName: ThemeName, seen: string[] = []): string {
  if (seen.includes(name)) throw new Error(`alias loop: ${[...seen, name].join(" -> ")}`);
  const token = tokenNamed(tokens, name);
  const theme = THEMES.find((t) => t.name === themeName);
  if (!theme) throw new Error(`no theme named ${themeName}`);
  // Its own value, else the nearest base's that has one, else the paper value.
  let value: string | undefined;
  for (let t: Theme | undefined = theme; t && value === undefined; t = THEMES.find((x) => x.name === t?.base)) {
    value = token.modes[t.name];
  }
  value ??= token.value;
  const alias = /^\{([a-z0-9-]+)\.([a-z0-9-]+)\}$/.exec(value);
  if (!alias) return value;
  const target = tokens.byName.get(alias[2] ?? "");
  if (!target || target.group !== alias[1]) throw new Error(`${name}: ${value} names no token`);
  return resolved(tokens, target.name, themeName, [...seen, name]);
}

export const hexOf = (tokens: Tokens, name: string, theme: ThemeName = "paper") =>
  toHex(resolved(tokens, name, theme));
