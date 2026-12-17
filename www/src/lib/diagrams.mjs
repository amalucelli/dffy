// Puts the SVG that scripts/diagrams.ts rendered for each ```mermaid fence in
// the fence's place, so pages draw their diagrams without Mermaid's script.
// A fence with no SVG yet stays a code block, with a warning, until
// task diagrams renders it; task lint fails on it.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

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
      ctx.replaceNode(node, { type: 'html', value: `<figure class="diagram">${svg}</figure>` });
    },
  };
}
