import type { TransferSnapshot } from "@xshare/types";
import { StyleSheet, Text, View } from "react-native";
import { ArrowDown, ArrowUp, X } from "lucide-react-native";
import { XShareCore } from "../modules/xshare-core";
import { FileThumb } from "./FileThumb";
import { Icon } from "./icons";
import { bytes, deviceName, percent, speedText, stateLabel, timeLeftText } from "./format";
import { radius, space, type Theme, type, useStyles, useTheme } from "./theme";
import { filesTitle } from "./TransferRow";
import { Button, Progress } from "./ui";
import { useXShare } from "./XShareProvider";

/** A transfer still running: who, what, progress, speed, time left, Cancel. */
export function TransferCard({ transfer: t }: { transfer: TransferSnapshot }) {
  const { theme: c } = useTheme();
  const styles = useStyles(makeStyles);
  const { attempt, refresh } = useXShare();
  const who = t.peer ? deviceName(t.peer) : "Unknown device";
  const sent = t.direction === "send";
  const waiting = t.state === "awaitingUser" || t.state === "requestReceived";
  const p = percent(t);

  const first = t.files[0];
  const heading = waiting
    ? sent
      ? `Waiting for ${who} to accept`
      : `${who} wants to send you files`
    : `${sent ? "Sending to" : "Receiving from"} ${who}`;

  const stats = waiting
    ? `${t.filesTotal} ${t.filesTotal === 1 ? "file" : "files"} · ${bytes(t.totalBytes)}`
    : [
        `${Math.round(p * 100)}%`,
        `${bytes(t.completedBytes)} of ${bytes(t.totalBytes)}`,
        speedText(t),
        timeLeftText(t),
      ]
        .filter(Boolean)
        .join(" · ");

  return (
    <View style={styles.card} accessibilityLabel={`${filesTitle(t)}. ${heading}. ${stats}`}>
      <View style={styles.head}>
        <FileThumb name={first?.name ?? ""} location={first?.location} size={48} />
        <View style={styles.text}>
          <Text style={styles.heading} numberOfLines={1} ellipsizeMode="middle">
            {filesTitle(t)}
          </Text>
          <View style={styles.sub}>
            <Icon as={sent ? ArrowUp : ArrowDown} size={12} color={c.colors.textSoft} />
            <Text style={styles.detail} numberOfLines={1}>
              {stateLabel(t)}
            </Text>
          </View>
        </View>
      </View>
      {waiting ? null : <Progress value={p} />}
      <Text style={styles.detail}>{stats}</Text>
      <Button
        label="Cancel"
        icon={X}
        tone="danger"
        accessibilityLabel={`Cancel ${sent ? "sending to" : "receiving from"} ${who}`}
        onPress={() => void attempt(() => XShareCore.cancelTransfer(t.id)).then(() => refresh())}
        style={styles.cancel}
      />
    </View>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    card: {
      backgroundColor: t.colors.surface,
      borderRadius: radius.panel,
      borderWidth: 1,
      borderColor: t.colors.border,
      padding: space(2),
      gap: space(1.5),
    },
    head: { flexDirection: "row", alignItems: "center", gap: space(1.5) },
    text: { flex: 1, minWidth: 0, gap: 2 },
    heading: { fontSize: type.body, fontWeight: "700", color: t.colors.text },
    sub: { flexDirection: "row", alignItems: "center", gap: 4 },
    detail: { fontSize: type.small, color: t.colors.textSoft, lineHeight: 18 },
    cancel: { alignSelf: "flex-start", paddingHorizontal: 0, minHeight: 36 },
  });
