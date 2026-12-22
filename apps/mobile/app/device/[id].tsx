import { isTerminal, newestFirst } from "@xshare/types";
import { router, Stack, useLocalSearchParams } from "expo-router";
import { useState } from "react";
import { Alert, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { confirmUnpaired, pickFiles } from "../../src/sending";
import { type PickedFile, XShareCore } from "../../modules/xshare-core";
import { bytes, deviceName, platformName } from "../../src/format";
import { radius, space, type Theme, type, useStyles, useTheme } from "../../src/theme";
import { TransferCard } from "../../src/TransferCard";
import { TransferRow } from "../../src/TransferRow";
import { Avatar } from "../../src/Avatar";
import { FileThumb } from "../../src/FileThumb";
import { Button, IconButton, Section, Warning } from "../../src/ui";
import { useXShare } from "../../src/XShareProvider";
import { Folder, FolderPlus, History, Images, Link2, Plus, Send, X } from "lucide-react-native";
import { Icon, PlatformIcon } from "../../src/icons";

type Tab = "active" | "send" | "receive";

export default function DeviceScreen() {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const { id } = useLocalSearchParams<{ id: string }>();
  const { snap, attempt, beginPairing, refresh, notify, seen } = useXShare();
  const [files, setFiles] = useState<PickedFile[]>([]);
  const [sending, setSending] = useState(false);
  const [tab, setTab] = useState<Tab | null>(null);
  const insets = useSafeAreaInsets();
  const live = snap?.devices.find((d) => d.id === id);
  // A device that stops announcing keeps its page, shown as not reachable.
  const last = seen[id];
  const device = live ?? (last ? { ...last, endpoint: null } : undefined);

  if (!snap || !device) {
    return (
      <View style={styles.center}>
        <Text style={styles.body}>This device is no longer listed.</Text>
        <Button label="Back" tone="quiet" onPress={() => router.back()} />
      </View>
    );
  }

  const name = deviceName(device);
  const trusted = device.trust === "trusted";
  const reachable = !!device.endpoint && device.endpoint.addresses.length > 0;
  const history = newestFirst(snap.transfers.filter((t) => t.peer?.id === device.id));
  const finished = history.filter((t) => isTerminal(t.state));
  const total = files.reduce((n, f) => n + (f.size ?? 0), 0);

  const add = async (pick: () => Promise<PickedFile[]>) => {
    const picked = await attempt(pick);
    if (picked && picked.length > 0) {
      setFiles((cur) => {
        const known = new Set(cur.map((f) => `${f.uri}|${f.name}`));
        return [...cur, ...picked.filter((f) => !known.has(`${f.uri}|${f.name}`))];
      });
    }
  };
  // A picked folder shows as one line, not one per file inside.
  const groups = groupPicked(files);

  const send = async () => {
    if (!trusted && !(await confirmUnpaired(name))) return;
    setSending(true);
    const transferId = await attempt(() =>
      XShareCore.sendFiles(
        device.id,
        files.map((f) => f.uri),
        !trusted,
        files.map((f) => f.name),
      ),
    );
    setSending(false);
    if (transferId) {
      setFiles([]);
      notify("info", `Waiting for ${name} to accept…`);
      void refresh();
    }
  };

  const forget = () =>
    Alert.alert(
      `Forget ${name}?`,
      "You will need to pair again before sending without a warning.",
      [
        { text: "Cancel", style: "cancel" },
        {
          text: "Forget",
          style: "destructive",
          onPress: () =>
            void attempt(async () => {
              await XShareCore.forgetDevice(device.id);
              return true;
            }).then((forgotten) => {
              void refresh();
              if (forgotten && router.canGoBack()) router.back();
            }),
        },
      ],
    );

  const active = history.filter((t) => !isTerminal(t.state));
  const sentList = finished.filter((t) => t.direction === "send");
  const receivedList = finished.filter((t) => t.direction === "receive");
  const tabs: { key: Tab; label: string; count: number }[] = [
    { key: "active", label: "In progress", count: active.length },
    { key: "send", label: "Sent", count: sentList.length },
    { key: "receive", label: "Received", count: receivedList.length },
  ];
  // Show what's running when something is, otherwise the chosen tab.
  const current: Tab = tab ?? (active.length > 0 ? "active" : "receive");
  const list = current === "send" ? sentList : receivedList;

  const clearHistory = () =>
    Alert.alert(
      "Clear history with this device?",
      `XShare forgets what you sent to and received from ${name}. Your files stay where they are.`,
      [
        { text: "Keep it", style: "cancel" },
        {
          text: "Clear history",
          style: "destructive",
          onPress: () =>
            void attempt(() => XShareCore.forgetHistory(device.id)).then(() => refresh()),
        },
      ],
    );

  return (
    <View style={styles.screen}>
      <Stack.Screen options={{ title: name }} />
      <ScrollView contentContainerStyle={styles.page}>
        <View style={styles.card}>
          <View style={styles.nameRow}>
            <Avatar id={device.id} label={name} size={48} />
            <View style={styles.flex}>
              <Text style={styles.name} numberOfLines={2}>
                {name}
              </Text>
              <View style={styles.meta}>
                <PlatformIcon platform={device.platform} size={14} />
                <Text style={styles.body}>
                  {platformName(device.platform)} · {trusted ? "Paired" : "Not paired"}
                </Text>
              </View>
            </View>
          </View>
          {!reachable ? (
            <Warning>Not reachable right now. Open XShare on it and join the same Wi-Fi.</Warning>
          ) : null}
          <View style={styles.cardActions}>
            {!trusted ? (
              <Button
                label="Pair"
                icon={Link2}
                onPress={() => void beginPairing(device.id)}
                disabled={!reachable}
              />
            ) : null}
            {finished.length > 0 ? (
              <Button label="Clear history" icon={History} tone="quiet" onPress={clearHistory} />
            ) : null}
            {trusted ? <Button label="Forget this device" tone="danger" onPress={forget} /> : null}
          </View>
        </View>

        <View style={styles.tabs} accessibilityRole="tablist">
          {tabs.map((x) => {
            const on = x.key === current;
            return (
              <Pressable
                key={x.key}
                onPress={() => setTab(x.key)}
                accessibilityRole="tab"
                accessibilityState={{ selected: on }}
                style={[styles.tab, on && styles.tabOn]}
              >
                <Text style={[styles.tabText, on && styles.tabTextOn]} numberOfLines={1}>
                  {x.label}
                  {x.count > 0 ? ` ${x.count}` : ""}
                </Text>
              </Pressable>
            );
          })}
        </View>

        {current === "active" ? (
          active.length > 0 ? (
            active.map((t) => <TransferCard key={t.id} transfer={t} />)
          ) : (
            <Text style={styles.empty}>Nothing in progress.</Text>
          )
        ) : list.length > 0 ? (
          <Section>
            {list.map((t, i) => (
              <TransferRow key={t.id} transfer={t} showPeer={false} last={i === list.length - 1} />
            ))}
          </Section>
        ) : (
          <Text style={styles.empty}>
            {current === "send"
              ? `Nothing sent to ${name} yet.`
              : `Nothing received from ${name} yet.`}
          </Text>
        )}
      </ScrollView>

      <View style={[styles.sendBar, { paddingBottom: insets.bottom + space(1.5) }]}>
        {groups.length > 0 ? (
          <ScrollView style={styles.picked}>
            {groups.map((g) => (
              <View key={g.key} style={styles.pickedRow}>
                {g.folder ? (
                  <View style={styles.folderThumb}>
                    <Icon as={Folder} size={16} color={t.colors.accent} />
                  </View>
                ) : (
                  <FileThumb name={g.name} location={g.files[0]?.uri} size={32} />
                )}
                <Text style={styles.pickedName} numberOfLines={1} ellipsizeMode="middle">
                  {g.name}
                </Text>
                <Text style={styles.body}>
                  {g.folder
                    ? `${g.files.length} ${g.files.length === 1 ? "file" : "files"} · `
                    : ""}
                  {bytes(g.size)}
                </Text>
                <IconButton
                  icon={X}
                  accessibilityLabel={`Remove ${g.name}`}
                  onPress={() => setFiles((cur) => cur.filter((f) => !g.files.includes(f)))}
                />
              </View>
            ))}
          </ScrollView>
        ) : null}
        <View style={styles.sendRow}>
          <IconButton
            icon={Images}
            accessibilityLabel="Add photos and videos"
            onPress={() => void add(XShareCore.pickMedia)}
          />
          <IconButton
            icon={Plus}
            accessibilityLabel="Add files"
            onPress={() => void add(pickFiles)}
          />
          <IconButton
            icon={FolderPlus}
            accessibilityLabel="Add a folder"
            onPress={() => void add(XShareCore.pickFolderToSend)}
          />
          <Button
            label={sending ? "Starting…" : files.length === 0 ? "Send" : `Send · ${bytes(total)}`}
            icon={Send}
            disabled={files.length === 0 || sending || !reachable}
            onPress={() => void send()}
            style={styles.flex}
          />
        </View>
      </View>
    </View>
  );
}

interface PickedGroup {
  key: string;
  name: string;
  folder: boolean;
  files: PickedFile[];
  size: number;
}

/** Loose files one by one; files inside a picked folder together under its name. */
function groupPicked(files: PickedFile[]): PickedGroup[] {
  const out: PickedGroup[] = [];
  const byFolder = new Map<string, PickedGroup>();
  files.forEach((f, i) => {
    const slash = f.name.indexOf("/");
    if (slash < 0) {
      out.push({
        key: `${f.uri}-${i}`,
        name: f.name,
        folder: false,
        files: [f],
        size: f.size ?? 0,
      });
      return;
    }
    const top = f.name.slice(0, slash);
    let g = byFolder.get(top);
    if (!g) {
      g = { key: `folder-${top}`, name: top, folder: true, files: [], size: 0 };
      byFolder.set(top, g);
      out.push(g);
    }
    g.files.push(f);
    g.size += f.size ?? 0;
  });
  return out;
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    screen: { flex: 1 },
    page: { padding: space(2), gap: space(2), paddingBottom: space(4) },
    meta: { flexDirection: "row", alignItems: "center", gap: 4, marginTop: 2 },
    cardActions: { flexDirection: "row", flexWrap: "wrap", gap: space(1), marginTop: space(0.5) },
    tabs: { flexDirection: "row", gap: space(1) },
    tab: {
      flex: 1,
      minHeight: 40,
      borderRadius: 20,
      borderWidth: 1,
      borderColor: t.colors.border,
      alignItems: "center",
      justifyContent: "center",
      paddingHorizontal: space(1),
    },
    tabOn: { backgroundColor: t.colors.accent, borderColor: t.colors.accent },
    tabText: { fontSize: type.small, fontWeight: "600", color: t.colors.text },
    tabTextOn: { color: t.colors.onAccent },
    empty: {
      fontSize: type.body,
      color: t.colors.textSoft,
      textAlign: "center",
      paddingVertical: space(4),
    },
    sendBar: {
      borderTopWidth: StyleSheet.hairlineWidth,
      borderTopColor: t.colors.border,
      backgroundColor: t.colors.surface,
      paddingHorizontal: space(2),
      paddingTop: space(1.5),
      gap: space(1),
    },
    picked: { maxHeight: 180, gap: space(0.5) },
    pickedRow: { flexDirection: "row", alignItems: "center", gap: space(1) },
    pickedName: { flex: 1, fontSize: type.body, color: t.colors.text },
    folderThumb: {
      width: 32,
      height: 32,
      borderRadius: 8,
      backgroundColor: t.colors.surfaceRaised,
      alignItems: "center",
      justifyContent: "center",
    },
    center: { flex: 1, alignItems: "center", justifyContent: "center", gap: space(2) },
    card: {
      backgroundColor: t.colors.surface,
      borderRadius: radius.panel,
      padding: space(2),
      gap: space(1),
    },
    nameRow: { flexDirection: "row", alignItems: "center", gap: space(1.5) },
    name: { fontSize: type.title, fontWeight: "700", color: t.colors.text },
    body: { fontSize: type.body, color: t.colors.textSoft, lineHeight: 21 },
    sendRow: { flexDirection: "row", gap: space(1), alignItems: "center" },
    flex: { flex: 1 },
  });
