import { defineCollection } from 'astro:content';
import { glob } from 'astro/loaders';
import { z } from 'astro/zod';
import { releases } from './lib/changelog';
import { repoPath } from './lib/repo';

// The repository's docs, as written for GitHub. The index stays off the site:
// the docs page and the sidebar list the docs instead.
const docs = defineCollection({
  loader: glob({ pattern: ['*.md', '!README.md'], base: '../docs' }),
});

const guides = defineCollection({
  loader: glob({ pattern: '*.mdx', base: './src/guides' }),
  schema: z.object({
    title: z.string(),
    lede: z.string(),
    order: z.number(),
    // The vendor mark the guide is about, a key of lib/vendors.ts.
    icon: z.enum(['claude', 'codex', 'github', 'rex']),
  }),
});

const changelog = defineCollection({
  loader: {
    name: 'changelog',
    load: async ({ store, renderMarkdown, watcher }) => {
      store.clear();
      for (const release of releases()) {
        store.set({
          id: release.version,
          data: { version: release.version, date: release.date },
          body: release.body,
          rendered: await renderMarkdown(release.body),
        });
      }
      watcher?.add(repoPath('CHANGELOG.md'));
    },
  },
  schema: z.object({ version: z.string(), date: z.string() }),
});

export const collections = { docs, guides, changelog };
