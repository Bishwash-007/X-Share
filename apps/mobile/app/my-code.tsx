import { useFocusEffect } from "expo-router";
import { useCallback, useState } from "react";
import { ActivityIndicator, ScrollView, StyleSheet, Text, View } from "react-native";
import QRCode from "react-native-qrcode-svg";
import { toCoreError, XShareCore } from "../modules/xshare-core";
import { mono, radius, space, type Theme, type, useStyles, useTheme } from "../src/theme";
import { useXShare } from "../src/XShareProvider";

/** The addresses inside an add code. */
function codeAddresses(code: string): string[] {
  const parts = code.slice(code.indexOf("?") + 1).split("&");
  return parts.filter((p) => p.startsWith("a=")).map((p) => decodeURIComponent(p.slice(2)));
}

/** This phone's code, for another device to scan with its + button. */
export default function MyCode() {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const { snap } = useXShare();
  const [code, setCode] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useFocusEffect(
    useCallback(() => {
      let live = true;
      XShareCore.myAddCode().then(
        (c) => {
          if (!live) return;
          setCode(c);
          setProblem(null);
        },
        (e: unknown) => {
          if (!live) return;
          setCode(null);
          setProblem(toCoreError(e).message);
        },
      );
      return () => {
        live = false;
      };
    }, []),
  );

  return (
    <ScrollView contentContainerStyle={styles.page}>
      {code ? (
        <>
          <View
            style={styles.qr}
            accessible
            accessibilityRole="image"
            accessibilityLabel={`QR code to add ${snap?.local.displayName ?? "this phone"}`}
          >
            {/* Black on white in every theme, so any camera can read it. */}
            <QRCode value={code} size={240} color="#000000" backgroundColor="#ffffff" ecl="M" />
          </View>
          <Text style={styles.lead}>
            On the other device, open XShare, tap + and scan this code.
          </Text>
          <Text style={styles.muted}>
            Scanning adds this phone. To trust it, pair and compare the 6-digit code.
          </Text>
          <Text style={styles.label}>Or type the address</Text>
          {codeAddresses(code).map((a) => (
            <Text key={a} style={styles.mono} selectable>
              {a}
            </Text>
          ))}
          {snap ? (
            <>
              <Text style={styles.label}>Key fingerprint</Text>
              <Text style={styles.mono} selectable>
                {snap.local.fingerprint}
              </Text>
            </>
          ) : null}
        </>
      ) : problem ? (
        <Text style={styles.lead}>{problem}</Text>
      ) : (
        <ActivityIndicator color={t.colors.accent} />
      )}
    </ScrollView>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    page: { padding: space(3), gap: space(1.5), alignItems: "center" },
    qr: { padding: space(2), backgroundColor: "#ffffff", borderRadius: radius.panel },
    lead: {
      fontSize: type.body,
      fontWeight: "600",
      color: t.colors.text,
      textAlign: "center",
      marginTop: space(1),
    },
    muted: { fontSize: type.small, color: t.colors.textSoft, textAlign: "center" },
    label: { fontSize: type.small, color: t.colors.textSoft, marginTop: space(2) },
    mono: { fontFamily: mono, fontSize: type.body, color: t.colors.text },
  });
