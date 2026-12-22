import { expect, test } from "bun:test";
import { contrast, inGamut, toHex, toOklch } from "../src/color.ts";

test("oklch converts to the hex a browser shows", () => {
  expect(toHex("oklch(1 0 0)")).toBe("#ffffff");
  expect(toHex("oklch(0 0 0)")).toBe("#000000");
  expect(toHex("oklch(0.897 0.191 122.2)")).toBe("#c8f04a");
});

test("a hex value passes through, lowercased", () => {
  expect(toHex("#E3A530")).toBe("#e3a530");
});

test("anything else is refused", () => {
  expect(() => toHex("rgb(0 0 0)")).toThrow("not an oklch() or hex color");
});

test("hex converts back to the oklch it came from", () => {
  expect(toOklch("#e3a530")).toBe("oklch(0.762 0.144 78.4)");
  expect(toHex(toOklch("#25221e"))).toBe("#25221e");
});

test("a color sRGB can't show is out of gamut", () => {
  expect(inGamut("oklch(0.95 0.035 25)")).toBe(false);
  expect(inGamut("oklch(0.95 0.022 25)")).toBe(true);
});

test("contrast runs from 1 to 21", () => {
  expect(contrast("#ffffff", "#000000")).toBeCloseTo(21, 5);
  expect(contrast("#e3a530", "#e3a530")).toBe(1);
});
