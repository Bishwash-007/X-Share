/**
 * Colour themes shared by the desktop and phone apps.
 *
 * Roles, not raw colours: `text`/`textSoft` are for words (4.5:1 on every
 * background role); `accent`, `success`, `danger` and `focus` are for icons,
 * fills and outlines (3:1). Status words are drawn in `text`, with a coloured
 * icon beside them. `border` is decorative. `theme.test.ts` enforces this.
 *
 * Catppuccin colours are from the official palette (github.com/catppuccin,
 * MIT). Where a role's usual Catppuccin colour is not readable enough, the
 * nearest Catppuccin shade that is gets used instead (noted inline).
 */
export type ThemeId = "light" | "dark" | "latte" | "frappe" | "macchiato" | "mocha";
export type ThemeChoice = ThemeId | "system";

export interface ThemeColors {
  background: string;
  surface: string;
  surfaceRaised: string;
  text: string;
  textSoft: string;
  border: string;
  accent: string;
  onAccent: string;
  success: string;
  danger: string;
  warningBg: string;
  warningText: string;
  focus: string;
}

export interface Theme {
  id: ThemeId;
  name: string;
  isDark: boolean;
  colors: ThemeColors;
}

interface Flavour {
  base: string;
  mantle: string;
  crust: string;
  surface0: string;
  surface1: string;
  overlay0: string;
  subtext1: string;
  text: string;
  blue: string;
  green: string;
  red: string;
  yellow: string;
  lavender: string;
}

const frappe: Flavour = {
  base: "#303446",
  mantle: "#292c3c",
  crust: "#232634",
  surface0: "#414559",
  surface1: "#51576d",
  overlay0: "#737994",
  subtext1: "#b5bfe2",
  text: "#c6d0f5",
  blue: "#8caaee",
  green: "#a6d189",
  red: "#e78284",
  yellow: "#e5c890",
  lavender: "#babbf1",
};
const macchiato: Flavour = {
  base: "#24273a",
  mantle: "#1e2030",
  crust: "#181926",
  surface0: "#363a4f",
  surface1: "#494d64",
  overlay0: "#6e738d",
  subtext1: "#b8c0e0",
  text: "#cad3f5",
  blue: "#8aadf4",
  green: "#a6da95",
  red: "#ed8796",
  yellow: "#eed49f",
  lavender: "#b7bdf8",
};
const mocha: Flavour = {
  base: "#1e1e2e",
  mantle: "#181825",
  crust: "#11111b",
  surface0: "#313244",
  surface1: "#45475a",
  overlay0: "#6c7086",
  subtext1: "#bac2de",
  text: "#cdd6f4",
  blue: "#89b4fa",
  green: "#a6e3a1",
  red: "#f38ba8",
  yellow: "#f9e2af",
  lavender: "#b4befe",
};

/** The usual role mapping for a dark Catppuccin flavour. */
function darkFlavour(f: Flavour): ThemeColors {
  return {
    background: f.mantle,
    surface: f.base,
    surfaceRaised: f.surface0,
    text: f.text,
    textSoft: f.subtext1, // Subtext0 is too faint on Surface0 in Frappé
    border: f.surface1,
    accent: f.blue,
    onAccent: f.base,
    success: f.green,
    danger: f.red,
    warningBg: f.surface0,
    warningText: f.yellow,
    focus: f.lavender,
  };
}

export const themes: Record<ThemeId, Theme> = {
  light: {
    id: "light",
    name: "Light",
    isDark: false,
    colors: {
      background: "#eceeed",
      surface: "#ffffff",
      surfaceRaised: "#f5f6f6",
      text: "#1d2a28",
      textSoft: "#55625f",
      border: "#d5dad8",
      accent: "#2b4fd8",
      onAccent: "#ffffff",
      success: "#1f7a4d",
      danger: "#b3261e",
      warningBg: "#fbf3dc",
      warningText: "#6b5310",
      focus: "#2b4fd8",
    },
  },
  dark: {
    id: "dark",
    name: "Dark",
    isDark: true,
    colors: {
      background: "#111816",
      surface: "#1a2220",
      surfaceRaised: "#24302d",
      text: "#e6ecea",
      textSoft: "#a9b5b1",
      border: "#34413e",
      accent: "#8aa2ff",
      onAccent: "#0d1430",
      success: "#5cc78f",
      danger: "#ff8a80",
      warningBg: "#3a3115",
      warningText: "#f3d98a",
      focus: "#a7b8ff",
    },
  },
  latte: {
    id: "latte",
    name: "Catppuccin Latte",
    isDark: false,
    colors: {
      background: "#e6e9ef", // Mantle
      surface: "#eff1f5", // Base
      surfaceRaised: "#e6e9ef", // Mantle (Surface0 is too dark for Subtext1)
      text: "#4c4f69", // Text
      textSoft: "#5c5f77", // Subtext1
      border: "#bcc0cc", // Surface1
      accent: "#1e66f5", // Blue
      onAccent: "#ffffff", // White: no Latte shade is readable on Blue (Base is 4.3:1)
      success: "#179299", // Teal (Green is too faint on light)
      danger: "#d20f39", // Red
      warningBg: "#ccd0da", // Surface0
      warningText: "#4c4f69", // Text (Yellow is not readable on light)
      focus: "#1e66f5", // Blue (Lavender is too faint on light)
    },
  },
  frappe: { id: "frappe", name: "Catppuccin Frappé", isDark: true, colors: darkFlavour(frappe) },
  macchiato: {
    id: "macchiato",
    name: "Catppuccin Macchiato",
    isDark: true,
    colors: darkFlavour(macchiato),
  },
  mocha: { id: "mocha", name: "Catppuccin Mocha", isDark: true, colors: darkFlavour(mocha) },
};

export const THEME_CHOICES: readonly ThemeChoice[] = [
  "system",
  "light",
  "dark",
  "latte",
  "frappe",
  "macchiato",
  "mocha",
];

export function themeName(choice: ThemeChoice): string {
  return choice === "system" ? "System" : themes[choice].name;
}

/** A stored or received value as a theme choice; anything unknown is System. */
export function parseThemeChoice(value: unknown): ThemeChoice {
  return typeof value === "string" && (THEME_CHOICES as readonly string[]).includes(value)
    ? (value as ThemeChoice)
    : "system";
}

export function resolveTheme(choice: ThemeChoice, systemIsDark: boolean): Theme {
  if (choice === "system") return systemIsDark ? themes.dark : themes.light;
  return themes[choice];
}
