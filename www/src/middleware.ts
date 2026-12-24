// Sets the name dffy in the mono font wherever a page's text says it. The text
// comes from the docs, the changelog, front matter and components, so it's done
// on the finished page: the sources stay plain, and so do the Markdown twins.
import { defineMiddleware } from 'astro:middleware';

// A comment, a script or a style whole, since a < in one opens no tag, or a tag,
// with any > inside its quoted attributes.
const tag = /(<!--[\s\S]*?-->|<script[\s\S]*?<\/script>|<style[\s\S]*?<\/style>|<(?:[^>"']|"[^"]*"|'[^']*')*>)/;

// Text that is mono already, isn't the page's prose, or can't hold markup.
const skipped = new Set(['code', 'kbd', 'pre', 'svg', 'textarea', 'title']);
const skippedClass = /\sclass="(?:[^"]* )?(?:opposite|brand|foot-brand|bar)[ "]/;

// The name alone or with the subcommands and flags that plain strings write
// after it, but not as part of a longer one: dffy-agent, dffy.dev, a path.
const name = /(?<![\w./@-])dffy(?: (?:agents setup|ctl|doctor|mcp|pr|--[a-z-]+)\b)?(?![\w/-]|\.\w)/g;

export function markName(html: string): string {
  // The element being skipped, and how many of its kind are open inside it.
  let inside = '';
  let depth = 0;
  return html
    .split(tag)
    .map((part, i) => {
      if (i % 2 === 0) return inside ? part : part.replace(name, '<span class="dffy">$&</span>');
      const [, close, element = ''] = part.match(/^<(\/?)([a-z][a-z0-9-]*)/i) ?? [];
      if (inside) {
        if (element === inside) depth += close ? -1 : 1;
        if (depth === 0) inside = '';
      } else if (!close && (skipped.has(element) || skippedClass.test(part))) {
        inside = element;
        depth = 1;
      }
      return part;
    })
    .join('');
}

export const onRequest = defineMiddleware(async (_, next) => {
  const response = await next();
  if (!response.headers.get('content-type')?.startsWith('text/html')) return response;
  return new Response(markName(await response.text()), response);
});
