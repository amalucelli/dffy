// Fails when a built page goes over the size budget, counted gzipped (what
// Cloudflare sends at worst; brotli is smaller):
//   - first load: the HTML, its fonts, scripts and eager images;
//   - script: the JavaScript it loads;
//   - mocks: the frames its mocks fetch as they scroll into view.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { gzipSync } from 'node:zlib';

const dist = new URL('../dist/', import.meta.url).pathname;
const budget = { first: 155_000, script: 15_000, mocks: 200_000 };

const gz = (path: string) => gzipSync(readFileSync(path), { level: 9 }).length;
const pages = (dir: string): string[] =>
  readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? pages(path) : name.endsWith('.html') ? [path] : [];
  });

let failed = false;
const kb = (n: number) => `${(n / 1000).toFixed(1)}KB`;

for (const page of pages(dist)) {
  const html = readFileSync(page, 'utf8');
  const local = (re: RegExp) =>
    [...new Set([...html.matchAll(re)].map((m) => m[1]))].filter((u) => u.startsWith('/')).map((u) => join(dist, u));
  const fonts = local(/<link rel="preload" href="([^"]+)" as="font"/g);
  const scripts = local(/<script type="module" src="([^"]+)"/g);
  const images = [...html.matchAll(/<img [^>]*>/g)]
    .map((m) => m[0])
    .filter((tag) => !tag.includes('loading="lazy"'))
    .map((tag) => tag.match(/src="([^"]+)"/)?.[1] ?? '')
    .filter((u) => u.startsWith('/'))
    .map((u) => join(dist, u));
  const mocks = [...new Set([...html.matchAll(/data-scene="([^"]+)"/g)].map((m) => m[1]))].map((s) =>
    join(dist, 'mocks', `${s}.json`),
  );

  // Astro inlines small scripts, so those count as their gzipped text.
  const inline = [...html.matchAll(/<script(?![^>]*\bsrc=)[^>]*>([\s\S]*?)<\/script>/g)]
    .filter((m) => m[1].trim())
    .reduce((n, m) => n + gzipSync(m[1], { level: 9 }).length, 0);
  const script = scripts.reduce((n, p) => n + gz(p), 0) + inline;
  const first = gzipSync(html, { level: 9 }).length + [...fonts, ...images].reduce((n, p) => n + statSync(p).size, 0) + script;
  const lazy = mocks.reduce((n, p) => n + gz(p), 0);
  const over = [
    first > budget.first && `first load ${kb(first)} > ${kb(budget.first)}`,
    script > budget.script && `script ${kb(script)} > ${kb(budget.script)}`,
    lazy > budget.mocks && `mocks ${kb(lazy)} > ${kb(budget.mocks)}`,
  ].filter(Boolean);
  const name = '/' + relative(dist, page).replace(/index\.html$/, '');
  console.log(`${over.length ? 'over' : 'ok  '}  ${name.padEnd(28)} first ${kb(first).padStart(8)}  script ${kb(script).padStart(7)}  mocks ${kb(lazy).padStart(8)}`);
  if (over.length) {
    failed = true;
    for (const line of over) console.log(`      ${line}`);
  }
}

if (failed) process.exit(1);
