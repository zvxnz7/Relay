import { describe, expect, it } from "vitest";
import { displayBounds } from "@/lib/display-layout";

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
