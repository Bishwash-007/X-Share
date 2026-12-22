import {
  parseThemeChoice,
  radius,
  resolveTheme,
  space,
  typeScale,
  type Theme,
  type ThemeChoice,
} from "@xshare/design-system";
import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useColorScheme } from "react-native";
import { XShareCore } from "../modules/xshare-core";

export { radius, space, type Theme, type ThemeChoice };

/** Type sizes; `code` is the pairing code people must compare exactly. */
export const type = typeScale;

export const mono = "monospace";

interface ThemeContextValue {
  theme: Theme;
  choice: ThemeChoice;
  setChoice(choice: ThemeChoice): Promise<void>;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

function savedChoice(): ThemeChoice {
  try {
    return parseThemeChoice(XShareCore.getSettings().theme);
  } catch {
    return "system";
  }
}

/** The chosen theme for every screen. "System" follows the phone's dark mode live. */
export function ThemeProvider({ children }: { children: ReactNode }) {
  const [choice, setChoiceState] = useState<ThemeChoice>(savedChoice);
  const scheme = useColorScheme();
  const theme = resolveTheme(choice, scheme === "dark");
  const setChoice = useCallback(async (next: ThemeChoice) => {
    setChoiceState(next);
    await XShareCore.setTheme(next);
  }, []);
  const value = useMemo(() => ({ theme, choice, setChoice }), [theme, choice, setChoice]);
  return createElement(ThemeContext.Provider, { value }, children);
}

export function useTheme(): ThemeContextValue {
  const ctx = useContext(ThemeContext);
  if (!ctx) throw new Error("useTheme outside ThemeProvider");
  return ctx;
}

/** Styles built from the theme, rebuilt only when the theme changes. */
export function useStyles<S>(make: (t: Theme) => S): S {
  const { theme } = useTheme();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => make(theme), [theme.id, make]);
}
