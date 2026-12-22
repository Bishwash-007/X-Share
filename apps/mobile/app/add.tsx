import { CameraView, useCameraPermissions, type BarcodeScanningResult } from "expo-camera";
import { router, useFocusEffect } from "expo-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { ActivityIndicator, Linking, ScrollView, StyleSheet, Text, View } from "react-native";
import { Keyboard, ScanLine, Settings } from "lucide-react-native";
import { toCoreError, XShareCore } from "../modules/xshare-core";
import { Icon, ICON } from "../src/icons";
import { radius, space, type Theme, type, useStyles, useTheme } from "../src/theme";
import { Button } from "../src/ui";

const CODE_PREFIX = "xshare://add?";

/**
 * Add a device: scan the QR code the other device shows (typing an
 * address is on its own page, add-address). Scanning only finds the device and checks its key; pairing
 * still compares a 6-digit code on its page.
 */
export default function AddDevice() {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const [permission, requestPermission] = useCameraPermissions();
  const [focused, setFocused] = useState(true);
  useFocusEffect(
    useCallback(() => {
      setFocused(true);
      return () => setFocused(false);
    }, []),
  );
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // A code that was just refused is ignored until another one is seen, so a
  // code held in front of the camera doesn't repeat the same error.
  const refused = useRef<string | null>(null);
  // The camera reports a code many times a second; state updates too late to
  // stop the repeats, so a ref guards the one connection attempt.
  const working = useRef(false);

  // Ask for the camera only here, the first time this screen opens.
  useEffect(() => {
    if (permission && !permission.granted && permission.canAskAgain) void requestPermission();
  }, [permission, requestPermission]);

  const done = (id: string) => router.replace({ pathname: "/device/[id]", params: { id } });

  const scanned = async ({ data }: BarcodeScanningResult) => {
    if (working.current || data === refused.current) return;
    if (!data.startsWith(CODE_PREFIX)) {
      refused.current = data;
      setProblem("This isn't an XShare code.");
      return;
    }
    working.current = true;
    setBusy(true);
    setProblem(null);
    try {
      const device = await XShareCore.connectFromCode(data);
      done(device.id);
    } catch (e) {
      refused.current = data;
      const err = toCoreError(e);
      setProblem(
        err.code === "CONNECTION_FAILED"
          ? "Couldn't reach that device. Check that it's on this Wi-Fi and visible."
          : err.message,
      );
    } finally {
      working.current = false;
      setBusy(false);
    }
  };

  const denied = permission !== null && !permission.granted && !permission.canAskAgain;

  return (
    <ScrollView contentContainerStyle={styles.page} keyboardShouldPersistTaps="handled">
      {permission?.granted ? (
        <>
          <Text style={styles.lead}>Scan the code shown in XShare on the other device</Text>
          <View style={styles.viewfinder}>
            {/* Off while another page (e.g. Type an address) is on top. */}
            {focused ? (
              <CameraView
                style={StyleSheet.absoluteFill}
                facing="back"
                barcodeScannerSettings={{ barcodeTypes: ["qr"] }}
                onBarcodeScanned={busy ? undefined : (r) => void scanned(r)}
              />
            ) : null}
            <View style={styles.frame} pointerEvents="none" />
            {busy ? (
              <View style={styles.busy}>
                <ActivityIndicator color="#ffffff" />
                <Text style={styles.busyText}>Connecting…</Text>
              </View>
            ) : null}
          </View>
          {problem ? (
            <Text style={styles.problem} accessibilityRole="alert">
              {problem}
            </Text>
          ) : (
            <Text style={styles.muted}>
              On a computer, the code is in XShare › Settings › Your code. On a phone, it’s in the
              menu under Show my code.
            </Text>
          )}
        </>
      ) : denied ? (
        <View style={styles.notice}>
          <Icon as={ScanLine} size={ICON.empty} color={t.colors.textSoft} />
          <Text style={styles.lead}>XShare can’t use the camera</Text>
          <Text style={styles.muted}>
            Allow the camera in Settings to scan codes, or type the device’s address.
          </Text>
          <Button
            label="Open Settings"
            icon={Settings}
            onPress={() => void Linking.openSettings()}
          />
        </View>
      ) : (
        <View style={styles.notice}>
          <ActivityIndicator color={t.colors.accent} />
        </View>
      )}

      <Button
        label={denied ? "Type an address" : "Type an address instead"}
        icon={Keyboard}
        tone={denied ? "primary" : "quiet"}
        onPress={() => router.push("/add-address")}
      />
    </ScrollView>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    page: { padding: space(2), gap: space(2), paddingBottom: space(8) },
    lead: { fontSize: type.title, fontWeight: "700", color: t.colors.text },
    muted: { fontSize: type.small, color: t.colors.textSoft, lineHeight: 18 },
    problem: { fontSize: type.body, color: t.colors.text, fontWeight: "600" },
    viewfinder: {
      width: "100%",
      aspectRatio: 1,
      borderRadius: radius.panel,
      overflow: "hidden",
      backgroundColor: "#000000",
    },
    frame: {
      position: "absolute",
      top: "15%",
      left: "15%",
      right: "15%",
      bottom: "15%",
      borderWidth: 3,
      borderColor: t.colors.accent,
      borderRadius: radius.panel,
    },
    busy: {
      ...StyleSheet.absoluteFill,
      backgroundColor: "rgba(0,0,0,0.55)",
      alignItems: "center",
      justifyContent: "center",
      gap: space(1),
    },
    busyText: { color: "#ffffff", fontSize: type.body, fontWeight: "600" },
    notice: { alignItems: "flex-start", gap: space(1.5), paddingVertical: space(2) },
  });
