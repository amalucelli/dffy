import type { APIRoute } from 'astro';
import { scenes } from '../../lib/mock';

export function getStaticPaths() {
  return Object.keys(scenes).map((scene) => ({ params: { scene } }));
}

export const GET: APIRoute = ({ params }) =>
  new Response(JSON.stringify(scenes[params.scene!]), { headers: { 'Content-Type': 'application/json' } });
