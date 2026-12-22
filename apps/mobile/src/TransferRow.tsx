import type { TransferSnapshot } from "@xshare/types";
import { useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { ArrowDown, ArrowUp, ChevronDown, ChevronUp } from "lucide-react-native";
import { FileActions } from "./FileActions";
import { FileThumb } from "./FileThumb";
import { fileIcon } from "./fileKind";
import { bytes, deviceName, failureText, stateLabel, whenShort, whenText } from "./format";
import { Icon, ICON, TransferStatusIcon } from "./icons";
import { space, type Theme, type, useStyles, useTheme } from "./theme";
import { useXShare } from "./XShareProvider";

/** "photo.jpg", or "photo.jpg and 2 more". */
export function filesTitle(t: TransferSnapshot): string {
  const first = t.files[0]?.name ?? "Files";
  return t.filesTotal > 1 ? `${first} and ${t.filesTotal - 1} more` : first;
}

/**
 * One finished transfer on a single line: what, with whom, size and when.
 * Tapping it shows its files (Open, Share, Show folder) or why it failed.
 */
export function TransferRow(props: {
  transfer: TransferSnapshot;
  last?: boolean;
  /** Off where the device is already named (its page). */
  showPeer?: boolean;
  /** Time only, for lists already grouped by day. */
  timeOnly?: boolean;
}) {
  const { theme: c } = useTheme();
  const styles = useStyles(makeStyles);
  const { backgrounded } = useXShare();
  const [open, setOpen] = useState(false);
  const t = props.transfer;
  const ok = t.state === "completed";
  const failure = ok ? null : failureText(t, backgrounded[t.id] === true);
  const showPeer = props.showPeer ?? true;
  const who = t.peer ? deviceName(t.peer) : "Unknown device";
  const when = t.endedAtMs
    ? props.timeOnly
      ? whenShort(t.endedAtMs)
      : whenText(t.endedAtMs)
    : null;
  const sent = t.direction === "send";

  const line = [
    showPeer ? `${sent ? "To" : "From"} ${who}` : sent ? "Sent" : "Received",
    ok ? bytes(t.totalBytes) : stateLabel(t),
    when,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <View style={[styles.wrap, !props.last && styles.rule]}>
      <Pressable
        onPress={() => setOpen((o) => !o)}
        accessibilityRole="button"
        accessibilityState={{ expanded: open }}
        accessibilityLabel={`${filesTitle(t)}, ${line}`}
        accessibilityHint={open ? "Hide details" : "Show files and details"}
        style={({ pressed }) => [styles.row, pressed && styles.pressed]}
      >
        <View style={styles.badgeWrap}>
          <FileThumb name={t.files[0]?.name ?? ""} location={t.files[0]?.location} size={40} />
          <View style={styles.dir}>
            {ok ? (
              <Icon as={sent ? ArrowUp : ArrowDown} size={12} color={c.colors.textSoft} />
            ) : (
              <TransferStatusIcon t={t} size={12} />
            )}
          </View>
        </View>
        <View style={styles.text}>
          <Text style={styles.title} numberOfLines={1} ellipsizeMode="middle">
            {filesTitle(t)}
          </Text>
          <Text style={styles.detail} numberOfLines={1}>
            {line}
          </Text>
        </View>
        <Icon as={open ? ChevronUp : ChevronDown} size={ICON.inline} color={c.colors.textSoft} />
      </Pressable>
      {open ? (
        <View style={styles.more}>
          {failure ? <Text style={styles.detail}>{failure}</Text> : null}
          {ok && t.direction === "receive" ? (
            <FileActions t={t} />
          ) : (
            t.files.map((f) => (
              <View key={f.name} style={styles.file}>
                <Icon as={fileIcon(f.name)} size={ICON.inline} color={c.colors.textSoft} />
                <Text style={styles.fileName} numberOfLines={1} ellipsizeMode="middle">
                  {f.name}
                </Text>
                <Text style={styles.detail}>{bytes(f.size)}</Text>
              </View>
            ))
          )}
        </View>
      ) : null}
    </View>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    wrap: { paddingHorizontal: space(2) },
    rule: { borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: t.colors.border },
    row: { flexDirection: "row", alignItems: "center", gap: space(1.5), minHeight: 64 },
    pressed: { opacity: 0.7 },
    badgeWrap: { width: 40, height: 40 },
    dir: {
      position: "absolute",
      right: -4,
      bottom: -4,
      width: 20,
      height: 20,
      borderRadius: 10,
      backgroundColor: t.colors.surface,
      borderWidth: 1,
      borderColor: t.colors.border,
      alignItems: "center",
      justifyContent: "center",
    },
    text: { flex: 1, minWidth: 0, gap: 2 },
    title: { fontSize: type.body, fontWeight: "600", color: t.colors.text },
    detail: { fontSize: type.small, color: t.colors.textSoft, lineHeight: 18 },
    more: { paddingBottom: space(1.5), paddingLeft: 40 + space(1.5), gap: space(0.5) },
    file: { flexDirection: "row", alignItems: "center", gap: space(1), minHeight: 32 },
    fileName: { flex: 1, fontSize: type.body, color: t.colors.text },
  });
