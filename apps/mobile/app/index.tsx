import type { DeviceSummary } from "@xshare/types";
import { isTerminal } from "@xshare/types";
import { router, Stack } from "expo-router";
import { useEffect, useState } from "react";
import {
  ActivityIndicator,
  Pressable,
  RefreshControl,
  ScrollView,
  StyleSheet,
  Switch,
  Text,
  View,
} from "react-native";
import { ArrowDownUp, ChevronRight, Menu, Plus, RefreshCw } from "lucide-react-native";
import { XShareCore } from "../modules/xshare-core";
import { Avatar } from "../src/Avatar";
import { Drawer } from "../src/Drawer";
import { deviceName, platformName } from "../src/format";
import { Icon, ICON, PlatformIcon } from "../src/icons";
import { Radar } from "../src/Radar";
import { radius, space, type Theme, type, useStyles, useTheme } from "../src/theme";
import { Button, IconButton } from "../src/ui";
import { useXShare } from "../src/XShareProvider";

const RADAR = 220;

export default function Home() {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const { snap, startError, retryStart, settings, setSettings, setSnap, attempt, refresh, shared } =
    useXShare();
  const [menu, setMenu] = useState(false);
  const [pulse, setPulse] = useState(0);
  const [searching, setSearching] = useState(false);

  /** Restarts the network search, replays the rings and re-reads devices. */
  const searchAgain = async () => {
    setPulse((n) => n + 1);
    setSearching(true);
    await attempt(() => XShareCore.refreshDiscovery());
    await refresh();
    setSearching(false);
  };

  // Files shared in from another app: choose where to send them.
  useEffect(() => {
    if (shared.length > 0) router.push("/share");
  }, [shared.length]);

  const header = (
    <Stack.Screen
      options={{
        headerTitle: () => (
          <Pressable
            onPress={() => setMenu(true)}
            accessibilityRole="button"
            accessibilityLabel="Open menu"
            hitSlop={8}
            style={styles.titleButton}
          >
            <Icon as={Menu} size={22} color={t.colors.text} />
            <Text style={styles.titleText}>XShare</Text>
          </Pressable>
        ),
        headerRight: () => (
          <View style={styles.headerActions}>
            <IconButton
              icon={RefreshCw}
              accessibilityLabel="Search again"
              onPress={() => void searchAgain()}
            />
            <IconButton
              icon={Plus}
              accessibilityLabel="Add a device"
              onPress={() => router.push("/add")}
            />
          </View>
        ),
      }}
    />
  );

  if (startError) {
    return (
      <View style={styles.center}>
        {header}
        <Text style={styles.heading}>XShare could not start</Text>
        <Text style={styles.muted}>{startError}</Text>
        <Button label="Try again" onPress={retryStart} />
      </View>
    );
  }
  if (!snap) {
    return (
      <View style={styles.center}>
        {header}
        <ActivityIndicator color={t.colors.accent} />
      </View>
    );
  }

  const busyWith = new Set(
    snap.transfers.filter((x) => !isTerminal(x.state)).flatMap((x) => (x.peer ? [x.peer.id] : [])),
  );
  const shown = snap.devices.filter((d) => d.trust !== "blocked");
  const nearby = shown.filter((d) => d.endpoint !== null || busyWith.has(d.id));
  // Paired devices that aren't here right now stay listed, dimmed.
  const away = shown.filter((d) => d.trust === "trusted" && !nearby.includes(d));
  const active = snap.transfers.filter((x) => !isTerminal(x.state)).length;

  const toggleVisible = async (on: boolean) => {
    const before = settings;
    setSettings({ ...settings, visible: on });
    const next = await attempt(() => XShareCore.setVisible(on));
    if (next) setSnap(next);
    else setSettings(before);
  };

  const open = (d: DeviceSummary) =>
    router.push({ pathname: "/device/[id]", params: { id: d.id } });

  return (
    <>
      {header}
      <Drawer open={menu} onClose={() => setMenu(false)} />
      <ScrollView
        contentContainerStyle={styles.page}
        refreshControl={
          <RefreshControl
            refreshing={searching}
            onRefresh={() => void searchAgain()}
            colors={[t.colors.accent]}
            progressBackgroundColor={t.colors.surface}
          />
        }
      >
        <View style={styles.hero}>
          <Radar size={RADAR} pulse={pulse}>
            <Avatar id={snap.local.id} label={snap.local.displayName} size={76} />
          </Radar>
          <Text style={styles.meName} numberOfLines={1}>
            {snap.local.displayName}
          </Text>
          <Text style={styles.muted}>Looking for devices on this Wi-Fi…</Text>
        </View>

        <View style={styles.visibleRow}>
          <View style={styles.flex}>
            <Text style={styles.visibleTitle}>
              {settings.visible ? "Visible to nearby devices" : "Hidden"}
            </Text>
            <Text style={styles.muted}>
              {settings.visible
                ? "Others can pair and send to you while XShare is open."
                : "Others can't find you or send to you."}
            </Text>
          </View>
          <Switch
            value={settings.visible}
            onValueChange={(on) => void toggleVisible(on)}
            trackColor={{ true: t.colors.accent, false: t.colors.border }}
            accessibilityLabel="Visible to nearby devices"
          />
        </View>

        {active > 0 ? (
          <Pressable
            accessibilityRole="button"
            onPress={() => router.push("/activity")}
            style={({ pressed }) => [styles.banner, pressed && styles.pressed]}
          >
            <Icon as={ArrowDownUp} size={ICON.row} color={t.colors.accent} />
            <Text style={styles.bannerText}>
              {active === 1 ? "1 transfer in progress" : `${active} transfers in progress`}
            </Text>
            <Icon as={ChevronRight} color={t.colors.textSoft} />
          </Pressable>
        ) : null}

        {nearby.length + away.length === 0 ? (
          <Text style={styles.empty}>
            No devices yet. Open XShare on another device, or tap + to add one.
          </Text>
        ) : (
          <View style={styles.grid}>
            {[...nearby, ...away].map((d) => {
              const here = nearby.includes(d);
              const paired = d.trust === "trusted";
              const name = deviceName(d);
              return (
                <Pressable
                  key={d.id}
                  accessibilityRole="button"
                  accessibilityLabel={`${name}, ${platformName(d.platform)}${paired ? ", paired" : ""}${here ? "" : ", not nearby"}`}
                  onPress={() => open(d)}
                  style={({ pressed }) => [styles.device, pressed && styles.pressed]}
                >
                  <Avatar id={d.id} label={name} size={60} dimmed={!here} />
                  <Text style={[styles.deviceName, !here && styles.away]} numberOfLines={2}>
                    {name}
                  </Text>
                  <View style={styles.deviceMeta}>
                    <PlatformIcon platform={d.platform} size={ICON.inline} />
                    <Text style={styles.metaText}>
                      {paired ? (here ? "Paired" : "Paired, away") : "Nearby"}
                    </Text>
                  </View>
                </Pressable>
              );
            })}
          </View>
        )}
      </ScrollView>
    </>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    page: { padding: space(2), gap: space(2.5), paddingBottom: space(10) },
    center: {
      flex: 1,
      alignItems: "center",
      justifyContent: "center",
      gap: space(2),
      padding: space(3),
    },
    headerActions: { flexDirection: "row", alignItems: "center", gap: space(0.5) },
    titleButton: { flexDirection: "row", alignItems: "center", gap: space(1), minHeight: 44 },
    titleText: { fontSize: type.title, fontWeight: "700", color: t.colors.text },
    heading: { fontSize: type.title, fontWeight: "700", color: t.colors.text },
    hero: { alignItems: "center", gap: space(0.5) },
    meName: {
      fontSize: type.display,
      fontWeight: "700",
      color: t.colors.text,
      marginTop: space(1),
    },
    muted: { fontSize: type.small, color: t.colors.textSoft, lineHeight: 18 },
    visibleRow: {
      flexDirection: "row",
      alignItems: "center",
      gap: space(2),
      padding: space(2),
      borderRadius: radius.panel,
      backgroundColor: t.colors.surface,
    },
    visibleTitle: { fontSize: type.body, fontWeight: "600", color: t.colors.text },
    flex: { flex: 1, gap: 2 },
    banner: {
      flexDirection: "row",
      alignItems: "center",
      gap: space(1.5),
      minHeight: 52,
      paddingHorizontal: space(2),
      borderRadius: radius.panel,
      backgroundColor: t.colors.surface,
      borderLeftWidth: 4,
      borderLeftColor: t.colors.accent,
    },
    bannerText: { flex: 1, fontSize: type.body, fontWeight: "600", color: t.colors.text },
    empty: {
      fontSize: type.body,
      color: t.colors.textSoft,
      textAlign: "center",
      lineHeight: 22,
      paddingHorizontal: space(3),
    },
    grid: { flexDirection: "row", flexWrap: "wrap", justifyContent: "center", gap: space(1) },
    device: {
      width: 104,
      alignItems: "center",
      gap: space(0.75),
      paddingVertical: space(1.5),
      borderRadius: radius.panel,
    },
    pressed: { backgroundColor: t.colors.surfaceRaised },
    deviceName: {
      fontSize: type.small,
      fontWeight: "600",
      color: t.colors.text,
      textAlign: "center",
    },
    away: { color: t.colors.textSoft },
    deviceMeta: { flexDirection: "row", alignItems: "center", gap: 4 },
    metaText: { fontSize: type.small, color: t.colors.textSoft },
  });
