import { readRepo } from './repo';

// A doc missing from these groups still builds, under "More", so a new doc
// shows up before anyone files it.
export const groups: { title: string; glyph: string; docs: string[] }[] = [
  { title: 'Start here', glyph: '$_', docs: ['install', 'usage', 'troubleshooting'] },
  { title: 'The viewer', glyph: '▌▐', docs: ['viewer', 'keys', 'config', 'themes'] },
  { title: 'Git', glyph: '±', docs: ['git', 'watch'] },
  { title: 'Reviewing', glyph: '¶', docs: ['walkthrough', 'findings', 'comments', 'review-github', 'asked', 'plugins', 'plugin-protocols'] },
  { title: 'Agents and scripts', glyph: '{}', docs: ['agents', 'mcp', 'json', 'control', 'navigate'] },
  { title: 'Project', glyph: 'ms', docs: ['benchmarks'] },
  { title: 'Contributing', glyph: '◇→', docs: ['architecture', 'design'] },
];

// One line per doc for the docs index. docs/README.md's summaries list
// everything a page covers, which reads as a wall on an index.
export const blurbs: Record<string, string> = {
  install: 'Homebrew, the install script or mise, and building from source.',
  usage: 'What to compare, every flag and subcommand, and exit codes.',
  troubleshooting: 'dffy doctor, colors, the mouse, copying and watch mode.',
  viewer: 'The overview, panels, search, selection and comments.',
  keys: 'Every action with its default keys, and how to rebind them.',
  config: 'Every setting with its default, and the ones the viewer remembers.',
  themes: 'The built-in themes, and writing your own.',
  git: "git's pager, add -p and difftool, staging, checkpoints and conflicts.",
  watch: 'Repaint as you edit, and the dffyd broker behind it.',
  walkthrough: 'A change in plain words, in parts to read in order.',
  findings: 'Problems a review found, and how any review puts its own in dffy.',
  comments: 'The comments file, its threads, and writing to it from scripts.',
  'review-github': 'Open GitHub pull requests, review them and post.',
  asked: 'The prompts dffy keeps to show beside a change.',
  plugins: 'Renderers, review and agent plugins, and picking the ones dffy uses.',
  'plugin-protocols': 'The protocols, for writing a plugin of your own.',
  agents: 'The skill, the Claude Code plugin, and what an agent may do.',
  mcp: 'dffy mcp: the tools an agent reads changes and threads with.',
  json: '--json: the diff as versioned JSON Lines.',
  control: 'dffy ctl: drive a running viewer from a script.',
  navigate: 'The helper process behind go to definition.',
  benchmarks: 'dffy timed against other diff tools on the Linux kernel.',
  architecture: 'The crates and modules, the processes at run time, and how data flows.',
  design: 'The rules a change follows, and step-by-step guides to extending dffy.',
};

// Docs of features that their page or the changelog calls experimental.
export const experimental = new Set(['walkthrough', 'findings', 'comments', 'review-github', 'plugins', 'plugin-protocols']);

// What each doc covers, from docs/README.md's list, for the docs index and
// the pages' descriptions.
export const summaries: Record<string, string> = Object.fromEntries(
  [
    ...readRepo('docs/README.md').matchAll(
      /^- \[([a-z0-9-]+)\.md\]\([^)]*\): (.+)$/gm,
    ),
  ].map((m) => [m[1], m[2].replace(/\[([^\]]+)\]\([^)]*\)/g, '$1').replace(/`/g, '')]),
);

export function grouped(ids: string[]) {
  const known = new Set(groups.flatMap((g) => g.docs));
  const present = new Set(ids);
  const out = groups.map((g) => ({ ...g, docs: g.docs.filter((d) => present.has(d)) }));
  const rest = ids.filter((id) => !known.has(id)).sort();
  if (rest.length) out.push({ title: 'More', glyph: '…', docs: rest });
  return out.filter((g) => g.docs.length);
}
