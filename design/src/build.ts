// Writes every file generated from design/tokens and design/src/logo.ts.
//
//   bun design/src/build.ts [logo|guide|all]   write the logo files, the style guide, or both
//   bun design/src/build.ts --check            exit 1 if a committed SVG differs from what the
//                                              sources produce, or a color fails the contrast gate
//
// --check compares against the files on disk, not git, so a correct uncommitted change passes.
// The PNGs are rendered with rsvg-convert, whose output varies by version, so --check leaves
// them out.

import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { renderAppThemes } from "./app.ts";
import { renderCodeTheme } from "./code.ts";
import { renderSiteCss, renderTokensCss } from "./css.ts";
import { renderGuide } from "./guide.ts";
import { logoColors, renderIcon, renderLogo, renderTouch } from "./logo.ts";
import { buildPalette, contrastFailures, renderPaletteJson } from "./palette.ts";
import { renderGhostty, renderTerminal } from "./theme.ts";
import { appTheme, FLAVORS, loadTokens, type Tokens } from "./tokens.ts";

const ROOT = join(import.meta.dir, "../..");
const DIST = join(ROOT, "design/dist");

/** Committed text outputs, by path from the repo root. */
function committedOutputs(tokens: Tokens): Record<string, string> {
  const light = logoColors(tokens);
  const logo = renderLogo(light, "The honey badger: facing left, a pale mantle over a dark coat, on a tile.");
  return {
    "assets/logo.svg": logo,
    "assets/logo-alt.svg": renderLogo(logoColors(tokens, true), "The same honey badger on a dark tile."),
    "www/public/favicon.svg": logo,
    "www/public/icon.svg": renderIcon(light),
    "www/src/styles/tokens.css": renderSiteCss(tokens),
    "www/src/lib/code-theme-light.json": renderCodeTheme(tokens, "light"),
    "www/src/lib/code-theme-dark.json": renderCodeTheme(tokens, "dark"),
    "crates/dffy/src/theme/dffy.rs": renderAppThemes(tokens),
    "www/capture/terminal.json": renderTerminal(tokens),
    ...Object.fromEntries(
      FLAVORS.flatMap((flavor) =>
        (["dark", "light"] as const).map((scheme) => [
          `design/ports/ghostty/${appTheme(flavor, scheme)}`,
          renderGhostty(tokens, flavor, scheme),
        ])
      )
    ),
  };
}

/** PNGs, by path from the repo root: the SVG each is drawn from, its size and a ground if opaque. */
function pngs(tokens: Tokens, svgs: Record<string, string>) {
  const light = logoColors(tokens);
  return [
    { path: "assets/logo.png", svg: svgs["assets/logo.svg"], size: 1024 },
    { path: "assets/logo-alt.png", svg: svgs["assets/logo-alt.svg"], size: 1024 },
    { path: "www/public/apple-touch-icon.png", svg: renderTouch(light), size: 180, ground: light.tile },
  ];
}

function writePngs(tokens: Tokens, svgs: Record<string, string>): boolean {
  const work = mkdtempSync(join(tmpdir(), "dffy-design-"));
  try {
    for (const png of pngs(tokens, svgs)) {
      const source = join(work, "in.svg");
      writeFileSync(source, png.svg ?? "");
      const args = ["-w", String(png.size), "-h", String(png.size), ...(png.ground ? ["-b", png.ground] : []), source, "-o", join(ROOT, png.path)];
      const run = spawnSync("rsvg-convert", args, { stdio: ["ignore", "inherit", "inherit"] });
      if (run.error || run.status !== 0) {
        console.error(`rsvg-convert failed for ${png.path}: is librsvg installed?`);
        return false;
      }
    }
    return true;
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function staleOutputs(outputs: Record<string, string>): string[] {
  return Object.entries(outputs)
    .filter(([path, content]) => {
      try {
        return readFileSync(join(ROOT, path), "utf8") !== content;
      } catch (e) {
        if (e instanceof Error && "code" in e && e.code === "ENOENT") return true;
        throw e;
      }
    })
    .map(([path]) => path);
}

function main(args: string[]): number {
  const check = args.includes("--check");
  const [target = "all", ...rest] = args.filter((a) => a !== "--check");
  if (!["logo", "guide", "all"].includes(target) || rest.length > 0 || (check && target !== "all")) {
    console.error("usage: bun design/src/build.ts [logo|guide|all] | --check");
    return 2;
  }

  let tokens: Tokens;
  try {
    tokens = loadTokens(join(ROOT, "design/tokens"));
  } catch (e) {
    console.error(e instanceof Error ? e.message : e);
    return 1;
  }
  const palette = buildPalette(tokens);
  const failures = contrastFailures(palette);
  if (failures.length > 0) {
    console.error("Contrast gate:");
    for (const failure of failures) console.error(`  ${failure}`);
    return 1;
  }
  const outputs = committedOutputs(tokens);

  if (check) {
    const stale = staleOutputs(outputs);
    if (stale.length > 0) {
      console.error("Stale against design/ (run `task design:build` and commit):");
      for (const path of stale) console.error(`  ${path}`);
      return 1;
    }
    console.log("design: generated files are up to date");
    return 0;
  }

  if (target !== "guide") {
    for (const [path, content] of Object.entries(outputs)) {
      mkdirSync(dirname(join(ROOT, path)), { recursive: true });
      writeFileSync(join(ROOT, path), content);
    }
    if (!writePngs(tokens, outputs)) return 1;
    console.log(`Wrote ${[...Object.keys(outputs), ...pngs(tokens, outputs).map((p) => p.path)].join(", ")}`);
  }
  if (target !== "logo") {
    mkdirSync(DIST, { recursive: true });
    writeFileSync(join(DIST, "index.html"), renderGuide(tokens, palette));
    writeFileSync(join(DIST, "palette.json"), renderPaletteJson(palette));
    writeFileSync(join(DIST, "tokens.css"), renderTokensCss(tokens));
    console.log("Wrote design/dist/index.html, design/dist/palette.json, design/dist/tokens.css");
  }
  return 0;
}

process.exit(main(process.argv.slice(2)));
