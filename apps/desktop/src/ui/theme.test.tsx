import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { themes } from "@xshare/design-system";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  applyTheme,
  resetThemeChoiceForTests,
  THEME_STORAGE_KEY,
  ThemePicker,
  useThemeChoice,
} from "./theme";

/** A controllable `prefers-color-scheme: dark` media query. */
function stubSystemDark(initial: boolean) {
  let dark = initial;
  const listeners = new Set<(e: { matches: boolean }) => void>();
  window.matchMedia = ((query: string) => ({
    get matches() {
      return query.includes("dark") ? dark : false;
    },
    media: query,
    addEventListener: (_: string, l: (e: { matches: boolean }) => void) => listeners.add(l),
    removeEventListener: (_: string, l: (e: { matches: boolean }) => void) => listeners.delete(l),
  })) as unknown as typeof window.matchMedia;
  return (next: boolean) => {
    dark = next;
    for (const l of listeners) l({ matches: next });
  };
}

function Root() {
  useThemeChoice();
  return null;
}

const root = () => document.documentElement;
const bg = () => root().style.getPropertyValue("--mineral");

beforeEach(() => {
  localStorage.clear();
  resetThemeChoiceForTests();
  root().removeAttribute("style");
  delete root().dataset.theme;
});
afterEach(cleanup);

describe("desktop themes", () => {
  it("writes a theme into the CSS variables", () => {
    const el = document.createElement("div");
    applyTheme(themes.mocha, el);
    expect(el.style.getPropertyValue("--mineral")).toBe(themes.mocha.colors.background);
    expect(el.style.getPropertyValue("--cobalt")).toBe(themes.mocha.colors.accent);
    expect(el.style.colorScheme).toBe("dark");
    expect(el.dataset.theme).toBe("mocha");
  });

  it("applies the saved theme at start", () => {
    stubSystemDark(false);
    localStorage.setItem(THEME_STORAGE_KEY, "latte");
    render(<Root />);
    expect(bg()).toBe(themes.latte.colors.background);
  });

  it("treats an unknown saved value as System", () => {
    stubSystemDark(false);
    localStorage.setItem(THEME_STORAGE_KEY, "garbage");
    render(<Root />);
    expect(bg()).toBe(themes.light.colors.background);
  });

  it("follows the OS live when set to System", () => {
    const setDark = stubSystemDark(false);
    render(<Root />);
    expect(bg()).toBe(themes.light.colors.background);
    act(() => setDark(true));
    expect(bg()).toBe(themes.dark.colors.background);
  });

  it("applies and remembers a theme picked in Settings", async () => {
    stubSystemDark(false);
    render(
      <>
        <Root />
        <ThemePicker />
      </>,
    );
    await userEvent.click(screen.getByRole("radio", { name: "Catppuccin Mocha" }));
    expect(bg()).toBe(themes.mocha.colors.background);
    expect(localStorage.getItem(THEME_STORAGE_KEY)).toBe("mocha");
    expect(
      (screen.getByRole("radio", { name: "Catppuccin Mocha" }) as HTMLInputElement).checked,
    ).toBe(true);
  });
});
