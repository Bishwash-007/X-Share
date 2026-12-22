# UI icons, colour themes and Android save folder: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or
> superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`)
> syntax for tracking.

**Goal:** Lucide icons and seven shared colour themes in the desktop and Android apps, plus a
user-chosen save folder for received files on Android.

**Architecture:**
- **Themes:** semantic palettes live once in `@xshare/design-system`. The desktop writes the chosen
  palette into its existing CSS variables; the phone exposes it through a `ThemeProvider` /
  `useTheme()` that every screen reads.
- **Save folder:** a Storage Access Framework tree URI held by the Kotlin module. The verified file
  is copied there instead of MediaStore, falling back to `Download/XShare`.

**Tech Stack:** TypeScript, React 19 (desktop, Vite, vitest), React Native / Expo SDK 58 (phone),
Kotlin Expo module, `lucide-react`, `lucide-react-native`, `react-native-svg`,
`androidx.documentfile`.

**Spec:** `docs/superpowers/specs/2026-12-22-ui-icons-themes-save-folder-design.md`

## Global Constraints

- Themes: `system`, `light`, `dark`, `latte`, `frappe`, `macchiato`, `mocha`. Display names:
  "System", "Light", "Dark", "Catppuccin Latte", "Catppuccin Frappé", "Catppuccin Macchiato",
  "Catppuccin Mocha".
- Contrast is WCAG AA, checked by test:
  - 4.5:1 for every text role on every background role it is drawn on
  - 3:1 for icons, borders and focus rings
- **Colour rule:** `success`, `danger` and `accent` are graphic colours (icons, fills, borders;
  3:1). Status and error words are drawn in `text` / `textSoft`, with the coloured icon next to
  them. Text on an `accent` fill uses `onAccent` (4.5:1). Warning text uses `warningText` on
  `warningBg` (4.5:1).
- The key glyph keeps its fixed palette in every theme (`apps/desktop/src/ui/Glyph.tsx` and the
  phone's equivalent are not themed).
- Primary buttons keep their text; icons sit beside it. Every icon-only control has an
  accessibility label.
- React / React Native stay presentation-only. Folder access lives in the Kotlin module.
- Received files are verified in app-private storage first. A file is never overwritten, never
  reported as saved before its copy is complete, and a failed copy leaves no partial file.
- Default save location stays `Download/XShare`. The fallback message is exactly:
  "Couldn't use your chosen folder, so this was saved to Downloads/XShare."
- Android minSdk 24. Test phones: Galaxy A15 (Android 14, arm64) and Redmi 9C (Android 10, armv7).
- No commits. The user has not asked for any; leave every change uncommitted. Where a task would
  commit, run the checkpoint instead.
- Checkpoint (end of each task):
  - `pnpm -s typecheck && pnpm -s lint && pnpm -s format:check`
  - plus that task's tests
  - `cargo test --workspace` only if Rust was touched (it should not be)

## Review Focus

1. **The theme changes while a screen is open:** for example, the OS switches to dark while the
   phone shows a transfer. Every visible colour should update with no restart (Task 4 test, Task 7
   device check).
2. **The chosen folder is deleted or its permission revoked between two transfers:** the next file
   goes to `Download/XShare`, the message appears, and Settings marks the folder as unavailable
   (Task 6 device check).
3. **A name clash in the chosen folder,** including a name with no extension and a name like
   `a (1).txt` that already exists: the file gets the next free `name (n).ext`, nothing is
   overwritten (Task 6 device check, with both cases).
4. **An unknown or old saved theme value** (for example from a newer build, or a corrupt store):
   fall back to `system` without crashing (Tasks 2 and 4 tests).
5. **A long folder name or a deep provider path:** the Settings row truncates in the middle and
   does not push the Change button off screen (Task 6 device check on the Redmi's 720-px-wide
   screen).

---

### Task 1: Shared theme palettes

**Files:**
- Modify: `packages/design-system/package.json`: add `"test": "vitest run"` and `vitest` (same
  version as `apps/desktop`) as a devDependency.
- Create: `packages/design-system/src/theme.ts`
- Create: `packages/design-system/src/contrast.ts`
- Create: `packages/design-system/src/tokens.ts`
- Modify: `packages/design-system/src/index.ts`: re-export all three.
- Test: `packages/design-system/src/theme.test.ts`

**Interfaces:**
- Produces:
  - `type ThemeId = "light" | "dark" | "latte" | "frappe" | "macchiato" | "mocha"`
  - `type ThemeChoice = ThemeId | "system"`
  - `interface Theme { id: ThemeId; name: string; isDark: boolean; colors: ThemeColors }`
  - `interface ThemeColors { background; surface; surfaceRaised; text; textSoft; border; accent; onAccent; success; danger; warningBg; warningText; focus }`
    (all `string`, `#rrggbb`)
  - `const themes: Record<ThemeId, Theme>`
  - `const THEME_CHOICES: readonly ThemeChoice[]`, in the order listed in Global Constraints
  - `function themeName(choice: ThemeChoice): string`
  - `function parseThemeChoice(value: unknown): ThemeChoice`: anything unknown becomes `"system"`
  - `function resolveTheme(choice: ThemeChoice, systemIsDark: boolean): Theme`
  - `function contrastRatio(a: string, b: string): number` (WCAG 2.x relative luminance)
  - `tokens.ts`: `space(n) = n*8`, `radius = { control: 6, panel: 12 }`,
    `typeScale = { small: 13, body: 15, title: 20, display: 28, code: 44 }`. These are the values
    currently in `apps/mobile/src/theme.ts`.

- [ ] **Step 1: Write the failing tests** in `theme.test.ts`:
  - `contrastRatio("#000000", "#ffffff")` ≈ 21 (to 0.01); `contrastRatio("#777777", "#777777") === 1`.
  - For every theme, with `pairs` = (text, textSoft) × (background, surface, surfaceRaised):
    `contrastRatio(fg, bg) >= 4.5`; `contrastRatio(onAccent, accent) >= 4.5`;
    `contrastRatio(warningText, warningBg) >= 4.5`.
  - For every theme, each of `accent, success, danger, border, focus` against `surface` and
    `background` is `>= 3`. `border` may be `>= 1.5` if it is decorative only. Use 3 for all
    unless that is impossible within Catppuccin; if so, document the exception in the test.
  - `resolveTheme("system", true).id === "dark"`; `resolveTheme("system", false).id === "light"`;
    `resolveTheme("mocha", false).id === "mocha"`.
  - `parseThemeChoice("mocha") === "mocha"`; `parseThemeChoice("nope") === "system"`;
    `parseThemeChoice(undefined) === "system"`.
  - `light` equals today's colours: background `#eceeed`, surface `#ffffff`, text `#1d2a28`,
    textSoft `#55625f`, border `#d5dad8`, accent `#2b4fd8`, onAccent `#ffffff`, success `#1f7a4d`,
    warningBg `#fbf3dc`, warningText `#6b5310`, danger `#b3261e`.

- [ ] **Step 2: Run** `pnpm --filter @xshare/design-system test`. Expected: FAIL (module missing).

- [ ] **Step 3: Implement** `theme.ts`, `contrast.ts` and `tokens.ts`.
  - Catppuccin values come from the official palette (catppuccin/palette, MIT).
  - Role mapping for each flavour:
    - background = Mantle, surface = Base, surfaceRaised = Surface0
    - text = Text, textSoft = Subtext1 (Subtext0 where that passes)
    - border = Overlay0, accent = Blue, onAccent = Base (Latte: Base or Crust, whichever passes)
    - success = Green, danger = Red, focus = Lavender
    - warningBg = Surface0, warningText = Yellow (or Peach, or Text, whichever passes)
  - Where a role fails, use the nearest Catppuccin shade that passes, and add a one-line comment.
  - `dark` is a new palette in the same spirit as Light: cool mineral greys, cobalt accent. Its
    values are the builder's call, within the tests.

- [ ] **Step 4: Run** `pnpm --filter @xshare/design-system test`. Expected: all PASS.

- [ ] **Step 5: Checkpoint.** Also add `design-system` to the root `test` script if one exists;
  otherwise leave it to be called by filter in CI.

---

### Task 2: Desktop themes

**Files:**
- Create: `apps/desktop/src/ui/theme.ts`
- Modify: `apps/desktop/src/App.tsx` (or `main.tsx`, wherever the root renders): call the hook once.
- Modify: `apps/desktop/src/ui/SettingsView.tsx`: Appearance section.
- Modify: `apps/desktop/src/styles.css`: swatch styles; no colour literals outside `:root`
  defaults.
- Modify: `apps/desktop/package.json`: depend on `@xshare/design-system` (`workspace:*`).
- Test: `apps/desktop/src/ui/theme.test.tsx`

**Interfaces:**
- Consumes: `themes`, `ThemeChoice`, `parseThemeChoice`, `resolveTheme`, `THEME_CHOICES`,
  `themeName` (Task 1).
- Produces:
  - `const THEME_STORAGE_KEY = "xshare.theme"`
  - `function applyTheme(theme: Theme, root?: HTMLElement): void`: sets the existing variables.
    Mapping: `--mineral`←background, `--surface`←surface, `--surface-raised`←surfaceRaised,
    `--ink`←text, `--ink-soft`←textSoft, `--rule`←border, `--cobalt`←accent,
    `--cobalt-ink`←onAccent, `--ok`←success, `--bad`←danger, `--warn-bg`←warningBg,
    `--warn-ink`←warningText, `--focus`←focus. It also sets `color-scheme` to `dark` or `light`
    and `data-theme=<id>` on `root`.
  - `function useThemeChoice(): [ThemeChoice, (c: ThemeChoice) => void]`: reads and writes
    `localStorage[THEME_STORAGE_KEY]`, follows `matchMedia("(prefers-color-scheme: dark)")` live
    when the choice is `system`, and calls `applyTheme` on every change.

- [ ] **Step 1: Write the failing tests** (`theme.test.tsx`, vitest + jsdom, `matchMedia` stubbed):
  - `applyTheme(themes.mocha, el)` → `el.style.getPropertyValue("--mineral")` equals
    `themes.mocha.colors.background`, and `el.dataset.theme === "mocha"`.
  - With localStorage `"xshare.theme" = "latte"`, rendering the hook applies Latte.
  - With localStorage `"garbage"`, the hook applies Light (system, stub reports light).
  - With choice `system`, firing the stubbed media-query change to dark switches to Dark without
    re-rendering the page.
  - In `SettingsView`, clicking the radio named "Catppuccin Mocha" applies Mocha and stores
    `"mocha"`.

- [ ] **Step 2: Run** `pnpm --filter @xshare/desktop test`. Expected: new tests FAIL.

- [ ] **Step 3: Implement** `theme.ts` and the hook call at the root.
  - The Appearance section is a `radiogroup` labelled "Theme". There is one `radio` per choice,
    named by `themeName`.
  - Each radio shows a small swatch: 4 squares (background, surface, text, accent). For System, the
    swatch is Light and Dark halves.
  - Search `styles.css` for hard-coded colours (`#`, `rgb(`) outside `:root`, and replace them with
    variables. This includes focus outlines (`--focus`).

- [ ] **Step 4: Run** `pnpm --filter @xshare/desktop test`. Expected: all PASS (14 existing + new).

- [ ] **Step 5: Checkpoint.**

---

### Task 3: Desktop icons

**Files:**
- Modify: `apps/desktop/package.json`: add `lucide-react`.
- Create: `apps/desktop/src/ui/icons.tsx`
- Modify: `Sidebar.tsx`, `DevicePanel.tsx`, `TransferRow.tsx`, `ActivityView.tsx`,
  `IncomingDialog.tsx`, `PairingDialog.tsx`, `Notices.tsx`, `SettingsView.tsx`, `styles.css`
- Test: `apps/desktop/src/ui/XShareApp.test.tsx` (extend)

**Interfaces:**
- Consumes: `TransferSnapshot`, `DeviceSummary`, `Platform` from `@xshare/types`.
- Produces (`icons.tsx`):
  - `function PlatformIcon({ platform }: { platform: Platform }): JSX.Element`: `Smartphone` for
    android/ios, `Laptop` for macos, `Monitor` for windows/linux, `HelpCircle` for unknown.
    `aria-hidden`.
  - `function TransferStatusIcon({ t }: { t: TransferSnapshot }): JSX.Element`:
    - active: `ArrowUp` (send) or `ArrowDown` (receive)
    - completed: `CheckCircle2`, colour `--ok`
    - failed: `XCircle`, `--bad`
    - cancelled / declined / expired: `Ban`, `--ink-soft`
    - `aria-hidden`; the status word stays visible text.
  - Icon size: 16 px inline, 20 px in buttons, 32 px in empty states. Stroke 2.

- [ ] **Step 1: Write the failing tests** (extend `XShareApp.test.tsx`):
  - Every `button` in the rendered app has a non-empty accessible name
    (`getAllByRole("button").every(b => b.accessibleName)` via testing-library's `name`).
  - A device row for an Android device contains an svg with class `lucide-smartphone` next to the
    existing glyph, and the glyph is still present.
  - A completed transfer row contains `lucide-circle-check` (or whichever class the installed
    Lucide version renders for `CheckCircle2`) and the text "Received" or "Sent".
  - With no devices, the device list shows an icon and the text "No devices yet. Open XShare on
    another device, or add one by address."

- [ ] **Step 2: Run** `pnpm --filter @xshare/desktop test`. Expected: new tests FAIL.

- [ ] **Step 3: Implement.** Add icons to these buttons:
  - Send (`Send`), Choose files (`Paperclip`), Pair (`Link`), Accept (`Check`), Decline (`X`)
  - Cancel (`X`), Settings (`Settings`), Add by address (`Plus`), Forget (`Trash2`)
  - Open file (`FolderOpen`), Change folder (`Folder`)

  Notices get `AlertTriangle` (warning) and `Info`. The empty states are the device list,
  activity, and the device panel's transfer history.

- [ ] **Step 4: Run** `pnpm --filter @xshare/desktop test`. Expected: all PASS.

- [ ] **Step 5: Checkpoint**, then run `pnpm tauri dev` briefly, check Light, Mocha and Latte by
  screenshot, and stop it.

---

### Task 4: Phone theme plumbing (all screens read the theme)

**Files:**
- Modify: `apps/mobile/package.json`: add `@xshare/design-system` (`workspace:*`).
- Replace: `apps/mobile/src/theme.ts` with a `ThemeProvider` and `useTheme`.
- Modify: `apps/mobile/app/_layout.tsx`: wrap in `ThemeProvider`; header and status bar colours
  follow the theme.
- Modify: every file that imports `color` from `src/theme`: `app/index.tsx`, `app/settings.tsx`,
  `app/activity.tsx`, `app/share.tsx`, `app/device/[id].tsx`, `src/ui.tsx`, `src/Overlays.tsx`,
  `src/TransferRow.tsx`.
- Modify (native): `XShareCoreModule.kt`: `theme` in `settingsMap()`, plus
  `AsyncFunction("setTheme")`.
- Modify: `modules/xshare-core/index.ts`: `MobileSettings.theme: string`,
  `setTheme(choice: ThemeChoice): Promise<void>`.

**Interfaces:**
- Consumes: Task 1 exports.
- Produces:
  - `function ThemeProvider({ children }): JSX.Element`: initial choice is
    `parseThemeChoice(XShareCore.getSettings().theme)`, and it follows `useColorScheme()` live.
  - `function useTheme(): { theme: Theme; choice: ThemeChoice; setChoice(c: ThemeChoice): Promise<void> }`
  - Style pattern: each component calls `const s = useStyles(makeStyles)`, where
    `makeStyles = (t: Theme) => StyleSheet.create({...})` and `useStyles` memoises on `theme.id`
    (exported from `src/theme.ts`).
  - Native: prefs key `"theme"`, default `"system"`. `setTheme` stores only a known id and
    otherwise throws `INVALID_INPUT`.
  - Colour role renames in all files: mineral→background, surface→surface, ink→text,
    inkSoft→textSoft, rule→border, cobalt→accent, cobaltInk→onAccent, ok→success, bad→danger,
    warnBg→warningBg, warnInk→warningText.

- [ ] **Step 1: Write the failing check:** `grep -rn "color\.\(mineral\|ink\|cobalt\|rule\|ok\|bad\|warn\)" apps/mobile/app apps/mobile/src`
  currently lists matches; it must list none when done. Also add a TypeScript-only assertion in
  `src/theme.ts`: `useTheme` returns a `Theme` from `@xshare/design-system` (it compiles only if
  the types line up).

- [ ] **Step 2: Implement** the provider, `useStyles`, native `setTheme`, and the conversion of
  every listed file. Status words move to `text`/`textSoft` per the colour rule. Statuses
  currently drawn in `ok`/`bad` keep colour only through the icons added in Task 5.

- [ ] **Step 3: Run** `pnpm --filter @xshare/mobile typecheck && pnpm --filter @xshare/mobile lint`
  and the grep from Step 1. Expected: clean, no matches.

- [ ] **Step 4: Checkpoint.**

---

### Task 5: Phone icons and the Appearance screen

**Files:**
- Modify: `apps/mobile/package.json`: add `lucide-react-native` and `react-native-svg`, at the
  versions `npx expo install` picks for SDK 58.
- Create: `apps/mobile/src/icons.tsx`
- Create: `apps/mobile/app/appearance.tsx`
- Modify: `app/index.tsx`, `app/device/[id].tsx`, `app/activity.tsx`, `app/settings.tsx`,
  `app/share.tsx`, `src/TransferRow.tsx`, `src/Overlays.tsx`, `src/ui.tsx`

**Interfaces:**
- Consumes: `useTheme` (Task 4); `Platform`, `TransferSnapshot` from `@xshare/types`.
- Produces (`src/icons.tsx`), using the same icon choices and sizes as Task 3:
  - `PlatformIcon({ platform, size? })`
  - `TransferStatusIcon({ t, size? })`
  - `Icon({ as: LucideIcon, size?, color? })`: colour defaults to `theme.colors.text`
- Button primitive in `src/ui.tsx`: an optional `icon?: LucideIcon` prop, rendered left of the
  label. An icon-only `IconButton` requires `accessibilityLabel`.
- `app/appearance.tsx`: a list of `THEME_CHOICES`.
  - Each row shows `themeName`, a 4-square swatch, and a check for the current choice.
  - Each row has `accessibilityRole="radio"` and `accessibilityState={{ checked }}`.
  - Tapping a row calls `setChoice`.
- `app/settings.tsx` gets an "Appearance" row (`Palette` icon) showing the current theme name,
  which opens `/appearance`.

- [ ] **Step 1: Write the failing check:** `pnpm --filter @xshare/mobile typecheck` fails until
  `appearance.tsx` and `icons.tsx` exist and `settings.tsx` links to them. Also add a lint rule or
  grep check that every `IconButton` usage has `accessibilityLabel`:
  `grep -rn "<IconButton" apps/mobile | grep -v accessibilityLabel` must print nothing.

- [ ] **Step 2: Implement.** The icon placements and empty-state wording are the same as Task 3.

- [ ] **Step 3: Run** typecheck, lint, and the grep. Expected: clean.

- [ ] **Step 4: Rebuild the native app.** This is a new native dependency:
  1. `./scripts/build-android-core.sh` (only if needed; no Rust changes are expected)
  2. `cd apps/mobile/android && ./gradlew app:assembleDebug`
  3. `adb install -r` on both phones

  Expected: `Success` on both.

- [ ] **Step 5: Checkpoint.**

---

### Task 6: Android save folder

**Files:**
- Modify: `apps/mobile/modules/xshare-core/android/build.gradle`: add
  `androidx.documentfile:documentfile:1.0.1`.
- Create: `apps/mobile/modules/xshare-core/android/src/main/java/dev/xshare/core/SaveFolder.kt`
- Modify: `FileAccess.kt` (`exportReceived` destination), `XShareCoreModule.kt` (functions, settings
  map, activity result)
- Modify: `modules/xshare-core/index.ts`
- Modify: `app/settings.tsx`, `src/Overlays.tsx` (incoming dialog text), `src/XShareProvider.tsx`
  (fallback notice)

**Interfaces:**
- Produces (Kotlin, `SaveFolder.kt`):
  - `class SaveFolder(context: Context, prefs: SharedPreferences)`, with prefs key
    `"saveFolderUri"`
  - `fun current(): Uri?`
  - `fun label(): String`: `"Downloads/XShare"` when there's no custom folder; otherwise the tree's
    display name, from `DocumentFile.fromTreeUri(...).name`
  - `fun isAvailable(): Boolean`: a persisted permission exists, and the tree exists and can be
    written
  - `fun set(uri: Uri)`: takes the persistable read+write permission, releases the old one, stores
    the URI
  - `fun reset()`: releases the permission, clears the key
  - `fun freeName(dir: DocumentFile, wanted: String): String`: returns `wanted` if unused,
    otherwise `stem (n).ext` with the smallest free n ≥ 1. `stem`/`ext` split at the last dot;
    no extension → `name (n)`.
- `FileAccess.exportReceived(dir: File, folder: SaveFolder): ExportResult`, with
  `data class ExportResult(val files: List<SavedFile>, val fellBack: Boolean)`:
  - when `folder.isAvailable()`, each file goes to the tree via
    `createFile(mime, freeName(...))`, then a stream copy
  - on a copy failure, delete the created document and rethrow
  - when unavailable but `current() != null`, it uses the existing MediaStore path and sets
    `fellBack = true`
- Module (`index.ts`):
  - `MobileSettings.saveFolder: { label: string; custom: boolean; available: boolean }`
  - `pickSaveFolder(): Promise<boolean>`: false if the user backs out
  - `resetSaveFolder(): Promise<void>`
  - `FilesSaved.fellBack: boolean`
- The pick uses `ACTION_OPEN_DOCUMENT_TREE` through the Expo module's `OnActivityResult`, with one
  pending promise at a time. A second call while one is pending rejects with `INVALID_INPUT`.

- [ ] **Step 1: Write the failing check:** typecheck fails until `index.ts` has the new
  functions and fields and `settings.tsx` uses them.

- [ ] **Step 2: Implement** the Kotlin, the TS bindings, and the UI:
  - **Settings row** "Save received files to": `Folder` icon, `label` (middle-truncated, one line),
    a **Change** button, and **Reset to Downloads/XShare** when `custom`. When `custom` and not
    `available`, it also shows the warning text "This folder can't be used. Files go to
    Downloads/XShare until you choose another."
  - **Incoming dialog:** "Accepted files go to <label>."
  - **On `onFilesSaved` with `fellBack`:** show the fallback message from Global Constraints.

- [ ] **Step 3: Rebuild and install** on both phones as in Task 5, Step 4. Expected: `Success`.

- [ ] **Step 4: Device checks** on the A15 and the Redmi, send from the other phone or the Mac
  CLI, and compare SHA-256 every time:
  1. Change → pick a new folder `XShareTest` in Documents → receive a 20 MB file → it is in that
     folder and the hash matches. Nothing appears in `Download/XShare`. Tapping **Open** on the
     transfer opens the file from the chosen folder.
  2. Receive it again → saved as `name (1).ext`. Receive a file with no extension twice → `name (1)`.
  3. Pre-create `a (1).txt` in the folder, then receive `a.txt` twice → `a.txt`, then `a (2).txt`.
  4. Delete the folder in the Files app → receive → saved in `Download/XShare`, fallback message
     shown, Settings shows the folder as unavailable.
  5. Reset to Downloads/XShare → label is back, and the next file goes there.
  6. On the Redmi, pick a folder with a long name: the Settings row stays on one line and Change
     stays visible.
  7. The app's private storage has no leftover files after each run
     (`run-as … find . -type f -size +1024k` shows only the dev bundle).

- [ ] **Step 5: Checkpoint.**

---

### Task 7: Full visual pass, docs, cleanup

**Files:**
- Modify: `docs/PLATFORM_SUPPORT.md` (Android save folder and fallback), `docs/ADR/ADR-003-mobile-bridge.md`
  (new native functions: `setTheme`, `pickSaveFolder`, `resetSaveFolder`), `README.md` (one
  line on themes), `docs/ROADMAP.md` (log entry).

- [ ] **Step 1: Phones:** for each of the 7 choices, screenshot the home, device and transfers
  screens on the A15. On the Redmi, check Light and Mocha. With System selected, toggle the phone's
  dark mode while a device page is open: colours switch with no restart.
- [ ] **Step 2: Desktop:** the same three theme checks via `pnpm tauri dev`.
- [ ] **Step 3: Update the docs** listed above.
- [ ] **Step 4: Final checkpoint:** design-system tests, desktop vitest, typecheck, lint,
  format:check, and `cargo test --workspace` (unchanged).
- [ ] **Step 5: Clean up:**
  - delete test files and the `XShareTest` folder on both phones, and their media-index rows
  - stop Metro and any `tauri dev` started
  - leave everything uncommitted
