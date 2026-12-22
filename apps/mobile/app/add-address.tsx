import { router } from "expo-router";
import { useState } from "react";
import { ScrollView, StyleSheet, Text, TextInput, View } from "react-native";
import { Plus } from "lucide-react-native";
import { XShareCore } from "../modules/xshare-core";
import { mono, radius, space, type Theme, type, useStyles, useTheme } from "../src/theme";
import { Button } from "../src/ui";
import { useXShare } from "../src/XShareProvider";

/** Add a device by typing the address it shows under its code. */
export default function AddAddress() {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const { attempt } = useXShare();
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState(false);

  const add = async () => {
    setBusy(true);
    const device = await attempt(() => XShareCore.connectManual(address.trim()));
    setBusy(false);
    if (device) {
      // Back past the scan page, straight to the new device.
      router.dismissTo("/");
      router.push({ pathname: "/device/[id]", params: { id: device.id } });
    }
  };

  return (
    <ScrollView contentContainerStyle={styles.page} keyboardShouldPersistTaps="handled">
      <Text style={styles.muted}>It’s shown under the code on the other device.</Text>
      <View style={styles.row}>
        <TextInput
          style={styles.input}
          placeholder="192.168.1.20:47800"
          placeholderTextColor={t.colors.textSoft}
          autoCapitalize="none"
          autoCorrect={false}
          autoFocus
          keyboardType="numbers-and-punctuation"
          value={address}
          onChangeText={setAddress}
          onSubmitEditing={() => void add()}
          accessibilityLabel="Device address"
        />
        <Button
          label={busy ? "Adding…" : "Add"}
          icon={Plus}
          disabled={busy || !address.trim()}
          onPress={() => void add()}
        />
      </View>
    </ScrollView>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    page: { padding: space(2), gap: space(2) },
    muted: { fontSize: type.body, color: t.colors.textSoft },
    row: { flexDirection: "row", alignItems: "center", gap: space(1) },
    input: {
      flex: 1,
      minHeight: 52,
      borderWidth: 1,
      borderColor: t.colors.border,
      borderRadius: radius.control,
      paddingHorizontal: space(1.5),
      fontSize: type.body,
      color: t.colors.text,
      fontFamily: mono,
      backgroundColor: t.colors.surface,
    },
  });
