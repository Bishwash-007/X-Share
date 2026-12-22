import { resolveTheme, THEME_CHOICES, themeName, type ThemeChoice } from "@xshare/design-system";
import { Check } from "lucide-react-native";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { Icon } from "../src/icons";
import { radius, space, type Theme, type, useStyles, useTheme } from "../src/theme";
import { Section } from "../src/ui";

/** Four squares of a theme's colours: background, surface, text, accent. */
function Swatch({ choice }: { choice: ThemeChoice }) {
  const styles = useStyles(makeStyles);
  const cells = (dark: boolean) => {
    const c = resolveTheme(choice, dark).colors;
    return [c.background, c.surface, c.text, c.accent];
  };
  // System shows light on the left half and dark on the right.
  const colours =
    choice === "system"
      ? [cells(false)[0], cells(true)[0], cells(false)[3], cells(true)[3]]
      : cells(false);
  return (
    <View style={styles.swatch}>
      {colours.map((c, i) => (
        <View key={i} style={[styles.cell, { backgroundColor: c }]} />
      ))}
    </View>
  );
}

export default function AppearanceScreen() {
  const { theme: t, choice, setChoice } = useTheme();
  const styles = useStyles(makeStyles);
  return (
    <ScrollView contentContainerStyle={styles.page}>
      <Section title="Theme" footer="System follows your phone's dark mode setting.">
        <View accessibilityRole="radiogroup" accessibilityLabel="Theme">
          {THEME_CHOICES.map((id, i) => {
            const checked = id === choice;
            return (
              <Pressable
                key={id}
                accessibilityRole="radio"
                accessibilityState={{ checked }}
                accessibilityLabel={themeName(id)}
                onPress={() => void setChoice(id)}
                style={({ pressed }) => [
                  styles.row,
                  i < THEME_CHOICES.length - 1 && styles.rowRule,
                  pressed && { backgroundColor: t.colors.surfaceRaised },
                ]}
              >
                <Swatch choice={id} />
                <Text style={styles.name}>{themeName(id)}</Text>
                {checked ? <Icon as={Check} size={20} color={t.colors.accent} /> : null}
              </Pressable>
            );
          })}
        </View>
      </Section>
    </ScrollView>
  );
}

const makeStyles = (t: Theme) =>
  StyleSheet.create({
    page: { padding: space(2), gap: space(3) },
    row: {
      minHeight: 56,
      paddingHorizontal: space(2),
      flexDirection: "row",
      alignItems: "center",
      gap: space(1.5),
    },
    rowRule: { borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: t.colors.border },
    name: { flex: 1, fontSize: type.body, color: t.colors.text },
    swatch: {
      width: 32,
      height: 32,
      borderRadius: radius.control,
      overflow: "hidden",
      flexDirection: "row",
      flexWrap: "wrap",
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: t.colors.border,
    },
    cell: { width: "50%", height: "50%" },
  });
