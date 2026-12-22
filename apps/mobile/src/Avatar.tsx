import { glyphCells } from "@xshare/design-system";
import { View } from "react-native";
import Svg, { Rect } from "react-native-svg";

import { useTheme } from "./theme";

/**
 * A device's avatar: its key glyph (same pattern as on desktop) in a circle.
 * The pattern comes from the device's key, so a different pattern means a
 * different device whatever its name.
 */
export function Avatar({
  id,
  size = 48,
  label,
  dimmed = false,
}: {
  id: string;
  size?: number;
  label: string;
  dimmed?: boolean;
}) {
  const { theme } = useTheme();
  const { cells, color } = glyphCells(id);
  const inner = size * 0.5;
  return (
    <View
      accessible
      accessibilityRole="image"
      accessibilityLabel={`Key pattern for ${label}`}
      style={{
        width: size,
        height: size,
        borderRadius: size / 2,
        alignItems: "center",
        justifyContent: "center",
        backgroundColor: theme.colors.surfaceRaised,
        borderWidth: 2,
        borderColor: color,
        opacity: dimmed ? 0.5 : 1,
      }}
    >
      <Svg width={inner} height={inner} viewBox="0 0 4 4">
        {cells.map((on, i) =>
          on ? (
            <Rect key={i} x={i % 4} y={Math.floor(i / 4)} width={1} height={1} fill={color} />
          ) : null,
        )}
      </Svg>
    </View>
  );
}
