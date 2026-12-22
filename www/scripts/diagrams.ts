// Renders every ```mermaid fence in docs/*.md to an SVG in src/diagrams,
// named by a hash of its source, which lib/diagrams.mjs puts in the page in
// the fence's place. Rendering needs a browser, so it runs here and the SVGs
// are committed: the site's build, on Cloudflare, only reads them.
//
// bun scripts/diagrams.ts          render what's missing, remove what's unused
// bun scripts/diagrams.ts --check  fail when an SVG is missing or unused
//
// Needs Chrome, found at CHROME or the macOS install path.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { diagramId, fences } from '../src/lib/diagrams.mjs';

const site = new URL('..', import.meta.url).pathname;
const out = join(site, 'src/diagrams');
const docs = join(site, '../docs');
const check = process.argv.includes('--check');

const wanted = new Map<string, string>();
for (const name of readdirSync(docs).filter((f) => f.endsWith('.md'))) {
  for (const source of fences(readFileSync(join(docs, name), 'utf8'))) wanted.set(diagramId(source), source);
}
mkdirSync(out, { recursive: true });
const have = new Set(readdirSync(out).filter((f) => f.endsWith('.svg')).map((f) => f.slice(0, -4)));
const missing = [...wanted.keys()].filter((id) => !have.has(id));
const unused = [...have].filter((id) => !wanted.has(id));

if (check) {
  for (const id of missing) console.log(`missing  src/diagrams/${id}.svg`);
  for (const id of unused) console.log(`unused   src/diagrams/${id}.svg`);
  if (missing.length || unused.length) {
    console.log('run task diagrams in www/');
    process.exit(1);
  }
  process.exit(0);
}

// Colors from `inks` in lib/diagrams.mjs, which the page replaces with the
// theme's. One that isn't there would stay as it is in both schemes.
const config = {
  theme: 'base',
  themeVariables: {
    darkMode: true,
    background: '#22212b',
    fontFamily: 'Inter, system-ui, sans-serif',
    fontSize: '15px',
    primaryColor: '#2c2b38',
    primaryBorderColor: '#5b5873',
    primaryTextColor: '#f8f8f2',
    secondaryColor: '#262532',
    tertiaryColor: '#262532',
    lineColor: '#8d8aa3',
    textColor: '#f8f8f2',
    clusterBkg: '#262532',
    clusterBorder: '#3b3948',
    edgeLabelBackground: '#22212b',
    titleColor: '#c4aaf4',
  },
  flowchart: { curve: 'basis', padding: 14 },
};
const chrome = process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
if (missing.length && !existsSync(chrome)) throw new Error(`no Chrome at ${chrome}; set CHROME`);

const work = join(tmpdir(), `dffy-diagrams-${process.pid}`);
mkdirSync(work, { recursive: true });
writeFileSync(join(work, 'config.json'), JSON.stringify(config));
writeFileSync(join(work, 'puppeteer.json'), JSON.stringify({ executablePath: chrome, headless: 'new' }));
const failed: string[] = [];
try {
  for (const id of missing) {
    writeFileSync(join(work, `${id}.mmd`), wanted.get(id)!);
    const run = spawnSync(
      'bunx',
      ['-p', '@mermaid-js/mermaid-cli@12.2.0', 'mmdc', '-q', '-i', join(work, `${id}.mmd`), '-o', join(out, `${id}.svg`),
        '-c', join(work, 'config.json'), '-p', join(work, 'puppeteer.json'), '-b', 'transparent', '-I', `m-${id}`],
      { env: { ...process.env, PUPPETEER_SKIP_DOWNLOAD: '1' } },
    );
    if (run.status === 0) {
      console.log(`rendered src/diagrams/${id}.svg`);
      continue;
    }
    // Mermaid's own message is the first line of its output; the rest is a stack.
    const why = run.stderr.toString().split('\n').slice(0, 4).join('\n');
    failed.push(`diagram ${id}, starting "${wanted.get(id)!.split('\n')[0]}":\n${why}`);
  }
  for (const id of unused) {
    rmSync(join(out, `${id}.svg`));
    console.log(`removed  src/diagrams/${id}.svg`);
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
if (failed.length) {
  console.log(`\n${failed.join('\n\n')}`);
  process.exit(1);
}
