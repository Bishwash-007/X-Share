import type { TransferSnapshot } from "@xshare/types";
import { useEffect, useState } from "react";
import { StyleSheet, Text, View } from "react-native";
import { ExternalLink, FolderOpen, Share2 } from "lucide-react-native";
import { XShareCore } from "../modules/xshare-core";
import { bytes } from "./format";
import { fileIcon } from "./fileKind";
import { Icon, ICON } from "./icons";
import { space, type Theme, type, useStyles, useTheme } from "./theme";
import { IconButton } from "./ui";
import { useXShare } from "./XShareProvider";

interface Located {
  name: string;
  size: number | null;
  uri: string;
}

/**
 * The files of a received transfer that this phone knows the place of, each
 * with Open, Share and Show folder, or "Moved or deleted" when it's gone.
 */
export function FileActions({ t }: { t: TransferSnapshot }) {
  const styles = useStyles(makeStyles);
  const { saved } = useXShare();
  const fromHistory: Located[] = t.files.flatMap((f) =>
    f.location ? [{ name: f.name, size: f.size, uri: f.location }] : [],
  );
  // Before history has the locations, use what this session saved.
  const located: Located[] =
    fromHistory.length > 0
      ? fromHistory
      : (saved[t.id] ?? []).map((f) => ({ name: f.name, size: null, uri: f.uri }));

  if (t.direction !== "receive" || t.state !== "completed") return null;
  if (located.length === 0) {
    return <Text style={styles.detail}>Saved. Find it in your Files app.</Text>;
  }
  return (
    <View style={styles.list}>
      {located.map((f) => (
        <FileRow key={f.uri} file={f} />
      ))}
    </View>
  );
}

function FileRow({ file }: { file: Located }) {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const { notify } = useXShare();
  const [exists, setExists] = useState<boolean | null>(null);

  useEffect(() => {
    let live = true;
    XShareCore.fileExists(file.uri).then(
      (yes) => live && setExists(yes),
      () => live && setExists(true),
    );
    return () => {
      live = false;
    };
  }, [file.uri]);

  const showFolder = () => {
    const shown = XShareCore.showFolder(file.uri);
    if (!shown.opened) {
      notify("info", `Your Files app can't open folders directly. Look in ${shown.folder}.`);
    }
  };

  return (
    <View style={styles.file} accessible={false}>
      <Icon as={fileIcon(file.name)} size={ICON.inline} color={t.colors.textSoft} />
      <View style={styles.text}>
        <Text style={styles.name} numberOfLines={1} ellipsizeMode="middle">
          {file.name}
        </Text>
        <Text style={styles.detail}>
          {exists === false ? "Moved or deleted" : file.size !== null ? bytes(file.size) : "Saved"}
        </Text>
      </View>
      {exists === false ? null : (
        <>
          <IconButton
            icon={ExternalLink}
            accessibilityLabel={`Open ${file.name}`}
            onPress={() => XShareCore.openFile(file.uri)}
          />
          <IconButton
            icon={Share2}
            accessibilityLabel={`Share ${file.name}`}
            onPress={() => XShareCore.shareFile(file.uri)}
          />
          <IconButton
            icon={FolderOpen}
            accessibilityLabel={`Show the folder of ${file.name}`}
            onPress={showFolder}
          />
        </>
      )}
    </View>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    list: { gap: 0 },
    file: { flexDirection: "row", alignItems: "center", gap: space(1), minHeight: 48 },
    text: { flex: 1, minWidth: 0 },
    name: { fontSize: type.body, color: t.colors.text },
    detail: { fontSize: type.small, color: t.colors.textSoft, lineHeight: 18 },
  });
