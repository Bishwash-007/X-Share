import type { TransferSnapshot } from "@xshare/types";
import { useMemo, useState } from "react";
import { Modal, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { XShareCore } from "../modules/xshare-core";
import { bytes, deviceName } from "./format";
import { mono, radius, space, type Theme, type, useStyles, useTheme } from "./theme";
import { Button, Warning } from "./ui";
import { useXShare } from "./XShareProvider";
import { Check, CircleCheck, Info, TriangleAlert, X } from "lucide-react-native";
import { Icon } from "./icons";

function Sheet(props: { visible: boolean; onRequestClose: () => void; children: React.ReactNode }) {
  const styles = useStyles(makeStyles);
  const insets = useSafeAreaInsets();
  return (
    <Modal
      visible={props.visible}
      transparent
      animationType="slide"
      onRequestClose={props.onRequestClose}
      statusBarTranslucent
    >
      <View style={styles.scrim}>
        <View style={[styles.sheet, { paddingBottom: space(3) + insets.bottom }]}>
          {props.children}
        </View>
      </View>
    </Modal>
  );
}

/** Numeric comparison: both screens must show the same six digits. */
export function PairingSheet() {
  const styles = useStyles(makeStyles);
  const { pairing, answerPairing } = useXShare();
  const c = pairing?.challenge;
  const digits = c?.code.replace(/\s/g, "") ?? "";
  const spoken = digits.split("").join(" ");
  return (
    <Sheet visible={!!pairing} onRequestClose={() => void answerPairing(false)}>
      {c ? (
        <>
          <Text style={styles.title}>Pair with {c.displayName || "this device"}</Text>
          <Text style={styles.body}>
            Check that {c.displayName || "the other device"} shows the same code. If it does not
            match, someone else may be on the line: choose “Codes differ”.
          </Text>
          <Text
            style={styles.code}
            accessibilityLabel={`Pairing code ${spoken}`}
            selectable={false}
          >
            {digits.slice(0, 3)} {digits.slice(3)}
          </Text>
          <Text style={styles.fingerprint}>Their key: {c.fingerprint}</Text>
          {pairing?.phase === "waiting" ? (
            <Text style={styles.body}>Waiting for {c.displayName || "them"} to confirm…</Text>
          ) : (
            <View style={styles.actions}>
              <Button
                label="Codes differ"
                icon={X}
                tone="danger"
                onPress={() => void answerPairing(false)}
                style={styles.flex}
              />
              <Button
                label="Codes match"
                icon={Check}
                onPress={() => void answerPairing(true)}
                style={styles.flex}
              />
            </View>
          )}
        </>
      ) : null}
    </Sheet>
  );
}

/** The first incoming request waiting for the user, if any. */
function waiting(transfers: TransferSnapshot[] | undefined): TransferSnapshot | null {
  return transfers?.find((t) => t.direction === "receive" && t.state === "awaitingUser") ?? null;
}

export function IncomingSheet() {
  const styles = useStyles(makeStyles);
  const { snap, attempt, refresh, pairing } = useXShare();
  const [busy, setBusy] = useState(false);
  const request = pairing ? null : waiting(snap?.transfers);
  const requestId = request?.id;
  // Read when the request arrives: the chosen folder may have been deleted since.
  const folder = useMemo(() => {
    const f = XShareCore.getSettings().saveFolder;
    return f.available ? f.label : "Downloads/XShare";
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requestId]);
  const peer = request?.peer;
  const name = peer ? deviceName(peer) : "A nearby device";
  const answer = async (accept: boolean) => {
    if (!request) return;
    setBusy(true);
    await attempt(() =>
      accept ? XShareCore.acceptTransfer(request.id) : XShareCore.rejectTransfer(request.id),
    );
    setBusy(false);
    void refresh();
  };
  const count = request?.filesTotal ?? 0;
  return (
    <Sheet visible={!!request} onRequestClose={() => void answer(false)}>
      {request ? (
        <>
          <Text style={styles.title}>
            {name} wants to send {count === 1 ? "a file" : `${count} files`}
          </Text>
          {peer?.trust !== "trusted" ? (
            <Warning>
              This device is not paired, so its name is not verified. Accept only if you expect
              files from it. Key: {peer?.fingerprint ?? "unknown"}
            </Warning>
          ) : null}
          <ScrollView style={styles.fileList}>
            {request.files.map((f, i) => (
              <View key={`${f.name}-${i}`} style={styles.fileRow}>
                <Text style={styles.fileName} numberOfLines={1}>
                  {f.name}
                </Text>
                <Text style={styles.fileSize}>{bytes(f.size)}</Text>
              </View>
            ))}
          </ScrollView>
          <Text style={styles.body}>
            {bytes(request.totalBytes)} in total. Accepted files go to {folder}.
          </Text>
          <View style={styles.actions}>
            <Button
              label="Decline"
              icon={X}
              tone="danger"
              disabled={busy}
              onPress={() => void answer(false)}
              style={styles.flex}
            />
            <Button
              label="Accept"
              icon={Check}
              disabled={busy}
              onPress={() => void answer(true)}
              style={styles.flex}
            />
          </View>
        </>
      ) : null}
    </Sheet>
  );
}

export function Notices() {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const { notices, dismiss } = useXShare();
  const insets = useSafeAreaInsets();
  if (notices.length === 0) return null;
  return (
    <View
      pointerEvents="box-none"
      style={[styles.notices, { bottom: space(2) + insets.bottom }]}
      accessibilityLiveRegion="polite"
    >
      {notices.map((n) => (
        <Pressable
          key={n.id}
          onPress={() => dismiss(n.id)}
          accessibilityRole="alert"
          style={[
            styles.notice,
            n.tone === "error" && { borderLeftWidth: 4, borderLeftColor: t.colors.danger },
            n.tone === "success" && { borderLeftWidth: 4, borderLeftColor: t.colors.success },
          ]}
        >
          <View style={styles.noticeBody}>
            <Icon
              as={n.tone === "error" ? TriangleAlert : n.tone === "success" ? CircleCheck : Info}
              color={t.colors.background}
            />
            <Text style={styles.noticeText}>{n.text}</Text>
          </View>
        </Pressable>
      ))}
    </View>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    scrim: { flex: 1, justifyContent: "flex-end", backgroundColor: "rgba(0,0,0,0.45)" },
    sheet: {
      backgroundColor: t.colors.surface,
      borderTopLeftRadius: radius.panel * 1.5,
      borderTopRightRadius: radius.panel * 1.5,
      padding: space(3),
      gap: space(2),
      maxHeight: "85%",
    },
    title: { fontSize: type.title, fontWeight: "700", color: t.colors.text },
    body: { fontSize: type.body, color: t.colors.textSoft, lineHeight: 21 },
    code: {
      fontFamily: mono,
      fontSize: type.code,
      fontWeight: "700",
      letterSpacing: 6,
      color: t.colors.text,
      textAlign: "center",
      paddingVertical: space(2),
      backgroundColor: t.colors.background,
      borderRadius: radius.panel,
      fontVariant: ["tabular-nums"],
    },
    fingerprint: {
      fontFamily: mono,
      fontSize: type.small,
      color: t.colors.textSoft,
      textAlign: "center",
    },
    actions: { flexDirection: "row", gap: space(1.5) },
    flex: { flex: 1 },
    fileList: { maxHeight: 220 },
    fileRow: {
      flexDirection: "row",
      justifyContent: "space-between",
      gap: space(2),
      paddingVertical: space(1),
      borderBottomWidth: StyleSheet.hairlineWidth,
      borderBottomColor: t.colors.border,
    },
    fileName: { flex: 1, fontSize: type.body, color: t.colors.text },
    fileSize: { fontSize: type.small, color: t.colors.textSoft },
    notices: { position: "absolute", left: space(2), right: space(2), gap: space(1) },
    notice: { backgroundColor: t.colors.text, borderRadius: radius.control, padding: space(1.5) },
    noticeBody: { flexDirection: "row", alignItems: "center", gap: space(1) },
    noticeText: { color: t.colors.background, fontSize: type.body },
  });
