import {
  parseThemeChoice,
  resolveTheme,
  THEME_CHOICES,
  themeName,
  themes,
  type Theme,
  type ThemeChoice,
} from "@xshare/design-system";
import { useEffect, useSyncExternalStore } from "react";

/** The theme is presentation only, so it lives in the webview, not the core. */
export const THEME_STORAGE_KEY = "xshare.theme";

const VARIABLES: Record<string, keyof Theme["colors"]> = {
  "--mineral": "background",
  "--surface": "surface",
  "--surface-raised": "surfaceRaised",
  "--ink": "text",
  "--ink-soft": "textSoft",
  "--rule": "border",
  "--cobalt": "accent",
  "--cobalt-ink": "onAccent",
  "--ok": "success",
  "--bad": "danger",
  "--warn-bg": "warningBg",
  "--warn-ink": "warningText",
  "--focus": "focus",
};

/** Writes a theme into the stylesheet's CSS variables on `root`. */
export function applyTheme(theme: Theme, root: HTMLElement = document.documentElement): void {
  for (const [variable, role] of Object.entries(VARIABLES)) {
    root.style.setProperty(variable, theme.colors[role]);
  }
  root.style.colorScheme = theme.isDark ? "dark" : "light";
  root.dataset.theme = theme.id;
}

// One shared choice for the whole window, so Settings and the root agree.
const listeners = new Set<() => void>();
let current: ThemeChoice | null = null;

function readChoice(): ThemeChoice {
  if (current === null) current = parseThemeChoice(safeStorage()?.getItem(THEME_STORAGE_KEY));
  return current;
}

function setChoice(choice: ThemeChoice): void {
  current = choice;
  safeStorage()?.setItem(THEME_STORAGE_KEY, choice);
  for (const l of listeners) l();
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

function safeStorage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

const DARK_QUERY = "(prefers-color-scheme: dark)";

function subscribeSystem(l: () => void): () => void {
  const query = window.matchMedia(DARK_QUERY);
  query.addEventListener("change", l);
  return () => query.removeEventListener("change", l);
}

const systemIsDark = () => window.matchMedia(DARK_QUERY).matches;

/**
 * The current theme choice and a setter. Applies the theme whenever the
 * choice or (for System) the OS light/dark setting changes.
 */
export function useThemeChoice(): [ThemeChoice, (choice: ThemeChoice) => void] {
  const choice = useSyncExternalStore(subscribe, readChoice);
  const dark = useSyncExternalStore(subscribeSystem, systemIsDark);
  useEffect(() => applyTheme(resolveTheme(choice, dark)), [choice, dark]);
  return [choice, setChoice];
}

/** For tests: forget the cached choice so the next read comes from storage. */
export function resetThemeChoiceForTests(): void {
  current = null;
}

/** Settings → Appearance: one swatch per theme; a click applies it at once. */
export function ThemePicker() {
  const [choice, set] = useThemeChoice();
  return (
    <fieldset className="field">
      <legend>Theme</legend>
      <div className="theme-grid" role="radiogroup" aria-label="Theme">
        {THEME_CHOICES.map((c) => (
          <label key={c} className="theme-option">
            <input type="radio" name="theme" checked={choice === c} onChange={() => set(c)} />
            <Swatch choice={c} />
            <span>{themeName(c)}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

function Swatch({ choice }: { choice: ThemeChoice }) {
  if (choice === "system") {
    return (
      <span className="swatch swatch-split" aria-hidden="true">
        <SwatchCells theme={themes.light} />
        <SwatchCells theme={themes.dark} />
      </span>
    );
  }
  return (
    <span className="swatch" aria-hidden="true">
      <SwatchCells theme={themes[choice]} />
    </span>
  );
}

function SwatchCells({ theme }: { theme: Theme }) {
  const c = theme.colors;
  return (
    <>
      {[c.background, c.surface, c.text, c.accent].map((color, i) => (
        <span key={i} className="swatch-cell" style={{ background: color }} />
      ))}
    </>
  );
}
