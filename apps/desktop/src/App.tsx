import type { XShareBridge } from "./platform";
import { useThemeChoice } from "./ui/theme";
import { XShareApp } from "./ui/XShareApp";

export function App({ bridge }: { bridge: XShareBridge }) {
  useThemeChoice();
  return <XShareApp bridge={bridge} />;
}
