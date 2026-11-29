# Cinder UI, UX, and Performance Audit

## Scope

Static audit of the Cinder desktop UI and overlay code. The review covers startup, rendering, navigation, responsive layout, controls, state feedback, and performance-sensitive paths. No interactive visual session was run, so visual findings are inferred from the layout and rendering code.

## Critical findings

### P0 — UI-thread asset mutex spans full-frame rendering

`CinderApp::update` locks `SharedAssets` before rendering Analytics or Matches and holds it through the entire view draw.

- [app.rs:1993](bg-overlay-ui/src/cinder/app.rs:1993)
- [app.rs:1997](bg-overlay-ui/src/cinder/app.rs:1997)
- [app.rs:2009](bg-overlay-ui/src/cinder/app.rs:2009)

If an asset worker is decoding, downloading, retrying, or trimming textures while the UI is drawing, the frame waits on the mutex. This conflicts with the zero UI-thread blocking mandate.

**Improvement**

Split immutable render snapshots from mutable asset operations. Use short-lived swaps for texture handles and never hold the asset lock across `analytics.show` or `matches.show`.

### P0 — Startup performs synchronous disk reads before the first frame

Startup calls configuration loading and theme setup synchronously.

- [app.rs:369](bg-overlay-ui/src/cinder/app.rs:369)
- [app.rs:370](bg-overlay-ui/src/cinder/app.rs:370)
- [theme.rs:190](bg-overlay-ui/src/cinder/theme.rs:190)
- [theme.rs:220](bg-overlay-ui/src/cinder/theme.rs:220)

`setup_fonts` reads three Windows font files on the startup path. `CinderConfig::load` is also synchronous. The repository mandate explicitly requires `CinderApp::new` to avoid blocking filesystem work before the first interactive frame.

**Improvement**

Paint the first frame with embedded fonts and default config, then hydrate user config and system font overrides asynchronously.

### P1 — Matches table is not responsive below 760 px

The view forces a minimum width larger than the available viewport.

- [matches.rs:397](bg-overlay-ui/src/cinder/matches.rs:397)
- [matches.rs:402](bg-overlay-ui/src/cinder/matches.rs:402)

On a compact window this causes horizontal clipping or an invisible overflow region. The toolbar also combines search, mode filters, Sandbox, row count, migration state, and upgrade warnings in one line.

**Improvement**

- Replace the table with stacked match cards below a breakpoint.
- Move migration and warning text into a collapsible status row.
- Keep search and mode filters on separate rows.
- Make the board preview horizontally scrollable independently.

### P1 — Error and status feedback is too passive

The title bar uses abbreviated status strings such as `HS: Logs off`, `HS: Logs missing`, and `HS: In Match`.

- [app.rs:2469](bg-overlay-ui/src/cinder/app.rs:2469)

The reason, consequence, and recovery path are mostly hidden behind hover text. Users must infer that Settings fixes the problem. The storage warning is also a single-line banner with no prioritization or truncation behavior.

- [app.rs:1957](bg-overlay-ui/src/cinder/app.rs:1957)

**Improvement**

Use explicit labels such as `Hearthstone logs disabled`, `Log folder not found`, `Waiting for Power.log`, and `Live match detected`, with a visible recovery action and a short explanation in Settings.

### P1 — Custom controls have weak keyboard and accessibility semantics

Navigation links and actions are manually painted with `Sense::click`.

- [theme.rs:396](bg-overlay-ui/src/cinder/theme.rs:396)
- [theme.rs:431](bg-overlay-ui/src/cinder/theme.rs:431)
- [theme.rs:458](bg-overlay-ui/src/cinder/theme.rs:458)

They have no visible focus state, semantic button role, keyboard affordance, or focus ring. This affects primary navigation, title-bar actions, filters, and simulator controls.

**Improvement**

Use egui widgets where possible, or add focus state, keyboard activation, accessible labels, and persistent pressed/selected states to custom controls.

## High-impact UX inconsistencies

### Navigation and filtering

- Analytics uses text-like links for mode, metric, and time range filters. Matches uses the same visual pattern for mode filters, but Sandbox is rendered as a bordered action. The hierarchy is inconsistent across screens.
- The active underline is the primary selected-state indicator and is easy to miss in the dark theme.
- Disabled Solo/Duos filters are rendered as labels with hover explanations, while other unavailable controls are hidden entirely.
- Analytics only shows MMR/Placement controls when at least two MMR points exist. The UI silently changes shape based on data availability.
- There is no persistent indication of the active filters in the chart area beyond the small top navigation row.

Evidence: [analytics.rs:249](bg-overlay-ui/src/cinder/analytics.rs:249), [analytics.rs:279](bg-overlay-ui/src/cinder/analytics.rs:279), [matches.rs:330](bg-overlay-ui/src/cinder/matches.rs:330)

### Empty states miss onboarding opportunities

Analytics empty states mostly say to play a game with Hearthstone open.

- [analytics.rs:471](bg-overlay-ui/src/cinder/analytics.rs:471)

They do not expose the next actionable setup step, such as detecting the log directory, enabling Power.log, opening Settings, retrying detection, or verifying Hearthstone installation. This is the most important first-run path for a companion app.

### Settings has hidden behavior

The logs directory commits whenever the text field loses focus.

- [settings.rs:159](bg-overlay-ui/src/cinder/settings.rs:159)

Accidental edits are easy and there is no explicit Save or Apply affordance. Auto-Detect sits beside the path field without clearly explaining precedence between manual entry, detection, and clearing.

The Settings page changes from two columns to one at `1180px`.

- [settings.rs:53](bg-overlay-ui/src/cinder/settings.rs:53)

This breakpoint is abrupt and likely produces a large layout jump while resizing.

### Simulator complexity is concentrated into one surface

The simulator contains pickers, editors, optimizer controls, replay controls, and inspector panels in one interaction model.

- [simulator.rs:2593](bg-overlay-ui/src/cinder/simulator.rs:2593)
- [simulator.rs:5751](bg-overlay-ui/src/cinder/simulator.rs:5751)
- [simulator.rs:6337](bg-overlay-ui/src/cinder/simulator.rs:6337)

The main missed opportunity is guided progression. A new user has no obvious sequence such as choosing a hero, building the friendly board, adding the opponent board, adding modifiers, running the simulation, and inspecting order advice. The surface is optimized for returning expert users.

## Visual-system inconsistencies

- The design mandate calls for pure OLED black and warm paper light mode, but the dark palette introduces several near-black surfaces and blue-gray fills. This may be intentional, but it weakens the stated OLED identity.
- Typography mixes proportional UI text, monospace labels, custom Hearthstone display fonts, and system fonts without clear semantic rules.
- `TYPE_BODY` is 13px and `TYPE_EYEBROW` is 11px. Combined with thin hairlines and muted colors, this reduces legibility in the primary app window.
- Scrollbars are configured as 4px floating bars.

  - [theme.rs:359](bg-overlay-ui/src/cinder/theme.rs:359)

  This improves visual cleanliness but reduces discoverability and mouse targeting.
- Hover is used heavily to communicate interactivity. Many actions have no persistent affordance until the pointer reaches them.

## Performance opportunities

### Avoid repeated full-frame asset warming

When the companion becomes visible, the app warms summaries, live simulation, and match records under one asset lock.

- [app.rs:1908](bg-overlay-ui/src/cinder/app.rs:1908)

This can create a noticeable hitch when reopening the window after a large history load.

**Improvement**

Use a budgeted queue with a small number of assets per frame or a background decode/upload pipeline.

### Reduce duplicated state reads

The update path separately locks storage error, asset failure state, and assets again for rendering.

- [app.rs:1919](bg-overlay-ui/src/cinder/app.rs:1919)
- [app.rs:1920](bg-overlay-ui/src/cinder/app.rs:1920)
- [app.rs:1997](bg-overlay-ui/src/cinder/app.rs:1997)

Snapshot these values once per state revision and render from immutable data.

### Preserve the process-discovery architecture

The Windows tracker scans Hearthstone processes at one-second intervals.

- [workers.rs:2655](bg-overlay-ui/src/cinder/workers.rs:2655)
- [workers.rs:2671](bg-overlay-ui/src/cinder/workers.rs:2671)

This satisfies the repository minimum discovery interval. The event-driven repaint approach is also generally present and should be preserved.

## Missed product opportunities

- First-run setup wizard that detects the log directory and enables logging.
- Persistent Live Match workspace that opens directly into the current round.
- One-click post-match summary before full match detail.
- One-click replay from match history.
- Saved simulator scenarios and recently used boards.
- Pinned next-decision card during recruit phase.
- Confidence indicator for inferred start-of-combat summons, ghosts, and partial simulation effects.
- Data freshness label for analytics and MMR.
- Export/share actions for match summaries and simulator results.
- Search results that explain why a card or modifier matched.
- User-configurable density mode for laptop screens.
- Keyboard shortcut overlay for power users.

## Recommended priority order

1. Remove the full-frame `SharedAssets` lock.
2. Move config and system-font reads off the startup path.
3. Fix the Matches layout below 760px.
4. Add first-run log setup and explicit recovery actions.
5. Add focus and keyboard semantics to custom controls.
6. Rework Simulator into a guided workflow with persistent state and clearer stages.
7. Standardize control hierarchy, typography roles, and selected states across Analytics, Matches, Settings, and Simulator.
