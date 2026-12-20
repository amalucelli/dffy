import type { APIRoute } from 'astro';
import home from '../home.md?raw';
import { twin } from '../lib/markdown';

// The home page for agents. The page itself is written for people; the setup
// commands and what an agent runs are here instead.
export const GET: APIRoute = () =>
  new Response(twin(home, ''), { headers: { 'Content-Type': 'text/markdown; charset=utf-8' } });
