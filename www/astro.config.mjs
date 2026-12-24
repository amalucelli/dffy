import { defineConfig } from 'astro/config';
import mdx from '@astrojs/mdx';
import { satteri } from '@astrojs/markdown-satteri';
import sitemap from '@astrojs/sitemap';
import { mermaidDiagrams } from './src/lib/diagrams.mjs';
import { docLinks } from './src/lib/doc-links.mjs';
import { referenceTables } from './src/lib/reference-tables.mjs';
import dark from './src/lib/code-theme-dark.json' with { type: 'json' };
import light from './src/lib/code-theme-light.json' with { type: 'json' };

export default defineConfig({
  site: 'https://dffy.dev',
  // Pages are small, so inlining their CSS beats a render-blocking request.
  build: { inlineStylesheets: 'always' },
  // The default drops a line break next to a tag, and with it the space between a word and a key.
  compressHTML: true,
  prefetch: { prefetchAll: true, defaultStrategy: 'hover' },
  devToolbar: { enabled: false },
  integrations: [mdx(), sitemap()],
  markdown: {
    processor: satteri({ mdastPlugins: [docLinks, mermaidDiagrams], hastPlugins: [referenceTables] }),
    // Colors as variables only; styles/global.css picks the scheme's.
    shikiConfig: { themes: { light, dark }, defaultColor: false, wrap: false },
  },
});
