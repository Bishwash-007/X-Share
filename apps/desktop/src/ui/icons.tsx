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
} from "lucide-react";
import type { ReactNode } from "react";

/** Sizes: 16 inline, 20 in buttons, 32 in empty states. */
export const ICON = { inline: 16, button: 18, empty: 32 } as const;

/** A decorative icon. The words beside it carry the meaning. */
export function Icon({
  as: As,
  size = ICON.inline,
}: {
  as: LucideIcon;
  size?: number | undefined;
}) {
  return <As className="icon" size={size} strokeWidth={2} aria-hidden="true" />;
}

const PLATFORM_ICON: Record<Platform, LucideIcon> = {
  android: Smartphone,
  ios: Smartphone,
  macos: Laptop,
  windows: Monitor,
  linux: Monitor,
  unknown: CircleHelp,
};

export function PlatformIcon({
  platform,
  size,
}: {
  platform: Platform;
  size?: number | undefined;
}) {
  return <Icon as={PLATFORM_ICON[platform] ?? CircleHelp} size={size} />;
}

/** Direction while a transfer runs; how it ended once it's over. */
export function TransferStatusIcon({
  t,
  size,
}: {
  t: TransferSnapshot;
  size?: number | undefined;
}) {
  if (!isTerminal(t.state))
    return <Icon as={t.direction === "send" ? ArrowUp : ArrowDown} size={size} />;
  if (t.state === "completed") return <Icon as={CircleCheck} size={size} />;
  if (t.state === "failed") return <Icon as={CircleX} size={size} />;
  return <Icon as={Ban} size={size} />;
}

/** An empty screen: an icon, then what to do next. */
export function EmptyState({ icon, children }: { icon: LucideIcon; children: ReactNode }) {
  return (
    <div className="empty-state">
      <Icon as={icon} size={ICON.empty} />
      <div>{children}</div>
    </div>
  );
}
