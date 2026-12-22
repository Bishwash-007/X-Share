import type { Platform, TransferSnapshot } from "@xshare/types";
import { isTerminal } from "@xshare/types";
import {
  ArrowDown,
  ArrowUp,
  Ban,
  CircleCheck,
  CircleHelp,
  CircleX,
  Laptop,
  Monitor,
  Smartphone,
  type LucideIcon,
} from "lucide-react-native";
import { useTheme } from "./theme";

/** The same sizes as the desktop app: 16 inline, 18 in buttons, 32 in empty states. */
export const ICON = { inline: 16, button: 18, row: 22, empty: 32 } as const;

/** A decorative icon: the words beside it carry the meaning, so screen readers skip it. */
export function Icon(props: {
  as: LucideIcon;
  size?: number | undefined;
  color?: string | undefined;
}) {
  const { theme } = useTheme();
  const As = props.as;
  return (
    <As
      size={props.size ?? ICON.inline}
      color={props.color ?? theme.colors.text}
      strokeWidth={2}
      accessibilityElementsHidden
      importantForAccessibility="no-hide-descendants"
    />
  );
}

const PLATFORM_ICON: Record<Platform, LucideIcon> = {
  android: Smartphone,
  ios: Smartphone,
  macos: Laptop,
  windows: Monitor,
  linux: Monitor,
  unknown: CircleHelp,
};

export function PlatformIcon(props: { platform: Platform; size?: number | undefined }) {
  const { theme } = useTheme();
  return (
    <Icon
      as={PLATFORM_ICON[props.platform] ?? CircleHelp}
      size={props.size ?? ICON.row}
      color={theme.colors.textSoft}
    />
  );
}

/** Direction while a transfer runs; how it ended once it's over, in the status colour. */
export function TransferStatusIcon(props: { t: TransferSnapshot; size?: number | undefined }) {
  const { theme } = useTheme();
  const c = theme.colors;
  const { t, size } = props;
  if (!isTerminal(t.state))
    return <Icon as={t.direction === "send" ? ArrowUp : ArrowDown} size={size} color={c.accent} />;
  if (t.state === "completed") return <Icon as={CircleCheck} size={size} color={c.success} />;
  if (t.state === "failed") return <Icon as={CircleX} size={size} color={c.danger} />;
  return <Icon as={Ban} size={size} color={c.textSoft} />;
}
