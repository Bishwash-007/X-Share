import { Stack } from "expo-router";
import { StatusBar } from "expo-status-bar";
import { View } from "react-native";
import { SafeAreaProvider } from "react-native-safe-area-context";
import { IncomingSheet, Notices, PairingSheet } from "../src/Overlays";
import { ThemeProvider, useTheme } from "../src/theme";
import { XShareProvider } from "../src/XShareProvider";

/** Root: the theme and the core's state for every screen, plus the prompts that can interrupt any of them. */
export default function RootLayout() {
  return (
    <SafeAreaProvider>
      <ThemeProvider>
        <XShareProvider>
          <Screens />
        </XShareProvider>
      </ThemeProvider>
    </SafeAreaProvider>
  );
}

function Screens() {
  const { theme } = useTheme();
  const c = theme.colors;
  return (
    <>
      <StatusBar style={theme.isDark ? "light" : "dark"} />
      <View style={{ flex: 1, backgroundColor: c.background }}>
        <Stack
          screenOptions={{
            headerStyle: { backgroundColor: c.background },
            headerShadowVisible: false,
            headerTintColor: c.text,
            contentStyle: { backgroundColor: c.background },
          }}
        >
          <Stack.Screen name="index" options={{ title: "XShare" }} />
          <Stack.Screen name="device/[id]" options={{ title: "" }} />
          <Stack.Screen name="share" options={{ title: "Send to…" }} />
          <Stack.Screen name="activity" options={{ title: "Transfers" }} />
          <Stack.Screen name="appearance" options={{ title: "Appearance" }} />
          <Stack.Screen name="add" options={{ title: "Add a device" }} />
          <Stack.Screen name="add-address" options={{ title: "Type an address" }} />
          <Stack.Screen name="my-code" options={{ title: "My code" }} />
        </Stack>
        <Notices />
        <PairingSheet />
        <IncomingSheet />
      </View>
    </>
  );
}
