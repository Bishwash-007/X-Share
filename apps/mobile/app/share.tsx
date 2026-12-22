import { router } from "expo-router";
import { useState } from "react";
import { ScrollView, StyleSheet, Text } from "react-native";
import { XShareCore } from "../modules/xshare-core";
import { bytes, deviceName, platformName } from "../src/format";
import { confirmUnpaired } from "../src/sending";
import { space, type Theme, type, useStyles, useTheme } from "../src/theme";
import { Badge, Button, Row, Section } from "../src/ui";
import { useXShare } from "../src/XShareProvider";
import { File, X } from "lucide-react-native";
import { Icon, ICON, PlatformIcon } from "../src/icons";

/** Files shared into XShare from another app: pick the device to send them to. */
export default function ShareScreen() {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const { snap, shared, clearShared, attempt, notify, refresh } = useXShare();
  const [sending, setSending] = useState(false);
  const devices = (snap?.devices ?? []).filter(
    (d) => d.trust !== "blocked" && (d.endpoint?.addresses.length ?? 0) > 0,
  );
  const total = shared.reduce((n, f) => n + (f.size ?? 0), 0);

  const sendTo = async (id: string) => {
    const device = devices.find((d) => d.id === id);
    if (!device) return;
    const trusted = device.trust === "trusted";
    if (!trusted && !(await confirmUnpaired(deviceName(device)))) return;
    setSending(true);
    const transferId = await attempt(() =>
      XShareCore.sendFiles(
        device.id,
        shared.map((f) => f.uri),
        !trusted,
      ),
    );
    setSending(false);
    if (transferId) {
      clearShared();
      notify("info", `Waiting for ${deviceName(device)} to accept…`);
      void refresh();
      router.replace("/activity");
    }
  };

  if (shared.length === 0) {
    return (
      <ScrollView contentContainerStyle={styles.page}>
        <Text style={styles.body}>Nothing to send.</Text>
        <Button label="Back" tone="quiet" onPress={() => router.back()} />
      </ScrollView>
    );
  }

  return (
    <ScrollView contentContainerStyle={styles.page}>
      <Section
        title={`${shared.length === 1 ? "1 file" : `${shared.length} files`} · ${bytes(total)}`}
      >
        {shared.map((f, i) => (
          <Row
            key={`${f.uri}-${i}`}
            title={f.name}
            leading={<Icon as={File} size={ICON.row} color={t.colors.textSoft} />}
            detail={bytes(f.size)}
            last={i === shared.length - 1}
          />
        ))}
      </Section>
      <Section title="Send to" footer="Only devices on this Wi-Fi with XShare open are listed.">
        {devices.length === 0 ? (
          <Row title="No devices nearby yet" detail="Open XShare on your computer." last />
        ) : (
          devices.map((d, i) => (
            <Row
              key={d.id}
              title={deviceName(d)}
              leading={<PlatformIcon platform={d.platform} />}
              detail={platformName(d.platform)}
              trailing={d.trust === "trusted" ? <Badge text="Paired" tone="ok" /> : undefined}
              onPress={sending ? undefined : () => void sendTo(d.id)}
              last={i === devices.length - 1}
            />
          ))
        )}
      </Section>
      <Button
        label="Don’t send"
        icon={X}
        tone="quiet"
        onPress={() => {
          clearShared();
          router.back();
        }}
      />
    </ScrollView>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    page: { padding: space(2), gap: space(3), paddingBottom: space(10) },
    body: { fontSize: type.body, color: t.colors.textSoft },
  });
