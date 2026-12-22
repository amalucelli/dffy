// The captured dffy screens capture/ writes to src/mocks, and their HTML.
// The player script (scripts/player.ts) builds frames with the same markup, so
// the server-rendered first frame and the fetched rest look the same.

export interface Style {
  fg?: string;
  bg?: string;
  b?: 1;
  d?: 1;
  i?: 1;
  u?: 1;
}

import type { Run } from './cells';

export interface Frame {
  key: string | null;
  caption: string;
  lines: Run[][];
}

export interface Variant {
  cols: number;
  rows: number;
  // The screen in dffy-dark, and with the same indexes in dffy-light. A style
  // without a color has the terminal's own.
  styles: Style[];
  light?: Style[];
  frames: Frame[];
}

export interface Scene {
  scene: string;
  wide: Variant;
  phone: Variant;
}

const files = import.meta.glob<Scene>('../mocks/*.json', { eager: true, import: 'default' });

export const scenes: Record<string, Scene> = Object.fromEntries(
  Object.values(files).map((scene) => [scene.scene, scene]),
);

export function scene(name: string): Scene {
  const found = scenes[name];
  if (found) return found;
  const message = `no captured mock "${name}" in src/mocks; run task capture -- ${name} in www/`;
  if (!import.meta.env.DEV) throw new Error(message);
  // The dev server draws a placeholder, so pages can be worked on before a
  // scene is captured; a build without it fails.
  const variant = (cols: number, rows: number): Variant => ({
    cols,
    rows,
    styles: [{}, { fg: '#e5c07b' }],
    frames: [{ key: null, caption: message, lines: [[], [[1, `  ${message}`.slice(0, cols)]]] }],
  });
  return { scene: name, wide: variant(160, 40), phone: variant(48, 30) };
}

export { linesHtml } from './cells';

// One class per style, scoped to the scene and variant, since the capture
// numbers styles per variant.
export function stylesCss(prefix: string, { styles, light = styles }: Variant): string {
  const color = (property: string, light: string | undefined, dark: string | undefined, token: string) => {
    if (light === dark) return dark && `${property}:${dark}`;
    return `${property}:light-dark(${light ?? token},${dark ?? token})`;
  };
  return styles
    .map((s, i) => {
      const rules = [
        color('color', light[i].fg, s.fg, 'var(--text)'),
        color('background', light[i].bg, s.bg, 'var(--bg)'),
        // JetBrains Mono's 700 is heavier than the terminal font's bold in Rex.
        s.b && 'font-weight:600',
        s.i && 'font-style:italic',
        s.u && 'text-decoration:underline',
        s.d && 'opacity:.55',
      ].filter(Boolean);
      return rules.length ? `${prefix} .s${i}{${rules.join(';')}}` : '';
    })
    .join('');
}
