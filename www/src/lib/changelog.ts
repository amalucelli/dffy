import { readRepo } from './repo';

export interface Release {
  version: string;
  date: string;
  body: string;
}

// The released versions of CHANGELOG.md, newest first. Unreleased is left out,
// so the site never describes what hasn't shipped.
export function releases(): Release[] {
  const text = readRepo('CHANGELOG.md');
  const out: Release[] = [];
  for (const section of text.split(/^## /m).slice(1)) {
    const [heading, ...rest] = section.split('\n');
    const m = heading.match(/^(\d+\.\d+\.\d+\S*) \((\d{4}-\d{2}-\d{2})\)/);
    if (m) out.push({ version: m[1], date: m[2], body: rest.join('\n').trim() });
  }
  return out;
}

export const latest = releases()[0];
