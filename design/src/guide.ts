// dist/index.html: the style guide. One self-contained file with inline CSS and SVG, no
// scripts, no web fonts and no requests. Colors come from the palette, never literals.

import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { SYNTAX } from "./app.ts";
import { contrast } from "./color.ts";
import { inlineLogo, logoColors } from "./logo.ts";
import { DIFFS, type Palette, type Step, THEME_KEYS, type ThemePalette } from "./palette.ts";
import { NAMED, spec } from "./theme.ts";
import { FLAVORS, type Flavor, hexOf, type Scheme, SHIPPED, THEMES, type Tokens } from "./tokens.ts";

const SECTIONS = [
  ["logo", "Logo"],
  ["brand", "Brand colors"],
  ["honey", "Honey scale"],
  ["ash", "Ash neutrals"],
  ["themes", "Themes"],
  ["diff", "Diff colors"],
  ["theme", "The dffy theme"],
  ["rules", "Rules"],
] as const;

// A dffy screen the site's capture recorded in the app's two themes. A theme's card draws the
// one of its scheme, on the background that theme is made for, to show how the theme sits
// around the real thing.
const CAPTURE = { file: "../../www/src/mocks/hero.json", rows: 22 } as const;

interface CaptureStyle { fg?: string; bg?: string; b?: 1 }
interface Capture { styles: CaptureStyle[]; light?: CaptureStyle[]; frames: { lines: [number, string][][] }[] }

function capture(tokens: Tokens, scheme: Scheme): string {
  const path = join(import.meta.dir, CAPTURE.file);
  if (!existsSync(path)) return "";
  const phone: Capture = JSON.parse(readFileSync(path, "utf8")).phone;
  const styles = scheme === "dark" ? phone.styles : phone.light;
  if (!styles) return "";
  const lines = (phone.frames[0]?.lines ?? []).slice(0, CAPTURE.rows).map((line) =>
    line
      .map(([style, text]) => {
        const s = styles[style] ?? {};
        const css = [s.fg && `color: ${s.fg}`, s.bg && `background: ${s.bg}`, s.b && "font-weight: 600"].filter(Boolean).join("; ");
        return css ? `<span style="${css}">${esc(text)}</span>` : esc(text);
      })
      .join("")
  );
  const [ground, ink] = [hexOf(tokens, "bg", SHIPPED[scheme]), hexOf(tokens, "text", SHIPPED[scheme])];
  return `<figure class="capture"><pre class="mono" style="background: ${ground}; color: ${ink}">${lines.join("\n")}</pre><figcaption class="mono dim">A real dffy screen, in its dffy-${scheme} theme.</figcaption></figure>`;
}

// A few lines of Rust, as the syntax keys theme.rs would color them.
const SAMPLE: (string | [text: string, key: string])[] = [
  ["// The rows a viewport of forty lines shows.", "comment"], "\n",
  ["#[must_use]", "attribute"], "\n",
  ["fn", "keyword"], " ", ["visible", "function"], ["(", "punctuation"], "rows", [":", "punctuation"], " ", ["&", "operator"],
  ["[", "punctuation"], ["Row", "type"], ["]", "punctuation"], [",", "punctuation"], " top", [":", "punctuation"], " ", ["usize", "type"],
  [")", "punctuation"], " ", ["->", "operator"], " ", ["&", "operator"], ["[", "punctuation"], ["Row", "type"], ["]", "punctuation"], " ", ["{", "punctuation"], "\n",
  "    ", ["let", "keyword"], " end ", ["=", "operator"], " ", ["(", "punctuation"], "top ", ["+", "operator"], " ", ["40", "number"], [")", "punctuation"],
  [".", "punctuation"], ["min", "function"], ["(", "punctuation"], "rows", [".", "punctuation"], ["len", "function"], ["()", "punctuation"], [")", "punctuation"], [";", "punctuation"], "\n",
  "    ", ["debug_assert!", "function"], ["(", "punctuation"], "top ", ["<=", "operator"], " end", [",", "punctuation"], " ", ['"top is past the end', "string"],
  ["\\n", "escape"], ['"', "string"], [")", "punctuation"], [";", "punctuation"], "\n",
  "    ", ["&", "operator"], ["self", "variable-builtin"], [".", "punctuation"], "rows", ["[", "punctuation"], "top", ["..", "operator"], "end", ["]", "punctuation"], "\n",
  ["}", "punctuation"],
];

/** A flavor's theme of a scheme: the sample in the app's syntax colors, each named color with
 * its contrast on the background, and the terminal's sixteen. */
function themeSpecCard(tokens: Tokens, palette: Palette, flavor: Flavor, scheme: Scheme): string {
  const t = palette.themes.find((x) => x.name === flavor[scheme]);
  if (!t) throw new Error(`the ${flavor[scheme]} theme is missing`);
  const { name, colors, ansi } = spec(tokens, flavor, scheme);
  const code = SAMPLE.map((part) => {
    if (typeof part === "string") return esc(part);
    const [, token, attribute] = SYNTAX.find(([key]) => key === part[1]) ?? [];
    const css = [token && `color: ${hexOf(tokens, token, t.name)}`, attribute && `font-style: ${attribute}`].filter(Boolean).join("; ");
    return css ? `<span style="${css}">${esc(part[0])}</span>` : esc(part[0]);
  }).join("");
  const swatches = NAMED.map(
    ([key, , use]) =>
      `<div class="stack"><div class="chip" style="background: ${colors[key]}" title="${esc(use)}"></div>` +
      `<span class="mono">${key}<br>${colors[key]} · ${contrast(colors[key], colors.background).toFixed(1)}</span></div>`
  ).join("");
  const sixteen = ansi.map((color, i) => `<div class="chip" style="background: ${color}" title="${i}: ${color}"></div>`).join("");
  return `<div class="theme" style="${vars(t.colors)}">
<div class="bar"><span>${name}</span><span class="tag mono">${t.name}</span></div>
<pre class="code mono">${code}</pre>
<div class="swatches">${swatches}</div>
<div class="ansi">${sixteen}</div>
</div>`;
}

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const vars = (colors: Record<string, string>) => Object.entries(colors).map(([k, v]) => `--${k}: ${v}`).join("; ");
const heading = (id: string, title: string, text: string) =>
  `<div class="heading"><h2 id="${id}"><a href="#${id}">${title}</a></h2><p>${text}</p></div>`;

/** A brand token's description without its leading name: "Honey: the accent." gives "The accent." */
function use(description = ""): string {
  const rest = description.slice(description.indexOf(": ") + 2);
  return rest.charAt(0).toUpperCase() + rest.slice(1);
}

function steps(scale: Step[], name: string): string {
  const cells = scale.map(
    (s) =>
      `<div class="step"><div class="chip" style="background: ${s.hex}"></div><strong class="mono">${name}-${s.step}</strong>` +
      `<span class="mono">${s.hex}</span><span class="mono small">${s.onPaper.toFixed(1)} / ${s.onNight.toFixed(1)}</span></div>`
  );
  return `<div class="steps">${cells.join("")}</div><p class="small">Under each step: its contrast on the paper page, then on the night page. Text needs 4.5.</p>`;
}

function themeCard(tokens: Tokens, t: ThemePalette, screen: string): string {
  const meta = THEMES.find((x) => x.name === t.name);
  const dark = t.scheme === "dark";
  const line = (d: (typeof DIFFS)[number], sign: string, code: string) =>
    `<div class="diffline mono" style="background: ${t.diff[d].bg}"><span class="sign" style="color: ${t.diff[d].text}">${sign}</span><span>${esc(code)}</span></div>`;
  const swatches = THEME_KEYS.map(
    (k) => `<div class="stack"><div class="chip" style="background: ${t.colors[k]}"></div><span class="mono">--${k}<br>${t.colors[k]}</span></div>`
  ).join("");
  return `<div class="theme" style="${vars(t.colors)}">
<div class="bar">${inlineLogo(logoColors(tokens, false), 28)}<span>${meta?.title}</span><span class="tag mono">${t.scheme} · data-theme="${t.name}"</span></div>
<p>${meta?.note}</p>
<div class="card">
<h3>Read the diff, then judge it</h3>
<p>Body text sits on the panel in the muted shade. <a href="#themes">A link is honey</a>, <span class="dim">and the dim shade is for what can wait.</span></p>
<div class="sunk">
<div class="diffline mono"><span class="sign dim"> </span><span>fn open(repo: &amp;Path) -&gt; Result&lt;Diff&gt; {</span></div>
${line("removed", "-", "    let rows = load_all(repo)?;")}
${line("added", "+", "    let rows = load_visible(repo, viewport)?;")}
${line("changed", "~", "    render(rows)")}
<div class="diffline mono"><span class="sign dim"> </span><span>}</span></div>
</div>
<div class="actions"><span class="btn">Install dffy</span><span class="btn ghost">Read the docs</span>${DIFFS.map((d) => `<span class="pill" style="background: ${t.diff[d].fill}; color: ${t.diff[d].onFill}">${d}</span>`).join("")}</div>
</div>
${screen}
<div class="swatches">${swatches}</div>
</div>`;
}

function diffTable(palette: Palette): string {
  const rows = palette.themes.flatMap((t) =>
    DIFFS.map((d) => {
      const c = t.diff[d];
      return `<div class="row" style="${vars(t.colors)}; background: var(--bg); color: var(--text); padding: 10px 14px; border-radius: 10px; box-shadow: inset 0 0 0 1px var(--line); align-items: center">
<span class="mono" style="width: 120px">${t.name} · ${d}</span>
<span class="mono" style="color: ${c.text}; width: 150px">${c.text} text ${c.textOnBg.toFixed(1)}</span>
<span class="pill" style="background: ${c.fill}; color: ${c.onFill}">${c.fill} ${c.labelOnFill.toFixed(1)}</span>
<span class="mono" style="background: ${c.bg}; color: ${c.text}; padding: 4px 10px; border-radius: 6px">${c.bg} tint ${c.textOnTint.toFixed(1)}</span>
</div>`;
    })
  );
  return `<div class="stack">${rows.join("\n")}</div>`;
}

export function renderGuide(tokens: Tokens, palette: Palette): string {
  const paper = palette.themes.find((t) => t.name === "paper");
  const night = palette.themes.find((t) => t.name === "night");
  if (!paper || !night) throw new Error("the paper and night themes are missing");
  const css = readFileSync(join(import.meta.dir, "guide.css"), "utf8");
  const [light, dark] = [logoColors(tokens, false), logoColors(tokens, true)];
  const sizes = (colors: typeof light) => [128, 64, 32, 16].map((s) => inlineLogo(colors, s)).join("");
  const ground = (t: ThemePalette, title: string) =>
    `<div class="ground" style="${vars(t.colors)}; background: var(--bg); color: var(--text)"><h3>${title}</h3>` +
    `<div class="row">${sizes(light)}</div><div class="row">${sizes(dark)}</div>` +
    `<p class="small" style="color: var(--muted)">Top: the logo. Bottom: logo-alt, the dark tile.</p></div>`;
  const brand = Object.entries(palette.brand)
    .map(
      ([name, c]) =>
        `<div class="stack"><div class="chip" style="background: ${c.hex}"></div><h3>${name[0]?.toUpperCase()}${name.slice(1)}</h3>` +
        `<span class="mono">${c.hex}<br>${c.oklch}</span><p class="small">${esc(use(tokens.byName.get(name)?.description))}</p></div>`
    )
    .join("");
  const screens = { light: capture(tokens, "light"), dark: capture(tokens, "dark") };
  const toc = SECTIONS.map(([id, title]) => `<li><a href="#${id}">${title}</a></li>`).join("");
  return `<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>dffy · Logo, palette and themes</title>
<style>${css}</style></head>
<body style="${vars(paper.colors)}">
<main>
<header>
<div class="brandline">${inlineLogo(light, 56)}<h1>Logo, palette and themes</h1></div>
<p>Everything here is generated from <code>design/tokens</code> and <code>design/src/logo.ts</code>. Change those and run <code>task design:build</code>; never edit an output by hand.</p>
<nav class="toc" aria-label="Sections"><ol>${toc}</ol></nav>
</header>

<section>${heading("logo", "Logo", "A honey badger: a pale mantle over a dark coat, with one clean line between them. Flat shapes, two tones and one accent. The tile travels with it, so it reads on a dark page and on a light one.")}
<div class="grid two">${ground(paper, "On paper")}${ground(night, "On night")}</div>
</section>

<section>${heading("brand", "Brand colors", "The five colors of the logo. Honey is the only accent; the other four are the warm neutrals everything else is built from.")}
<div class="grid five">${brand}</div>
</section>

<section>${heading("honey", "Honey scale", "The accent from tint to shade. 400 is the brand honey. 300 and lighter are for dark surfaces, 700 and darker for text on light ones.")}
${steps(palette.honey, "honey")}
</section>

<section>${heading("ash", "Ash neutrals", "Warm grays, on the logo's hue. 100 is paper, 300 bone, 900 char and 950 night.")}
${steps(palette.ash, "ash")}
</section>

<section>${heading("themes", "Themes", `The dffy theme has ${FLAVORS.length} flavors, each a dark and a light theme: ${FLAVORS.map((f) => f.name).join(", ")}. The default is ${SHIPPED.name}: dffy.dev's pages, light and then dark from the toggle, and the app's dffy-light and dffy-dark. Chalk and graphite are paper and night on neutral grays, and sand and char are the logo's own tile and coat as a page. Every text color passes 4.5:1 on the page and on a panel, or the build fails.`)}
<div class="grid two">${palette.themes.map((t) => themeCard(tokens, t, screens[t.scheme])).join("\n")}</div>
</section>

<section>${heading("diff", "Diff colors", "Added, removed and changed say what a diff means. They are not brand colors and the logo never uses them. Each has a text shade, a fill with a dark label, and a tint for a whole line; the number is its contrast.")}
${diffTable(palette)}
</section>

<section>${heading("theme", "The dffy theme", "The palette as another tool takes it: fourteen named colors and the terminal's sixteen, for the dark and the light theme of each flavor. The app's dffy themes, the site and the ports in design/ports are this palette. A flavor's accents are light on its dark ground and their deep shades on its light one. The number is the contrast on the background: text needs 4.5.")}
<div class="grid two">${FLAVORS.map((flavor) => themeSpecCard(tokens, palette, flavor, "dark") + themeSpecCard(tokens, palette, flavor, "light")).join("\n")}</div>
<dl class="uses">${NAMED.map(([key, , use]) => `<dt class="mono">${key}</dt><dd>${esc(use)}</dd>`).join("")}</dl>
</section>

<section>${heading("rules", "Rules", "What keeps the brand one thing.")}
<ul class="rules">
<li><strong>One accent.</strong> Honey is the only brand color. A second accent goes through the tokens first.</li>
<li><strong>Honey is not body text on light.</strong> On a light surface use <code>--link</code> (honey-700) for text and keep honey for fills and marks.</li>
<li><strong>Green, red and blue mean added, removed and changed.</strong> Nothing else on a page uses them, and a sign or a word always goes with the color.</li>
<li><strong>The logo is flat.</strong> No gradient, shadow or outline, and no color outside the five brand colors.</li>
<li><strong>The logo keeps its tile.</strong> A charcoal animal has no edge on a dark page without it. On a dark tile, use logo-alt.</li>
<li><strong>Surfaces step by lightness.</strong> bg-sunk, bg, panel, bg-raised, in that order, with a line between two that touch.</li>
</ul>
</section>
</main>
</body></html>
`;
}
