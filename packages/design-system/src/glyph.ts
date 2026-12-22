/**
 * Key glyph: a 4×4 mirrored pattern derived from a device's key-based ID.
 * The same key always draws the same pattern, so a changed pattern means a
 * different device, whatever name it uses. Drawn by both apps.
 */
const GLYPH_PALETTE = ["#2B4FD8", "#0E7C6B", "#8A3FB8", "#B4521E", "#1F6FA3", "#7A6A12"];

/** The 16 cells (row by row, `true` = filled) and the colour for a device ID. */
export function glyphCells(id: string): { cells: boolean[]; color: string } {
  const hex = /^[0-9a-f]{8,}/i.test(id) ? id : "0".repeat(8);
  const bits = parseInt(hex.slice(0, 2), 16);
  const half: boolean[] = [];
  for (let i = 0; i < 8; i++) half.push(((bits >> i) & 1) === 1);
  if (!half.some(Boolean)) half[1] = half[2] = half[5] = true;
  const cells: boolean[] = [];
  for (let row = 0; row < 4; row++) {
    const a = half[row * 2] ?? false;
    const b = half[row * 2 + 1] ?? false;
    cells.push(a, b, b, a);
  }
  const color = GLYPH_PALETTE[parseInt(hex.slice(2, 4), 16) % GLYPH_PALETTE.length] ?? "#2B4FD8";
  return { cells, color };
}
