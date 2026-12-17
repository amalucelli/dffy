import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

// Astro runs from site/, and bundles these modules elsewhere, so paths into the
// repository start at the working directory rather than at import.meta.url.
export const repoPath = (path: string) => resolve(process.cwd(), '..', path);

export const readRepo = (path: string) => readFileSync(repoPath(path), 'utf8');
