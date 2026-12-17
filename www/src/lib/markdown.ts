import { siteLink } from './doc-links.mjs';

const site = 'https://dffy.dev';

// A Markdown source with its relative links pointed at the site's Markdown
// twins, for agents that read /docs/<page>.md and follow its links.
// A guide's MDX as plain Markdown: its imports and mock components are
// for the page, and its keys are written as `<kbd>` for the page's styling.
export function guideMarkdown(title: string, lede: string, body: string): string {
  const text = body
    .replace(/^import .*$/gm, '')
    .replace(/^<Terminal [^>]*\/>$/gm, '')
    .replace(/<kbd>(.*?)<\/kbd>/g, '`$1`')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
  return twin(`# ${title}\n\n${lede}\n\n${text}\n`, '');
}

export function twin(markdown: string, dir: string): string {
  return markdown.replace(/\]\(([^)\s]+)\)/g, (_, url: string) => {
    const link = siteLink(url, dir);
    const page = link.match(/^\/(docs|guides)\/([a-z0-9-]+)\/(#.*)?$/);
    if (page) return `](${site}/${page[1]}/${page[2]}.md${page[3] ?? ''})`;
    if (link.startsWith('/')) return `](${site}${link})`;
    return `](${link})`;
  });
}
