import * as DocumentPicker from "expo-document-picker";
import { Alert } from "react-native";
import type { PickedFile } from "../modules/xshare-core";

/** Opens the system picker; files are read in place, never copied into memory. */
export async function pickFiles(): Promise<PickedFile[]> {
  const result = await DocumentPicker.getDocumentAsync({
    multiple: true,
    copyToCacheDirectory: false,
    type: "*/*",
  });
  if (result.canceled) return [];
  return result.assets.map((a) => ({ uri: a.uri, name: a.name, size: a.size ?? null }));
}

/** Asks before sending to a device whose name is not verified. */
export function confirmUnpaired(name: string): Promise<boolean> {
  return new Promise((resolve) =>
    Alert.alert(
      `Send to ${name} without pairing?`,
      "Its name is not verified, so make sure it is the device you mean. Pairing first lets you send without this question.",
      [
        { text: "Cancel", style: "cancel", onPress: () => resolve(false) },
        { text: "Send", onPress: () => resolve(true) },
      ],
      { cancelable: true, onDismiss: () => resolve(false) },
    ),
  );
}
