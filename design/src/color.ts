// Color math for the token values: OKLCH to sRGB hex and back, and WCAG 2 contrast for the
// build's contrast gate and the style guide's ratios.

const OKLCH = /^oklch\(([\d.]+) ([\d.]+) ([\d.]+)\)$/;

/** sRGB hex of a token color (`oklch(L C H)` or `#rrggbb`). */
export function toHex(color: string): string {
  if (/^#[0-9a-f]{6}$/i.test(color)) return color.toLowerCase();
  const match = OKLCH.exec(color);
  if (!match) throw new Error(`not an oklch() or hex color: ${color}`);
  const rgb = oklchToLinear(Number(match[1]), Number(match[2]), Number(match[3]));
  return `#${rgb.map((x) => byte(x).toString(16).padStart(2, "0")).join("")}`;
}

/** Whether an `oklch()` value is a color sRGB can show, so that its hex is not a clipped one. */
export function inGamut(color: string): boolean {
  const match = OKLCH.exec(color);
  if (!match) return true;
  const rgb = oklchToLinear(Number(match[1]), Number(match[2]), Number(match[3]));
  return rgb.every((x) => x > -0.002 && x < 1.002);
}

// Björn Ottosson's OKLab to linear sRGB matrices.
function oklchToLinear(L: number, C: number, H: number): number[] {
  const a = C * Math.cos((H * Math.PI) / 180);
  const b = C * Math.sin((H * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

/** `oklch(L C H)` of a hex color, to three decimals of L and C and one of H, for display. */
export function toOklch(hex: string): string {
  const [r, g, b] = [1, 3, 5].map((i) => linearize(Number.parseInt(hex.slice(i, i + 2), 16) / 255));
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const C = Math.hypot(A, B);
  const H = (Math.atan2(B, A) * 180) / Math.PI;
  return `oklch(${round(L, 3)} ${round(C, 3)} ${round(H < 0 ? H + 360 : H, 1)})`;
}

const round = (x: number, places: number) => Number(x.toFixed(places));
const gamma = (c: number) => (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);
const byte = (linear: number) => Math.round(Math.min(1, Math.max(0, gamma(linear))) * 255);
const linearize = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => linearize(Number.parseInt(hex.slice(i, i + 2), 16) / 255));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG 2 contrast ratio of two hex colors, from 1 to 21. */
export function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}
