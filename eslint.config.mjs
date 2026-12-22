// Root ESLint flat config for the desktop app and shared packages.
// The mobile app is linted separately with `expo lint` (eslint-config-expo).
import js from "@eslint/js";
import globals from "globals";
import reactHooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

export default tseslint.config(
  {
    ignores: [
      "**/node_modules/**",
      "**/dist/**",
      "**/target/**",
      "apps/desktop/src-tauri/**",
      "apps/mobile/**",
      "docs/**",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.strict,
  {
    files: ["**/*.{ts,tsx}"],
    languageOptions: { globals: globals.browser },
  },
  {
    files: ["**/*.{js,mjs,cjs}", "**/vite.config.ts"],
    languageOptions: { globals: globals.node },
  },
  {
    files: ["apps/desktop/src/**/*.{ts,tsx}"],
    plugins: { "react-hooks": reactHooks },
    rules: {
      ...reactHooks.configs.recommended.rules,
      // Architecture guardrail: only the platform adapter may touch Tauri APIs.
      "no-restricted-imports": [
        "error",
        {
          patterns: [
            {
              group: ["@tauri-apps/*"],
              message:
                "Import Tauri APIs only inside apps/desktop/src/platform/ (desktop adapter boundary).",
            },
          ],
        },
      ],
    },
  },
  {
    files: ["apps/desktop/src/platform/**/*.{ts,tsx}"],
    rules: { "no-restricted-imports": "off" },
  },
);
