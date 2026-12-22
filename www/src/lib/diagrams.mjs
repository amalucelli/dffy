// Puts the SVG that scripts/diagrams.ts rendered for each ```mermaid fence in
// the fence's place, so pages draw their diagrams without Mermaid's script.
// A fence with no SVG yet stays a code block, with a warning, until
// task diagrams renders it; task lint fails on it.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

// What Mermaid is given to draw with (scripts/diagrams.ts), and the theme's name
// each color becomes in the page. Mermaid computes shades from its colors, so it
// takes only literal ones; these stand in, and never reach the page.
export const inks = {
  '#22212b': '--bg',
  // Mermaid's own half of the background, around an edge's label.
  'rgba(34, 33, 43, 0.5)': '--bg',
  '#262532': '--panel',
  '#2c2b38': '--bg-raised',
  '#3b3948': '--line',
  '#5b5873': '--line-strong',
  // Shades Mermaid picks itself, for the far end of a node's border and its shadow.
  'hsl(244.6153846154, 0%, 27.0588235294%)': '--line-strong',
  'rgba(185,185,185,1)': '--line',
  '#8d8aa3': '--dim',
  '#c4aaf4': '--muted',
  '#f8f8f2': '--text',
};

export const diagramId = (source) => createHash('sha1').update(source.trim()).digest('hex').slice(0, 12);

export const fences = (markdown) => [...markdown.matchAll(/^```mermaid[^\n]*\n([\s\S]*?)^```/gm)].map((m) => m[1]);

export function mermaidDiagrams() {
  return {
    name: 'mermaid-diagrams',
    code(node, ctx) {
      if (node.lang !== 'mermaid') return;
      const id = diagramId(node.value);
      let svg;
      try {
        svg = readFileSync(resolve(process.cwd(), 'src/diagrams', `${id}.svg`), 'utf8');
      } catch {
        console.warn(`[diagrams] no src/diagrams/${id}.svg for a mermaid fence; run task diagrams in www/`);
        return;
      }
      for (const [ink, name] of Object.entries(inks)) svg = svg.replaceAll(ink, `var(${name})`);
      ctx.replaceNode(node, { type: 'html', value: `<figure class="diagram opposite">${svg}</figure>` });
    },
  };
}
