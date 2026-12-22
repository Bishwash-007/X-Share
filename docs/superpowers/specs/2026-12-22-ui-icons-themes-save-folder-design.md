# UI refresh: icons, colour themes, and choosing where to save (desktop and Android)

Status: proposed, 2026-12-22. Comes before T-013 (beta packaging).

## Why

XShare is about to be handed to beta testers. Today both apps are text-only. Nothing on screen
shows at a glance what a device is, what a button does, or how a transfer ended. There is one fixed
colour scheme, and the phone always saves to `Download/XShare`. The goal: someone who has never
seen XShare can find a device, send, receive and understand the result without help, in a look
they like, with files saved where they want.

## Goals

1. **Icons** in both apps, from one shared set, so the two apps look like one product:
   - device type, next to (not instead of) the key glyph
   - main actions: Send, Choose files, Pair, Accept, Decline, Cancel, Settings, Add by address,
     Forget, Open file
   - transfer direction and outcome: sending, receiving, done, failed, cancelled, declined
   - empty states: an icon plus one line saying what to do next
2. **Colour themes** in both apps: System (follows the OS light/dark setting), Light, Dark,
   Catppuccin Latte, Catppuccin Frappé, Catppuccin Macchiato, Catppuccin Mocha. Chosen in Settings,
   remembered per device, applied immediately without a restart.
3. **Choosing where received files go on Android:** a "Save received files to" setting with the
   current folder's name, **Change** (Android's folder picker), and **Reset to Downloads/XShare**.
   The desktop already has this (Settings, and per transfer in the incoming dialog); it only gets
   the new icons and themes.

## Non-goals

- No change to transfers, pairing, discovery, the protocol or the Rust core.
- No per-transfer folder choice on the phone (desktop keeps its existing one).
- No custom or user-made themes, no accent-colour picker, no font changes.
- No iOS or Windows work.
- No new screens or navigation changes beyond what the items above need.

## Anti-goals (would make this a failure even if it works)

- Icons that replace words where the meaning matters. Every icon-only control must have an
  accessible label. Primary buttons keep their text, and outcome icons sit next to the text.
- A theme where warnings, errors, the pairing code or the "unverified device" notice are hard to
  read. Every theme must meet WCAG AA contrast (4.5:1 for text, 3:1 for icons and borders) for all
  colour roles.
- The key glyph changing with the theme. It identifies a device, so its pattern and colour stay
  the same in every theme.
- A received file ever being overwritten, half-written into the chosen folder, or reported as
  saved before it really is.

## Constraints

- Guardrails from `prompt.md` still apply. In particular: React and React Native stay presentation
  only; platform features go behind the native module (adapter); no raw networking in UI code.
- Received files are still verified (SHA-256) in app-private storage first, then copied out. Only
  the copy's destination changes.
- Android minSdk 24. Must work on the two test phones (Android 14 and Android 10).
- New dependencies: `lucide-react` (desktop), `lucide-react-native` and `react-native-svg`
  (phone; one native rebuild), and `androidx.documentfile` (phone, to write into a picked folder).

## Approaches considered

**Themes**

1. **Shared palettes in `@xshare/design-system`, applied natively in each app (chosen).** The
   desktop maps the palette to its existing CSS variables; the phone reads it through a theme
   hook. A theme is defined once and appears in both apps, so they cannot drift.
2. Each app keeps its own themes. Quicker to start, but every theme is written twice.
3. Phone follows only system light/dark; desktop gets all themes. Least phone work, but the two
   apps stop looking like one product.

**Icons**

1. **Lucide in both apps (chosen).** Free (ISC licence), with official React and React Native
   packages, so both apps get identical icons. Needs `react-native-svg` on the phone.
2. Expo's icon fonts on the phone and something else on desktop: no rebuild, but the icons won't
   match.
3. Hand-drawn icons in the shared package: no dependencies, but slow to make and keep consistent.

The user picked option 1 for both.

## Design

### Shared package (`packages/design-system`)

- A `Theme` type with semantic colour roles, replacing today's names:
  - `background`, `surface`, `surfaceRaised`, `text`, `textSoft`, `border`
  - `accent`, `onAccent`
  - `success`, `danger`, `warningBg`, `warningText`
  - `focus`
- A `themes` record with the seven themes, plus `ThemeId` and `"system"` as a choice. Light keeps
  today's colours. Dark is a new matching dark palette. The Catppuccin themes use the published
  Catppuccin palette values (MIT licence). Their roles map to Catppuccin colours: accent = Blue,
  success = Green, danger = Red, warning = Yellow; background, surface and text use the Base,
  Mantle, Surface and Text shades.
- A `resolveTheme(choice, systemIsDark)` helper. System uses Light or Dark.
- A unit test that checks contrast for every theme and every text/background role pair, so a bad
  palette fails CI.
- Spacing, radius and type sizes move here too, since both apps already share the same values.

### Desktop

- `styles.css` keeps its variables, but their values come from the chosen theme: on start and on
  change, the app sets the variables on the root element. System follows the OS through
  `prefers-color-scheme` and updates live.
- The theme choice is saved in the webview's local storage. It is presentation-only, so it does
  not go through the Rust core.
- Settings gets an **Appearance** section: one swatch per theme (name plus a small preview of its
  background, surface, text and accent), with the current one marked.
- Icons are added in the sidebar, device panel, transfer rows, dialogs, notices and empty states,
  as listed under Goals.

### Phone (Android)

- A `ThemeProvider` holds the choice, listens to the system light/dark setting, and exposes
  `useTheme()`. Every screen builds its styles from the current theme instead of importing fixed
  colours. Status bar and navigation header colours follow the theme.
- The theme choice is stored with the app's other settings in the native module (shared
  preferences): a new `setTheme`, returned by `getSettings`.
- Settings gets an **Appearance** row that opens a list of the seven themes with the same small
  previews as desktop.
- Icons are added in the same places as desktop.

### Save folder (Android)

- **Settings → "Save received files to":** shows the folder name ("Downloads/XShare" by default),
  with **Change** and, when a custom folder is set, **Reset to Downloads/XShare**.
- **Change** opens Android's folder picker (`ACTION_OPEN_DOCUMENT_TREE`). On success the app keeps
  long-term permission for that folder (`takePersistableUriPermission`) and stores its URI.
  Choosing a new folder releases the old folder's permission.
- **Saving:** after verification, each file is copied into the chosen folder through
  `DocumentFile`.
  - If the name is taken, the app picks `name (1).ext`, `name (2).ext` and so on itself, and never
    overwrites.
  - A file is written in full before it is reported as saved. If a copy fails, the partial file is
    deleted.
  - The private verified copy is deleted only after the copy succeeds.
- **If the chosen folder no longer works** (permission revoked, SD card removed, folder deleted),
  the file is saved to Downloads/XShare instead. The phone says so ("Couldn't use your chosen
  folder, so this was saved to Downloads/XShare"), and Settings shows the folder as unavailable.
- The incoming-transfer dialog says where files will go ("Accepted files go to <folder>").
- **Open file** works for files in a chosen folder too.

### Docs

- `PLATFORM_SUPPORT.md`: the save-folder behaviour and its fallback on Android.
- ADR-003 (mobile bridge): the new native functions (`setTheme`, folder pick, reset).
- `README.md`: one line on themes.

## Testing

- Shared package: contrast test for all themes; `resolveTheme` test.
- Desktop: vitest checks that switching theme updates the CSS variables, that the choice persists,
  and that icon-only buttons have accessible names. Existing tests keep passing.
- Phone: typecheck and lint. On the A15 and the Redmi:
  - each theme renders on every screen (screenshots)
  - pick a folder, receive a file, check its SHA-256 there
  - receive a same-named file and check it is renamed, not overwritten
  - revoke the folder's permission, receive again, and check it falls back with the message
  - reset to Downloads/XShare
- All existing Rust, TypeScript and UI checks stay green.

## Left to the builder

- Exact icon choice for each item, within Lucide.
- Exact Dark palette values, within the contrast test.
- If a Catppuccin colour fails contrast in a role (for example yellow text on a light
  background), use the nearest Catppuccin shade that passes, so the theme still reads as
  Catppuccin.
- Layout of the theme swatches.
- Wording of empty states, following the existing plain-sentence style.
