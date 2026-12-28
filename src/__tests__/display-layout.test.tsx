import { describe, expect, it } from "vitest";
import { adjacentDisplay, displayBounds } from "@/lib/display-layout";

describe("physical display bounds", () => {
  it("preserves negative origins and gaps", () => {
    expect(
      displayBounds([
        {
          id: "left",
          label: "Left",
          x: -1920,
          y: -200,
          width: 1920,
          height: 1080,
        },
        {
          id: "right",
          label: "Right",
          x: 100,
          y: 0,
          width: 2560,
          height: 1440,
        },
      ]),
    ).toEqual({ left: -1920, top: -200, width: 4580, height: 1640 });
    expect(displayBounds([])).toBeNull();
  });
});

it("navigates by physical direction and skips unavailable monitors", () => {
  const main = {
    id: "main",
    x: 0,
    y: 0,
    width: 1920,
    height: 1080,
    label: "Main",
  };
  const left = { ...main, id: "left", x: -1920 };
  const top = { ...main, id: "top", y: -1080 };
  const all = [top, left, main];
  expect(adjacentDisplay(all, main, "ArrowLeft", [])).toBe(left);
  expect(adjacentDisplay(all, main, "ArrowUp", [])).toBe(top);
  expect(adjacentDisplay(all, main, "ArrowUp", ["top"])).toBeUndefined();
  expect(adjacentDisplay(all, main, "Enter", [])).toBeUndefined();
});
