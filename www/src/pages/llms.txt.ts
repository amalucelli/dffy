import type { APIRoute } from 'astro';
import { twin } from '../lib/markdown';
import { readRepo } from '../lib/repo';

// The repository's llms.txt, with its links pointed at the site's Markdown twins.
export const GET: APIRoute = () =>
  new Response(twin(readRepo('llms.txt'), ''), { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
