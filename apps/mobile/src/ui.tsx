import type { LucideIcon } from "lucide-react-native";
import type { ReactNode } from "react";
import { Icon, ICON } from "./icons";
import { Pressable, StyleSheet, Text, View, type ViewStyle } from "react-native";
import { radius, space, type Theme, type, useStyles, useTheme } from "./theme";

type Tone = "primary" | "quiet" | "danger";

export function Button(props: {
  label: string;
  onPress: () => void;
  tone?: Tone;
  disabled?: boolean;
  style?: ViewStyle;
  /** Shown left of the label, in the tone's colour. */
  icon?: LucideIcon;
  /** Spoken instead of the label when the label alone is ambiguous ("Open"). */
  accessibilityLabel?: string;
}) {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const tone = props.tone ?? "primary";
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.accessibilityLabel}
      accessibilityState={{ disabled: !!props.disabled }}
      onPress={props.onPress}
      disabled={props.disabled}
      style={({ pressed }) => [
        styles.button,
        tone === "primary" && styles.primary,
        tone === "quiet" && styles.quiet,
        tone === "danger" && styles.danger,
        pressed && styles.pressed,
        props.disabled && styles.disabled,
        props.style,
      ]}
    >
      {props.icon ? (
        <Icon
          as={props.icon}
          size={ICON.button}
          color={
            tone === "primary"
              ? t.colors.onAccent
              : tone === "danger"
                ? t.colors.danger
                : t.colors.accent
          }
        />
      ) : null}
      <Text
        style={[
          styles.buttonText,
          tone === "primary" && { color: t.colors.onAccent },
          tone !== "primary" && { color: t.colors.text },
        ]}
      >
        {props.label}
      </Text>
    </Pressable>
  );
}

/** A titled group of rows on a white panel. */
export function Section(props: { title?: string; children: ReactNode; footer?: string }) {
  const styles = useStyles(makeStyles);
  return (
    <View style={styles.section}>
      {props.title ? <Text style={styles.sectionTitle}>{props.title}</Text> : null}
      <View style={styles.panel}>{props.children}</View>
      {props.footer ? <Text style={styles.footer}>{props.footer}</Text> : null}
    </View>
  );
}

/** A button that is only an icon. The label is what screen readers say, so it is required. */
export function IconButton(props: {
  icon: LucideIcon;
  accessibilityLabel: string;
  onPress?: () => void;
}) {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.accessibilityLabel}
      onPress={props.onPress}
      hitSlop={8}
      style={({ pressed }) => [styles.iconButton, pressed && styles.pressed]}
    >
      <Icon as={props.icon} size={22} color={t.colors.text} />
    </Pressable>
  );
}

export function Row(props: {
  title: string;
  /** An icon or glyph before the text. */
  leading?: ReactNode;
  /** Where a too-long title is cut ("middle" keeps both ends of a folder path). */
  titleEllipsize?: "tail" | "middle";
  detail?: string;
  trailing?: ReactNode;
  onPress?: () => void;
  last?: boolean;
  accessibilityLabel?: string;
}) {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const body = (
    <View style={[styles.row, !props.last && styles.rowRule]}>
      {props.leading}
      <View style={styles.rowText}>
        <Text
          style={styles.rowTitle}
          numberOfLines={1}
          ellipsizeMode={props.titleEllipsize ?? "tail"}
        >
          {props.title}
        </Text>
        {props.detail ? (
          <Text style={styles.rowDetail} numberOfLines={2}>
            {props.detail}
          </Text>
        ) : null}
      </View>
      {props.trailing}
    </View>
  );
  if (!props.onPress) return body;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.accessibilityLabel ?? props.title}
      onPress={props.onPress}
      style={({ pressed }) => pressed && { backgroundColor: t.colors.background }}
    >
      {body}
    </Pressable>
  );
}

export function Badge(props: { text: string; tone?: "ok" | "warn" | "plain" }) {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const tone = props.tone ?? "plain";
  return (
    <Text
      style={[
        styles.badge,
        tone === "ok" && { color: t.colors.text, borderColor: t.colors.success },
        tone === "warn" && {
          color: t.colors.warningText,
          backgroundColor: t.colors.warningBg,
          borderColor: t.colors.warningBg,
        },
      ]}
    >
      {props.text}
    </Text>
  );
}

export function Progress(props: { value: number }) {
  const styles = useStyles(makeStyles);
  return (
    <View
      style={styles.track}
      accessibilityRole="progressbar"
      accessibilityValue={{ min: 0, max: 100, now: Math.round(props.value * 100) }}
    >
      <View style={[styles.fill, { width: `${Math.round(props.value * 100)}%` }]} />
    </View>
  );
}

export function Warning(props: { children: ReactNode }) {
  const styles = useStyles(makeStyles);
  return (
    <View style={styles.warning}>
      <Text style={styles.warningText}>{props.children}</Text>
    </View>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    button: {
      minHeight: 44,
      paddingHorizontal: space(2),
      borderRadius: radius.control,
      alignItems: "center",
      justifyContent: "center",
      flexDirection: "row",
      gap: space(1),
    },
    iconButton: { minWidth: 44, minHeight: 44, alignItems: "center", justifyContent: "center" },
    primary: { backgroundColor: t.colors.accent },
    quiet: { backgroundColor: "transparent" },
    danger: { backgroundColor: "transparent" },
    pressed: { opacity: 0.75 },
    disabled: { opacity: 0.4 },
    buttonText: { fontSize: type.body, fontWeight: "600" },
    section: { gap: space(1) },
    sectionTitle: {
      fontSize: type.small,
      fontWeight: "600",
      color: t.colors.textSoft,
      marginLeft: space(1),
    },
    panel: {
      backgroundColor: t.colors.surface,
      borderRadius: radius.panel,
      overflow: "hidden",
    },
    footer: { fontSize: type.small, color: t.colors.textSoft, marginHorizontal: space(1) },
    row: {
      minHeight: 56,
      paddingHorizontal: space(2),
      paddingVertical: space(1.5),
      flexDirection: "row",
      alignItems: "center",
      gap: space(1.5),
    },
    rowRule: { borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: t.colors.border },
    rowText: { flex: 1, gap: 2 },
    rowTitle: { fontSize: type.body, color: t.colors.text, fontWeight: "500" },
    rowDetail: { fontSize: type.small, color: t.colors.textSoft },
    badge: {
      fontSize: 12,
      fontWeight: "600",
      color: t.colors.textSoft,
      borderWidth: 1,
      borderColor: t.colors.border,
      borderRadius: 999,
      paddingHorizontal: space(1),
      paddingVertical: 2,
      overflow: "hidden",
    },
    track: { height: 6, borderRadius: 3, backgroundColor: t.colors.background, overflow: "hidden" },
    fill: { height: 6, backgroundColor: t.colors.accent },
    warning: {
      backgroundColor: t.colors.warningBg,
      borderRadius: radius.control,
      padding: space(1.5),
    },
    warningText: { color: t.colors.warningText, fontSize: type.small, lineHeight: 18 },
  });
