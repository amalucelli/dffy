import type { APIRoute } from 'astro';
import { getCollection } from 'astro:content';
import { twin } from '../../lib/markdown';

export async function getStaticPaths() {
  const docs = await getCollection('docs');
  return docs.map((doc) => ({ params: { slug: doc.id }, props: { body: doc.body ?? '' } }));
}

export const GET: APIRoute = ({ props }) =>
  new Response(twin(props.body, 'docs'), { headers: { 'Content-Type': 'text/markdown; charset=utf-8' } });
