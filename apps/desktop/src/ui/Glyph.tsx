import { glyphCells } from "@xshare/design-system";

export { glyphCells };

/** A device's key glyph (see `glyphCells` in the design system). */
export function Glyph({ id, size = 32, label }: { id: string; size?: number; label: string }) {
  const { cells, color } = glyphCells(id);
  return (
    <svg
      className="glyph"
      width={size}
      height={size}
      viewBox="0 0 4 4"
      role="img"
      aria-label={`Key pattern for ${label}`}
      style={{ background: `${color}1f` }}
    >
      {cells.map((on, i) =>
        on ? (
          <rect key={i} x={i % 4} y={Math.floor(i / 4)} width={1} height={1} fill={color} />
        ) : null,
      )}
    </svg>
  );
}
