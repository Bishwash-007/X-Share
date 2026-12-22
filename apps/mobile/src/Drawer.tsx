import { themeName } from "@xshare/design-system";
import { router, type Href } from "expo-router";
import { useEffect, useState, type ReactNode } from "react";
import {
  Alert,
  Animated,
  Modal,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  useWindowDimensions,
  View,
} from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import {
  ArrowDownUp,
  Check,
  ChevronRight,
  Folder,
  History,
  Palette,
  Pencil,
  QrCode,
  RotateCcw,
} from "lucide-react-native";
import type { LucideIcon } from "lucide-react-native";
import { XShareCore } from "../modules/xshare-core";
import { Avatar } from "./Avatar";
import { deviceName } from "./format";
import { Icon, ICON } from "./icons";
import { useReduceMotion } from "./Radar";
import { radius, space, type Theme, type, useStyles, useTheme } from "./theme";
import { IconButton } from "./ui";
import { useXShare } from "./XShareProvider";

/** The menu that slides in from the left when the XShare title is tapped. */
export function Drawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { theme: t, choice } = useTheme();
  const styles = useStyles(makeStyles);
  const { snap, settings, setSettings, setSnap, attempt, notify, refresh } = useXShare();
  const insets = useSafeAreaInsets();
  const { width } = useWindowDimensions();
  const panel = Math.min(320, width * 0.86);
  const reduce = useReduceMotion();
  const [x] = useState(() => new Animated.Value(-panel));
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");

  useEffect(() => {
    if (!open) return;
    // Settings may have changed elsewhere (e.g. the folder was deleted).
    setSettings(XShareCore.getSettings());
    if (reduce) {
      x.setValue(0);
      return;
    }
    x.setValue(-panel);
    Animated.timing(x, { toValue: 0, duration: 200, useNativeDriver: true }).start();
  }, [open, reduce, panel, x, setSettings]);

  if (!snap) return null;
  const paired = snap.devices.filter((d) => d.trust === "trusted");
  const folder = settings.saveFolder;

  const go = (href: Href) => {
    onClose();
    router.push(href);
  };

  const saveName = async () => {
    const trimmed = name.trim();
    if (!trimmed || trimmed === settings.displayName) return setNaming(false);
    const next = await attempt(() => XShareCore.setDisplayName(trimmed));
    if (next) {
      setSnap(next);
      setSettings(XShareCore.getSettings());
      setNaming(false);
    }
  };

  const pickFolder = async () => {
    const chosen = await attempt(() => XShareCore.pickSaveFolder());
    if (chosen) setSettings(XShareCore.getSettings());
  };

  const resetFolder = async () => {
    await attempt(() => XShareCore.resetSaveFolder());
    setSettings(XShareCore.getSettings());
  };

  const clearHistory = () =>
    Alert.alert("Clear all transfer history?", "Your files stay where they are.", [
      { text: "Keep it", style: "cancel" },
      {
        text: "Clear history",
        style: "destructive",
        onPress: () =>
          void attempt(() => XShareCore.clearHistory()).then(async () => {
            await refresh();
            notify("success", "Transfer history cleared.");
          }),
      },
    ]);

  return (
    <Modal visible={open} transparent animationType="none" onRequestClose={onClose}>
      <View style={styles.root}>
        <Pressable
          style={styles.scrim}
          onPress={onClose}
          accessibilityRole="button"
          accessibilityLabel="Close menu"
        />
        <Animated.View
          style={[
            styles.panel,
            { width: panel, paddingTop: insets.top + space(2), transform: [{ translateX: x }] },
          ]}
          accessibilityViewIsModal
        >
          <ScrollView
            contentContainerStyle={{ paddingBottom: insets.bottom + space(3) }}
            keyboardShouldPersistTaps="handled"
          >
            <View style={styles.me}>
              <Avatar id={snap.local.id} label={snap.local.displayName} size={56} />
              {naming ? (
                <View style={styles.nameRow}>
                  <TextInput
                    style={styles.input}
                    value={name}
                    onChangeText={setName}
                    maxLength={64}
                    autoFocus
                    onSubmitEditing={() => void saveName()}
                    accessibilityLabel="Device name"
                  />
                  <IconButton
                    icon={Check}
                    accessibilityLabel="Save name"
                    onPress={() => void saveName()}
                  />
                </View>
              ) : (
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel={`Rename ${snap.local.displayName}`}
                  onPress={() => {
                    setName(settings.displayName);
                    setNaming(true);
                  }}
                  style={styles.nameRow}
                >
                  <Text style={styles.meName} numberOfLines={2}>
                    {snap.local.displayName}
                  </Text>
                  <Icon as={Pencil} size={ICON.inline} color={t.colors.textSoft} />
                </Pressable>
              )}
            </View>

            <Item icon={QrCode} label="Show my code" onPress={() => go("/my-code")} />
            <Item icon={ArrowDownUp} label="Transfers" onPress={() => go("/activity")} />

            <Text style={styles.heading}>Save received files to</Text>
            <Item
              icon={Folder}
              label={folder.custom && !folder.available ? "Downloads/XShare" : folder.label}
              onPress={() => void pickFolder()}
              accessibilityHint="Choose another folder"
            />
            {folder.custom && !folder.available ? (
              <Text style={styles.warn}>Your chosen folder is gone. Tap to choose another.</Text>
            ) : null}
            {folder.custom ? (
              <Item
                icon={RotateCcw}
                label="Use Downloads/XShare"
                onPress={() => void resetFolder()}
              />
            ) : null}

            <Text style={styles.heading}>Paired devices</Text>
            {paired.length === 0 ? (
              <Text style={styles.none}>None yet</Text>
            ) : (
              paired.map((d) => (
                <Item
                  key={d.id}
                  leading={<Avatar id={d.id} label={deviceName(d)} size={32} />}
                  label={deviceName(d)}
                  onPress={() => go({ pathname: "/device/[id]", params: { id: d.id } })}
                />
              ))
            )}

            <View style={styles.rule} />
            <Item
              icon={Palette}
              label="Theme"
              detail={themeName(choice)}
              onPress={() => go("/appearance")}
            />
            <Item icon={History} label="Clear transfer history" onPress={clearHistory} />
          </ScrollView>
        </Animated.View>
      </View>
    </Modal>
  );
}

/** One row of the menu. */
function Item(props: {
  icon?: LucideIcon;
  leading?: ReactNode;
  label: string;
  detail?: string;
  accessibilityHint?: string;
  onPress: () => void;
}) {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.detail ? `${props.label}, ${props.detail}` : props.label}
      accessibilityHint={props.accessibilityHint}
      onPress={props.onPress}
      style={({ pressed }) => [styles.item, pressed && styles.pressed]}
    >
      {props.leading ??
        (props.icon ? <Icon as={props.icon} size={ICON.row} color={t.colors.accent} /> : null)}
      <Text style={styles.itemLabel} numberOfLines={1}>
        {props.label}
      </Text>
      {props.detail ? <Text style={styles.itemDetail}>{props.detail}</Text> : null}
      <Icon as={ChevronRight} size={ICON.inline} color={t.colors.textSoft} />
    </Pressable>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    root: { flex: 1, flexDirection: "row" },
    scrim: { ...StyleSheet.absoluteFill, backgroundColor: "rgba(0,0,0,0.45)" },
    panel: {
      height: "100%",
      backgroundColor: t.colors.surface,
      borderRightWidth: StyleSheet.hairlineWidth,
      borderRightColor: t.colors.border,
    },
    me: { paddingHorizontal: space(2), paddingBottom: space(2), gap: space(0.75) },
    meName: { flexShrink: 1, fontSize: type.title, fontWeight: "700", color: t.colors.text },
    nameRow: {
      flexDirection: "row",
      alignItems: "center",
      gap: space(1),
      marginTop: space(1),
      minHeight: 44,
    },
    input: {
      flex: 1,
      minHeight: 44,
      borderWidth: 1,
      borderColor: t.colors.border,
      borderRadius: radius.control,
      paddingHorizontal: space(1.5),
      fontSize: type.body,
      color: t.colors.text,
    },
    warn: {
      fontSize: type.small,
      color: t.colors.text,
      paddingHorizontal: space(2),
      paddingBottom: space(1),
    },
    heading: {
      fontSize: type.small,
      fontWeight: "600",
      color: t.colors.textSoft,
      paddingHorizontal: space(2),
      paddingTop: space(2.5),
      paddingBottom: space(0.5),
    },
    none: { fontSize: type.small, color: t.colors.textSoft, paddingHorizontal: space(2) },
    rule: {
      height: StyleSheet.hairlineWidth,
      backgroundColor: t.colors.border,
      marginVertical: space(1.5),
    },
    item: {
      flexDirection: "row",
      alignItems: "center",
      gap: space(1.5),
      minHeight: 52,
      paddingHorizontal: space(2),
    },
    pressed: { backgroundColor: t.colors.surfaceRaised },
    itemLabel: { flex: 1, fontSize: type.body, color: t.colors.text },
    itemDetail: { fontSize: type.small, color: t.colors.textSoft },
  });
