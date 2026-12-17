// Points the relative links in docs/*.md and CHANGELOG.md at the site's routes,
// and anything the site doesn't publish at GitHub, so a link written for the
// repository works on both.

const repo = 'https://github.com/amalucelli/dffy/blob/main/';

// The docs that aren't pages on the site: the index is the sidebar.
export const unpublished = new Set(['README']);

// `dir` is the linking file's folder in the repository: `docs` or `` for the root.
export function siteLink(url, dir) {
  if (/^[a-z][a-z0-9+.-]*:|^\/|^#/i.test(url)) return url;
  const [path, hash = ''] = url.split(/(?=#)/);
  const parts = dir ? dir.split('/') : [];
  for (const part of path.split('/')) {
    if (part === '..') parts.pop();
    else if (part !== '.' && part !== '') parts.push(part);
  }
  const file = parts.join('/');
  if (file === 'CHANGELOG.md') return `/changelog/${hash}`;
  const doc = file.match(/^docs\/([a-z0-9-]+)\.md$/i);
  if (doc && !unpublished.has(doc[1])) return `/docs/${doc[1]}/${hash}`;
  return repo + file + hash;
}

// A Sätteri plugin. Markdown rendered without a file, the changelog's, links
// from the repository's root.
export function docLinks({ fileURL }) {
  const dir = /\/docs\/[^/]+$/.test(fileURL?.pathname ?? '') ? 'docs' : '';
  return {
    name: 'doc-links',
    link(node, ctx) {
      const url = siteLink(node.url, dir);
      if (url !== node.url) ctx.setProperty(node, 'url', url);
    },
    definition(node, ctx) {
      const url = siteLink(node.url, dir);
      if (url !== node.url) ctx.setProperty(node, 'url', url);
    },
  };
}
