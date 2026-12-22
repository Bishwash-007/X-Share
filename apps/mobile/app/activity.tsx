import { isTerminal, newestFirst, type TransferSnapshot } from "@xshare/types";
import { useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { Inbox } from "lucide-react-native";
import { daysAgo } from "../src/format";
import { Icon, ICON } from "../src/icons";
import { space, type Theme, type, useStyles, useTheme } from "../src/theme";
import { TransferCard } from "../src/TransferCard";
import { TransferRow } from "../src/TransferRow";
import { Section } from "../src/ui";
import { useXShare } from "../src/XShareProvider";

type Filter = "all" | "receive" | "send";
const FILTERS: { key: Filter; label: string }[] = [
  { key: "all", label: "All" },
  { key: "receive", label: "Received" },
  { key: "send", label: "Sent" },
];

/** Finished transfers by the day they ended: Today, Yesterday, Earlier. */
function byDay(list: TransferSnapshot[]) {
  const days = [
    { title: "Today", timeOnly: true, items: [] as TransferSnapshot[] },
    { title: "Yesterday", timeOnly: true, items: [] as TransferSnapshot[] },
    { title: "Earlier", timeOnly: false, items: [] as TransferSnapshot[] },
  ];
  for (const t of newestFirst(list)) {
    const d = t.endedAtMs === undefined ? 2 : Math.min(2, Math.max(0, daysAgo(t.endedAtMs)));
    days[d]!.items.push(t);
  }
  return days.filter((d) => d.items.length > 0);
}

export default function ActivityScreen() {
  const { theme: t } = useTheme();
  const styles = useStyles(makeStyles);
  const { snap } = useXShare();
  const [filter, setFilter] = useState<Filter>("all");
  const all = snap?.transfers ?? [];
  const shown = filter === "all" ? all : all.filter((x) => x.direction === filter);
  const active = newestFirst(shown.filter((x) => !isTerminal(x.state)));
  const days = byDay(shown.filter((x) => isTerminal(x.state)));

  const empty =
    filter === "receive"
      ? "Nothing received yet. Keep XShare open and visible to receive files."
      : filter === "send"
        ? "Nothing sent yet. Choose a device on the home screen to send files."
        : "Nothing sent or received yet. Choose a device to send files, or keep XShare open to receive them.";

  return (
    <ScrollView contentContainerStyle={styles.page}>
      <View style={styles.chips} accessibilityRole="tablist">
        {FILTERS.map((f) => {
          const on = f.key === filter;
          return (
            <Pressable
              key={f.key}
              onPress={() => setFilter(f.key)}
              accessibilityRole="tab"
              accessibilityState={{ selected: on }}
              style={[styles.chip, on && styles.chipOn]}
            >
              <Text style={[styles.chipText, on && styles.chipTextOn]}>{f.label}</Text>
            </Pressable>
          );
        })}
      </View>

      {active.length > 0 ? (
        <View style={styles.block}>
          <Text style={styles.heading} accessibilityRole="header">
            In progress
          </Text>
          {active.map((x) => (
            <TransferCard key={x.id} transfer={x} />
          ))}
          <Text style={styles.note}>Keep XShare open until these finish.</Text>
        </View>
      ) : null}

      {days.map((d) => (
        <Section key={d.title} title={d.title}>
          {d.items.map((x, i) => (
            <TransferRow
              key={x.id}
              transfer={x}
              timeOnly={d.timeOnly}
              last={i === d.items.length - 1}
            />
          ))}
        </Section>
      ))}

      {shown.length === 0 ? (
        <View style={styles.empty}>
          <Icon as={Inbox} size={ICON.empty} color={t.colors.textSoft} />
          <Text style={styles.emptyText}>{empty}</Text>
        </View>
      ) : null}
    </ScrollView>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    page: { padding: space(2), gap: space(3), paddingBottom: space(10) },
    chips: { flexDirection: "row", gap: space(1) },
    chip: {
      minHeight: 40,
      paddingHorizontal: space(2),
      borderRadius: 20,
      borderWidth: 1,
      borderColor: t.colors.border,
      justifyContent: "center",
    },
    chipOn: { backgroundColor: t.colors.accent, borderColor: t.colors.accent },
    chipText: { fontSize: type.body, fontWeight: "600", color: t.colors.text },
    chipTextOn: { color: t.colors.onAccent },
    block: { gap: space(1) },
    heading: {
      fontSize: type.small,
      fontWeight: "600",
      color: t.colors.textSoft,
      marginLeft: space(1),
    },
    note: { fontSize: type.small, color: t.colors.textSoft, marginLeft: space(1) },
    empty: {
      alignItems: "center",
      gap: space(1.5),
      paddingTop: space(6),
      paddingHorizontal: space(2),
    },
    emptyText: {
      fontSize: type.body,
      color: t.colors.textSoft,
      textAlign: "center",
      lineHeight: 22,
    },
  });
