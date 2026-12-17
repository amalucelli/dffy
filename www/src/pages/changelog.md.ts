import type { APIRoute } from 'astro';
import { releases } from '../lib/changelog';
import { twin } from '../lib/markdown';

export const GET: APIRoute = () =>
  new Response(
    twin(
      `# Changelog\n\n${releases()
        .map((r) => `## ${r.version} (${r.date})\n\n${r.body}`)
        .join('\n\n')}\n`,
      '',
    ),
    { headers: { 'Content-Type': 'text/markdown; charset=utf-8' } },
  );
