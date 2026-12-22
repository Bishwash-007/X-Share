import { describe, expect, it } from "vitest";
import { contrastRatio } from "./contrast";
import {
  THEME_CHOICES,
  parseThemeChoice,
  resolveTheme,
  themeName,
  themes,
  type ThemeColors,
} from "./theme";

const TEXT: (keyof ThemeColors)[] = ["text", "textSoft"];
const BACKGROUNDS: (keyof ThemeColors)[] = ["background", "surface", "surfaceRaised"];
const GRAPHICS: (keyof ThemeColors)[] = ["accent", "success", "danger", "focus"];

describe("contrastRatio", () => {
  it("matches the WCAG extremes", () => {
    expect(contrastRatio("#000000", "#ffffff")).toBeCloseTo(21, 2);
    expect(contrastRatio("#777777", "#777777")).toBe(1);
  });
});

describe.each(Object.values(themes))("$name", (theme) => {
  const c = theme.colors;
  it.each(TEXT.flatMap((fg) => BACKGROUNDS.map((bg) => [fg, bg] as const)))(
    "%s on %s is readable (4.5:1)",
    (fg, bg) => {
      expect(contrastRatio(c[fg], c[bg])).toBeGreaterThanOrEqual(4.5);
    },
  );
  it("text on the accent fill is readable (4.5:1)", () => {
    expect(contrastRatio(c.onAccent, c.accent)).toBeGreaterThanOrEqual(4.5);
  });
  it("warning text is readable (4.5:1)", () => {
    expect(contrastRatio(c.warningText, c.warningBg)).toBeGreaterThanOrEqual(4.5);
  });
  it.each(
    GRAPHICS.flatMap((g) => (["surface", "background"] as const).map((bg) => [g, bg] as const)),
  )("%s is visible on %s (3:1)", (g, bg) => {
    expect(contrastRatio(c[g], c[bg])).toBeGreaterThanOrEqual(3);
  });
  // Borders are decorative (dividers, card outlines): visible, not 3:1.
  // Outlines people must find, like text fields, use textSoft instead.
  it("border is visible on surface", () => {
    expect(contrastRatio(c.border, c.surface)).toBeGreaterThanOrEqual(1.3);
  });
  it("uses #rrggbb colours", () => {
    for (const v of Object.values(c)) expect(v).toMatch(/^#[0-9a-f]{6}$/);
  });
});

describe("choices", () => {
  it("lists every theme once, System first", () => {
    expect(THEME_CHOICES).toEqual([
      "system",
      "light",
      "dark",
      "latte",
      "frappe",
      "macchiato",
      "mocha",
    ]);
    expect(THEME_CHOICES.map(themeName)).toEqual([
      "System",
      "Light",
      "Dark",
      "Catppuccin Latte",
      "Catppuccin Frappé",
      "Catppuccin Macchiato",
      "Catppuccin Mocha",
    ]);
  });
  it("resolves System from the OS setting", () => {
    expect(resolveTheme("system", true).id).toBe("dark");
    expect(resolveTheme("system", false).id).toBe("light");
    expect(resolveTheme("mocha", false).id).toBe("mocha");
  });
  it("treats unknown stored values as System", () => {
    expect(parseThemeChoice("mocha")).toBe("mocha");
    expect(parseThemeChoice("nope")).toBe("system");
    expect(parseThemeChoice(undefined)).toBe("system");
    expect(parseThemeChoice(42)).toBe("system");
  });
});

describe("light", () => {
  it("keeps today's colours", () => {
    expect(themes.light.colors).toMatchObject({
      background: "#eceeed",
      surface: "#ffffff",
      text: "#1d2a28",
      textSoft: "#55625f",
      border: "#d5dad8",
      accent: "#2b4fd8",
      onAccent: "#ffffff",
      success: "#1f7a4d",
      warningBg: "#fbf3dc",
      warningText: "#6b5310",
      danger: "#b3261e",
    });
  });
});
