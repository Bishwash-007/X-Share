import { describe, expect, it } from "vitest";
import { glyphCells } from "./glyph";

const bits = (cells: boolean[]) => cells.map((c) => (c ? 1 : 0)).join("");

describe("glyphCells", () => {
  it("draws exactly what the desktop drew before the move", () => {
    const a = glyphCells("a7".repeat(32));
    expect(a.color).toBe("#7A6A12");
    expect(bits(a.cells)).toBe("1111100101100110");
    const zero = glyphCells("00".repeat(32));
    expect(zero.color).toBe("#2B4FD8");
    expect(bits(zero.cells)).toBe("0110100101100000");
    expect(glyphCells("not-hex")).toEqual(zero);
  });

  it("is mirrored left to right", () => {
    const { cells } = glyphCells("5c".repeat(32));
    for (let row = 0; row < 4; row++) {
      expect(cells[row * 4]).toBe(cells[row * 4 + 3]);
      expect(cells[row * 4 + 1]).toBe(cells[row * 4 + 2]);
    }
  });
});
