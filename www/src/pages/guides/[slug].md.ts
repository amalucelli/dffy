import type { APIRoute } from 'astro';
import { getCollection } from 'astro:content';
import { guideMarkdown } from '../../lib/markdown';

export async function getStaticPaths() {
  const guides = await getCollection('guides');
  return guides.map((guide) => ({ params: { slug: guide.id }, props: { guide } }));
}

export const GET: APIRoute = ({ props }) =>
  new Response(guideMarkdown(props.guide.data.title, props.guide.data.lede, props.guide.body ?? ''), {
    headers: { 'Content-Type': 'text/markdown; charset=utf-8' },
  });
