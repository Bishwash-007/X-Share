import { useEffect, useState, type ReactNode } from "react";
import { AccessibilityInfo, Animated, Easing, View } from "react-native";
import Svg, { Circle } from "react-native-svg";
import { useTheme } from "./theme";

const RINGS = 3;
const PERIOD_MS = 2400;
/** Passes each ring makes per search. */
const PASSES = 3;

/** Whether the phone asks for less motion (Settings › Accessibility). */
export function useReduceMotion(): boolean {
  const [reduce, setReduce] = useState(false);
  useEffect(() => {
    let live = true;
    void AccessibilityInfo.isReduceMotionEnabled().then((on) => live && setReduce(on));
    const sub = AccessibilityInfo.addEventListener("reduceMotionChanged", setReduce);
    return () => {
      live = false;
      sub.remove();
    };
  }, []);
  return reduce;
}

/**
 * Rings spreading out from this device when it starts looking for others,
 * and again on each "Search again". Still rings when the phone asks for less
 * motion.
 */
export function Radar({
  size,
  pulse,
  children,
}: {
  size: number;
  /** Change it to play the rings again (e.g. on "Search again"). */
  pulse: number;
  children: ReactNode;
}) {
  const { theme } = useTheme();
  const reduce = useReduceMotion();
  const [progress] = useState(() => Array.from({ length: RINGS }, () => new Animated.Value(1)));

  useEffect(() => {
    if (reduce) {
      progress.forEach((p, i) => p.setValue((i + 1) / (RINGS + 1)));
      return;
    }
    // A few passes per search, then quiet. Each pass restarts from 0 by
    // itself: Animated.loop did not reset the value between passes here.
    let live = true;
    const timers: ReturnType<typeof setTimeout>[] = [];
    const pass = (p: Animated.Value, left: number) => {
      p.setValue(0);
      Animated.timing(p, {
        toValue: 1,
        duration: PERIOD_MS,
        easing: Easing.out(Easing.quad),
        useNativeDriver: true,
      }).start(({ finished }) => {
        if (live && finished && left > 1) pass(p, left - 1);
      });
    };
    progress.forEach((p, i) => {
      p.setValue(1);
      timers.push(setTimeout(() => live && pass(p, PASSES), (PERIOD_MS / RINGS) * i));
    });
    return () => {
      live = false;
      timers.forEach(clearTimeout);
      progress.forEach((p) => p.stopAnimation());
    };
  }, [pulse, reduce, progress]);

  return (
    <View
      style={{ width: size, height: size, alignItems: "center", justifyContent: "center" }}
      accessibilityLabel="Looking for devices"
    >
      {progress.map((p, i) => (
        <Animated.View
          key={i}
          pointerEvents="none"
          style={[
            {
              position: "absolute",
              top: 0,
              left: 0,
              width: size,
              height: size,
              opacity: reduce
                ? 0.18
                : p.interpolate({ inputRange: [0, 1], outputRange: [0.55, 0] }),
              transform: [{ scale: p.interpolate({ inputRange: [0, 1], outputRange: [0.3, 1] }) }],
            },
          ]}
        >
          <Svg width={size} height={size}>
            <Circle
              cx={size / 2}
              cy={size / 2}
              r={size / 2 - 2}
              stroke={theme.colors.accent}
              strokeWidth={3}
              fill="none"
            />
          </Svg>
        </Animated.View>
      ))}
      {children}
    </View>
  );
}
