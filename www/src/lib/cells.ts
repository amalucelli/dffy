// The HTML of a captured screen's lines, shared by the server-rendered first
// frame and the player, so both draw a frame the same way. It stays apart from
// lib/mock.ts, which bundles every capture, so the player doesn't ship them.

export type Run = [style: number, text: string];

// Block elements are drawn as fills of a whole cell rather than as glyphs: a
// font's block glyphs don't quite reach the cell's edges at this line height,
// so a row of them shows seams that a terminal doesn't.
const blocks: Record<string, string> = { '█': 'f', '▀': 't', '▄': 'b', '▌': 'l', '▐': 'r' };

const escape = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;');

const runHtml = (text: string) =>
  escape(text).replace(/[█▀▄▌▐]/g, (ch) => `<span class="k ${blocks[ch]}"> </span>`);

export function linesHtml(lines: Run[][]): string {
  return lines
    .map((runs) => `<span class="l">${runs.map(([s, t]) => `<span class="s${s}">${runHtml(t)}</span>`).join('')}</span>`)
    .join('');
}
