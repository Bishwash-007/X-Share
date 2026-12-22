import { useState } from "react";
import { Image, StyleSheet, View } from "react-native";
import { fileIcon, isImage } from "./fileKind";
import { Icon } from "./icons";
import { type Theme, useStyles, useTheme } from "./theme";

/**
 * A photo's thumbnail when this phone knows where the file is, otherwise an
 * icon for the file's type.
 */
export function FileThumb(props: { name: string; location?: string | undefined; size: number }) {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const [broken, setBroken] = useState(false);
  const box = { width: props.size, height: props.size, borderRadius: props.size / 4 };
  const uri = props.location;
  const photo = !!uri && !broken && isImage(props.name);
  return (
    <View style={[styles.box, box]}>
      {photo ? (
        <Image
          source={{ uri: uri.startsWith("/") ? `file://${uri}` : uri }}
          style={[StyleSheet.absoluteFill, box]}
          resizeMode="cover"
          onError={() => setBroken(true)}
          accessibilityIgnoresInvertColors
        />
      ) : (
        <Icon as={fileIcon(props.name)} size={props.size * 0.5} color={t.colors.accent} />
      )}
    </View>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    box: {
      backgroundColor: t.colors.surfaceRaised,
      alignItems: "center",
      justifyContent: "center",
      overflow: "hidden",
    },
  });
