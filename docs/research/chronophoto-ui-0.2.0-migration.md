# `chronophoto-ui` `0.1.0` -> `0.2.0` Research Report & Migration Plan

- **Target consumer:** `crates/posthaze-ui` (`e:\Development\posthaze-download-manager\crates\posthaze-ui`)
- **Upstream design system:** `chronophoto-ui` (`e:\Development\chronophoto-ui`)
- **Date:** 2026-12-02

---

## 1. Executive Summary

`chronophoto-ui` `0.2.0` is a major architectural and component-library expansion over `v0.1.0` (`git diff v0.1.0..HEAD --stat`: **213 files changed, 43,105 insertions, 5,854 deletions**, plus uncommitted/untracked working-tree additions). It aligns with `gpui-kit` `0.10.0`, splits the flat `v0.1.0` modules into a 9-category modular feature-gated component library, introduces `chronophoto_ui::init(cx)` + `ChronoRootPlugin`, enforces explicit `ElementId` constructors and logical RTL `CellBorder::{Start, End}`, adds `ui_scale` (`0.75..=2.00`) and WCAG 2.2 AA/AAA high-contrast calibration, and ships 30+ new components.

### Dependency Source Note (Blocking Before Tagging)

- `crates/posthaze-ui/Cargo.toml:10` currently pins:
  ```toml
  chronophoto-ui = { git = "https://github.com/prag-matic/chronophoto-ui.git", tag = "v0.1.0" }
  ```
- In `e:\Development\chronophoto-ui`, `git tag -l` shows **only `v0.1.0`** (`v0.2.0` has not been tagged yet), `main` is **39 commits ahead of `origin/main`**, and the working tree contains **uncommitted modifications and untracked files** (including `src/motion/micro.rs`, `src/components/feedback/osd_banner.rs`, `src/components/forms/compact_slider/`, `src/components/forms/timeline_scrubber/`, `src/components/layout/viewport_slot.rs`, `src/components/overlays/preview_card.rs`).
- Until `chronophoto-ui` `0.2.0` is committed, tagged `v0.2.0`, and pushed, `posthaze-ui` must either:
  1. Temporarily point to the local checkout (`path = "../../../chronophoto-ui"`) for local migration work, or
  2. Commit/tag `v0.2.0` in `chronophoto-ui` and push before updating `tag = "v0.2.0"` in `crates/posthaze-ui/Cargo.toml:10`.

---

## 2. Breaking Changes & API Delta (`v0.1.0` -> `0.2.0`)

### 2.1 Crate Configuration, Features, and Re-exports

- **`Cargo.toml` (`e:\Development\chronophoto-ui\Cargo.toml:1-37`):**
  - `version = "0.2.0"`, `edition = "2024"`, `gpui-kit = "0.10.0"`.
  - `default = ["mica", "components-core"]`.
  - `mica = ["dep:windows-sys", "dep:raw-window-handle"]` gates Win32 DWM/High-Contrast APIs cleanly behind `#[cfg(all(target_os = "windows", feature = "mica"))]`.
  - Modular category features: `components-actions`, `components-indicators`, `components-navigation`, `components-forms`, `components-layout`, `components-overlays`, `components-menus`, `components-data`, `components-feedback`, bundled under `components-core` and `full`.
  - Optional tooling features: `test-support = ["gpui-kit/test-support"]`, `inspector = ["gpui-kit/inspector"]`.
- **Root exports & prelude (`src/lib.rs:5-22`, `src/prelude.rs:1-51`):**
  - Re-exports `pub use gpui_kit;` and `#[doc(hidden)] pub use gpui_kit as gpui;`.
  - Adds `pub mod a11y;`, `pub mod prelude;`, `pub mod root;`, and top-level `pub use root::{ChronoRootPlugin, ChronoToastExt, init};`.
  - `chronophoto_ui::prelude::*` provides core traits, tokens, palette/theme types, and `gpui_kit` primitives.

### 2.2 Application Bootstrap (`chronophoto_ui::init`) & `ChronoRootPlugin`

- **`src/root.rs:35-277`:**
  - `v0.1.0` called `gpui_kit::init(cx)` directly.
  - `0.2.0` introduces `chronophoto_ui::init(cx)`, which idempotently calls `gpui_kit::init(cx)`, initializes the global `Announcer`, and registers `ChronoRootPlugin` on `gpui_kit::base::Root`.
  - `ChronoRootPlugin` synchronizes `window.set_rem_size(px(16.0 * theme.typography.effective_ui_scale()))` in `RootPlugin::prepare`, and hosts `AnnouncerHost`, `TooltipOverlay` (`LayerPriority::TOOLTIP`), window-hosted `AlertDialog`/`Sheet`, and `ToastStack`.

### 2.3 Component Constructor & Method Breaking Changes

| Symbol | `v0.1.0` Usage | `0.2.0` Signature / Replacement | `chronophoto-ui` Source |
| :--- | :--- | :--- | :--- |
| `AlertBanner` | `AlertBanner::new(msg).id("...")` | `AlertBanner::new(id, msg)` (`.id(...)` method removed) | `src/components/indicators/alert_banner.rs:49` |
| `GridProgressTrack` | `GridProgressTrack::new()` | `GridProgressTrack::new(id)` | `src/components/indicators/progress_track.rs:47` |
| `ModalBackdrop` | `ModalBackdrop::new(card)` | `ModalBackdrop::new(id, card)` | `src/components/overlays/modal_backdrop.rs:88` |
| `CellBorder` | `CellBorder::Left` / `CellBorder::Right` | `CellBorder::Start` / `CellBorder::End` | `src/components/shared/tones.rs:100-110` |
| `GridBoxedButton` | `.height(px(...))` | Removed; use `ControlSized` (`.sm()`, `.md()`, `.lg()`) or `Styled::h(px(...))` | `src/components/actions/boxed_button.rs:45, 155-196` |

> [!NOTE]
> `MIGRATION.md:76,88` mentions `.xs()` on `ControlSized` and `#[non_exhaustive]` on `CellBorder` and `ControlSize`. In the actual `0.2.0` source (`src/components/shared/sizing.rs:13-21, 103-121` and `src/components/shared/tones.rs:100`), `ControlSize` only has `Sm` (`24px`), `Md` (`28px`), and `Lg` (`34px`)—there is no `.xs()`—and only `GridTone`, `BadgeTone`, `AlertTone`, and `NavRowTone` are marked `#[non_exhaustive]`.

### 2.4 Tokens, Theme, and Typography

- **Tokens (`src/tokens/mod.rs`, `src/tokens/style.rs`, `src/tokens/builders.rs`):**
  - Baseline constants (`SPACING_*`, `TYPE_*`, `RADIUS_*`, `SECTION_HEADER_HEIGHT`, `MODAL_FOOTER_HEIGHT`, `INDICATOR_BAR_WIDTH`, `DETENT_FLASH_MS`) remain exported at `chronophoto_ui::tokens::*`.
  - New constants: `FOCUS_RING_WIDTH` (`2px`), `FOCUS_RING_OFFSET` (`0px`), `MOTION_MICRO_MS` (`100`), `MOTION_STATE_MS` (`160`), `MOTION_OVERLAY_MS` (`180`).
  - New `#[non_exhaustive]` runtime bundle `DesignTokens` (`DesignTokens::CHRONO_DEFAULT`, `DesignTokens::COMPACT`) with `SpacingScale`, `TypeToken`, `TypeScale`, `RadiusScale`, `ChromeMetrics`, `MotionMetrics`, and `const fn with_*` builders.
- **Theme & Typography (`src/theme/mod.rs`, `src/theme/typography.rs`):**
  - `ChronoTheme` now carries `tokens: DesignTokens` (`ChronoTheme::with_tokens`, `ChronoTheme::apply_with_tokens`).
  - `ThemeTypography` adds `ui_scale: f32` (clamped `0.75..=2.00`, `.with_ui_scale()`), `font_fallbacks: Option<FontFallbacks>`, `tabular_nums: bool` (OpenType `tnum` via `font_features()`), `.scale(Pixels)`, and `.scale_token(TypeToken)`.

### 2.5 Platform / Win32 / High Contrast & Motion

- **Platform (`src/platform/mod.rs`, `coordinator.rs`, `high_contrast.rs`, `probe.rs`, `win32.rs`, `stub.rs`):**
  - Existing Posthaze-used functions (`mica_availability`, `apply_window_backdrop`, `spawn_mica_preference_listener`, `sync_theme_and_backdrops`, `sync_theme_and_backdrops_in_window`, `observe_window_backdrop_sync`, `is_forced_mica_polarity`, `MicaFallbackReason`) retain compatible signatures.
  - Additions: `window_hwnd_raw(window: &Window) -> Option<isize>` (`src/platform/mod.rs:28`), `high_contrast_palette()`, `assert_window_dark_mode()`, `Win32SysColors`, `synthesize_high_contrast_palette()`, and built-in `HIGH_CONTRAST_DARK` / `HIGH_CONTRAST_LIGHT` presets (`src/palette/presets/high_contrast.rs`).
- **Motion (`src/motion/mod.rs`, `panel.rs`, `pulse.rs`, `scalar.rs`, `micro.rs`):**
  - `DecayPulse`, `InterpolatedScalar`, and `PanelMotion` remain intact.
  - Uncommitted addition `src/motion/micro.rs` adds `chrono_spring`, `chrono_transition`, `blend_hsla`, `DetentState`, `use_detent_state`, and `enter_progress` (all `cx.reduce_motion()`-aware).

---

## 3. Current `posthaze-ui` Usage Inventory

Every `chronophoto_ui` import and breaking call site in `crates/posthaze-ui`:

| File | Current Imports & Usages | Breaking Sites in `0.2.0` |
| :--- | :--- | :--- |
| `crates/posthaze-ui/Cargo.toml` | `chronophoto-ui` git `tag = "v0.1.0"` (`L10`); `gpui-kit = "0.10.0"` (`L13`) | Update `chronophoto-ui` source to `0.2.0` |
| `src/assets.rs` | `CompositeAssetSource` (`L6`, `L47`) | None (compatible) |
| `src/motion.rs` | `DecayPulse`, `InterpolatedScalar`, `PanelMotion` (`L9`) | None (compatible) |
| `src/platform_hooks.rs` | `PaletteTone`, `ThemeBackdrop` (`L6`), `apply_window_backdrop` (`L128`) | None (optional: `window_hwnd_raw` can replace `win32_hwnd` at `L86-93`) |
| `src/preflight_window.rs` | `BrandPlate`, `PaletteTone`, `ThemeBackdrop`, `platform::*`, `ChronoAppExt`, `TYPE_HEADER` (`L5-12`) | None directly (note `Root` caveat in §6) |
| `src/settings_window.rs` | `BrandPlate`, `PaletteTone`, `ThemeBackdrop`, `platform::*`, `ChronoAppExt`, `TYPE_HEADER` (`L3-10`) | None directly (note `Root` caveat in §6) |
| `src/context_menu.rs` | `GridDropdownSurface` (`L5`, `L261`), `ChronoAppExt` (`L6`), `RADIUS_BADGE`, `TYPE_BODY` (`L7`) | None (compatible) |
| `src/main.rs` | `gpui_kit::init(cx)` (`L106`); `GridCellButton`, `AlertBanner`, `GridStatusDot`, `BrandPlate`, `SplitSash`, `platform::*`, `ChronoAppExt`, `TYPE_HEADER`, `TYPE_MICRO` (`L31-39`) | - `gpui_kit::init(cx)` (`L106`) -> `chronophoto_ui::init(cx)`<br>- `AlertBanner::new(msg).id("status-banner")` (`L2384-2385`) -> `AlertBanner::new("status-banner", msg)`<br>- `CellBorder::Left` (`L2392`) -> `CellBorder::Start` |
| `src/inspector.rs` | `GridCellButton`, `AlertBanner`, `GridBadge`, `GridProgressTrack`, `GridStatusDot`, `GridSectionHeader`, tones/borders, `ChronoAppExt`, `TYPE_*` (`L5-12`) | - `CellBorder::Left` (`L117, L141, L294, L307`) -> `CellBorder::Start`<br>- `AlertBanner::new(msg).id("errata-diagnostic-text")` (`L283-284`) -> `AlertBanner::new("errata-diagnostic-text", msg)`<br>- `GridProgressTrack::new()` (`L369`) -> `GridProgressTrack::new("inspector-progress")` |
| `src/modals.rs` | `GridCellButton`, `GridCompactInputRow`, `GridInputBox`, `GridBadge`, `GridProgressTrack`, `GridStatusDot`, `GridKvRow`, `GridCheckOptionRow`, `GridModalFooter`, `ModalBackdrop`, `ModalPlate`, tones/borders, `ChronoAppExt`, `RADIUS_*`, `TYPE_*` (`L6-16`) | - `CellBorder::Left` / `Right` (`L318, L410, L420, L428, L726, L737, L959, L981, L1066, L1078, L1087, L1158, L1166, L1209, L1220, L1311, L1323, L1365, L1607, L1617, L1630, L1782, L1790` — 23 sites) -> `Start` / `End`<br>- `GridProgressTrack::new()` (`L993`) -> `GridProgressTrack::new("probe-segments-track")`<br>- `ModalBackdrop::new(card)` (`L1410, L1747`) -> `ModalBackdrop::new("...", card)`<br>- `GridBoxedButton::height(px(26.0))` (`L1942`) -> `.sm()` or `.h(px(26.0))` |
| `src/settings_modal.rs` | `GridBoxedButton`, `GridCellButton`, `GridInputBox`, `GridBadge`, `GridProgressTrack`, `GridSelectionBar`, `GridKvRow`, `GridSectionHeader`, `GridNavRow`, `GridModalFooter`, tones/borders, `palette::*`, `platform::*`, `ChronoAppExt`, `TYPE_*` (`L5-19`) | - `CellBorder::Left` / `Right` (`L1103, L1112, L1120, L1421, L1853, L2011, L2028, L2044, L2350, L2376` — 10 sites) -> `Start` / `End`<br>- `GridBoxedButton::height(px(...))` (`L1436, L3038, L3049, L3100, L3216, L3227, L3238, L3309, L3330, L3357, L3387` — 11 sites) -> `.md()` / `.lg()` or `.h(px(...))`<br>- `GridProgressTrack::new()` (`L3288`) -> `GridProgressTrack::new("updater-progress-track")` |
| `src/sidebar.rs` | `GridCellButton`, `GridSelectionBar`, `GridStatusDot`, `GridKvRow`, `GridSectionHeader`, `GridNavRow`, tones/borders, `ChronoAppExt`, `TYPE_*` (`L3-9`) | - `CellBorder::Right` (`L314`) -> `CellBorder::End` |
| `src/table.rs` | `GridBoxedButton`, `GridCellButton`, `GridInputBox`, `GridBadge`, `GridProgressTrack`, `GridSelectionBar`, `GridCheckOptionRow`, `GridDropdownSurface`, tones/borders, `ThemePalette`, `ChronoAppExt`, `TYPE_*` (`L6-13`) | - `CellBorder::Left` / `Right` (`L275, L382, L398, L414, L430, L452, L463, L477, L490, L575, L596` — 11 sites) -> `Start` / `End`<br>- `GridBoxedButton::height(px(36.0))` (`L668, L680`) -> `.lg()` or `.h(px(36.0))`<br>- `GridProgressTrack::new()` (`L1114`) -> `GridProgressTrack::new(("row-progress", row_id))` |

---

## 4. Step-by-Step Migration Plan

Execute in order so `posthaze-ui` compiles cleanly before any optional feature adoption:

### Phase 1 — Dependency & Feature Wiring
1. In `e:\Development\chronophoto-ui`, decide between committing/tagging `v0.2.0` (recommended before any release) or using a local path dependency during development.
2. Update `crates/posthaze-ui/Cargo.toml:10`:
   - Local dev: `chronophoto-ui = { path = "../../../chronophoto-ui" }` (default features enable `mica` + `components-core`), or
   - Tagged release: `chronophoto-ui = { git = "https://github.com/prag-matic/chronophoto-ui.git", tag = "v0.2.0" }`.

### Phase 2 — Bootstrap & Root Registration
1. In `crates/posthaze-ui/src/main.rs:106`, replace `gpui_kit::init(cx);` with `chronophoto_ui::init(cx);`.
2. *(Recommended if adopting `ChronoRootPlugin`-hosted `ToastStack`, `GridTooltip`, or `AnnouncerHost`)*: Wrap window root views in `gpui_kit::base::Root::new(view, window, cx)` inside `open_window` in `main.rs:128`, `preflight_window.rs:100`, and `settings_window.rs:90`.

### Phase 3 — Mechanical Breaking API Fixes
1. **Logical `CellBorder`:** Replace all 46 occurrences of `CellBorder::Left` -> `CellBorder::Start` and `CellBorder::Right` -> `CellBorder::End` across `inspector.rs`, `main.rs`, `modals.rs`, `settings_modal.rs`, `sidebar.rs`, and `table.rs`.
2. **`AlertBanner::new(id, msg)`:**
   - `src/main.rs:2384-2385`: `AlertBanner::new("status-banner", msg)` (remove `.id("status-banner")`).
   - `src/inspector.rs:283-284`: `AlertBanner::new("errata-diagnostic-text", msg)` (remove `.id("errata-diagnostic-text")`).
3. **`GridProgressTrack::new(id)`:**
   - `src/inspector.rs:369`: `GridProgressTrack::new("inspector-progress")`.
   - `src/modals.rs:993`: `GridProgressTrack::new("probe-segments-track")`.
   - `src/settings_modal.rs:3288`: `GridProgressTrack::new("updater-progress-track")`.
   - `src/table.rs:1114`: `GridProgressTrack::new(("row-progress", row.id.as_str()))` (or unique row key).
4. **`ModalBackdrop::new(id, card)`:**
   - `src/modals.rs:1410`: `ModalBackdrop::new("preflight-modal-backdrop", card)`.
   - `src/modals.rs:1747`: `ModalBackdrop::new("confirm-modal-backdrop", card)`.
5. **`GridBoxedButton` sizing:**
   - Replace `.height(px(26.0))` (`modals.rs:1942`) with `.sm()` or `.h(px(26.0))`.
   - Replace `.height(px(28.0))` (`settings_modal.rs:1436, 3100`) with `.md()` (note: requires `use chronophoto_ui::components::shared::ControlSized as _;` or `chronophoto_ui::prelude::*;`).
   - Replace `.height(px(30.0))` (`settings_modal.rs:3038, 3049, 3216, 3227, 3238, 3309, 3330, 3357, 3387`) with `.md()` / `.lg()` or `.h(px(30.0))`.
   - Replace `.height(px(36.0))` (`table.rs:668, 680`) with `.lg()` (`34px`) or `.h(px(36.0))`.

### Phase 4 — Verification Commands
Run from `e:\Development\posthaze-download-manager`:
```powershell
cargo check -p posthaze-ui
cargo test -p posthaze-ui
$env:RUSTDOCFLAGS="-D warnings"; cargo doc --workspace --no-deps
./scripts/check-repo.ps1
```

### Phase 5 — Progressive `0.2.0` Enhancements (Optional)
- Adopt `ChronoTheme` `ui_scale` (`ThemeTypography::with_ui_scale`), `HIGH_CONTRAST_DARK`/`HIGH_CONTRAST_LIGHT` or `high_contrast_palette()`, and `window_hwnd_raw` in `platform_hooks.rs` / `drag_drop.rs`.
- Incrementally replace hand-rolled controls with `0.2.0` components listed in §5.

---

## 5. Recommended New `chronophoto-ui` `0.2.0` Elements for `posthaze-ui`

### 5.1 High-Value Adoption Candidates

| `0.2.0` Component (`chronophoto_ui::components::...`) | Target `posthaze-ui` Surface | Why It Fits & Caveats |
| :--- | :--- | :--- |
| `forms::Switch` | `settings_modal.rs:1340-1401` (`setting_toggle_row`) | Replaces the hand-rolled `34x18` pill toggle with a `0px` shutter-housing switch featuring spring shuttle animation, `reduce_motion`, keyboard focus ring, and AccessKit role. |
| `actions::SegmentedControl` + `SegmentItem` | `settings_modal.rs:1403-1424` (`choice_btn` strips) | Replaces ad-hoc `GridCellButton` strips for mutually exclusive choices (e.g., density/theme/conflict modes) with built-in roving focus and selection state. |
| `navigation::Tabs` + `TabItem` | `settings_modal.rs:41` (`SettingsTab` rail/strip) | Standardizes `General`, `Downloads`, `Network`, `Automation`, `Interface`, `Reset` navigation with `TabsVariant::Line` or `Segmented` and keyboard arrow navigation. |
| `layout::EmptyState` | `table.rs:628-695` (empty queue / no matching downloads) | Directly replaces the custom centered icon + heading + description + `GridBoxedButton` stack with `ui_scale`-aware tokens and `Role::Region`. |
| `feedback::{ToastItem, ToastStack}` + `ChronoToastExt::push_toast` | `main.rs` (clipboard probe, checksum pass/fail, settings saved, update ready) | Non-blocking transient feedback at `LayerPriority::TOAST` with `LiveRegion` screen-reader announcements. **Caveat:** requires `ChronoRootPlugin` via `Root::new` in `open_window`. |
| `menus::{ChronoContextMenuExt, PopupMenu, PopupMenuItem, ChronoDropdownMenu}` | `context_menu.rs:261-315`, `table.rs:1516-1575` (category dropdown) | Replaces manual `GridDropdownSurface` item rendering with `0px`-skinned `PopupMenu`, keyboard navigation, and submenu support. |
| `menus::{CommandPalette, CommandItem, CommandState}` | `main.rs` (`Ctrl+K` quick actions) | High-leverage power-user launcher for queue actions (Paste URL, Pause/Resume All, Jump to Download, Open Settings, Switch Theme). |
| `forms::NumberInput` & `forms::Select` | `settings_modal.rs` (max concurrent downloads, connections, speed limits, proxy/category selects) | Replaces raw `GridInputBox` numeric parsing and custom dropdowns with validated numeric stepping and `SelectState`. |
| `navigation::{Accordion, AccordionItem, Collapsible}` | `modals.rs` (Pre-Flight custom headers / expected checksum), `settings_modal.rs` (Reset / Automation advanced panels) | Keeps dense modals scannable while preserving keyboard-accessible disclosure. |
| `feedback::Spinner` | `modals.rs` (active HTTP pre-flight probe & `modals.rs:1402` checksum hashing) | Gives clear indeterminate activity feedback alongside or inside `GridProgressTrack`. |
| `navigation::ScrollArea` | `table.rs:15`, `settings_modal.rs` | Wraps `gpui_kit::base::Scrollbar` with `ChronoTheme` styling and RTL support. |
| `layout::{WindowTitleBar, StatusBar}` | `main.rs:2520-2587` (title bar & bottom telemetry) | `WindowTitleBar` preserves `.transparent_under_mica(true)`; `StatusBar` gives `.start`/`.center`/`.end` slots with `Role::ContentInfo` and wrapping. |
| `platform::window_hwnd_raw` | `platform_hooks.rs:86-93`, `drag_drop.rs:96-102` | Eliminates duplicate `HasWindowHandle` -> `HWND` boilerplate in `posthaze-ui`. |
| `motion::micro::{chrono_spring, chrono_transition, blend_hsla}` | `motion.rs` / interactive hover & detent flashes | `reduce_motion`-aware micro-animations if `posthaze-ui` expands beyond `PanelMotion` / `DecayPulse`. |

### 5.2 Elements Not Recommended for Immediate Adoption

- **`forms::TimelineScrubber`, `forms::CompactSlider`, `layout::ViewportSlot`, `overlays::PreviewCard`, `feedback::OsdBanner`:** Designed for media playback/NLE viewports; not a natural fit for a download manager queue.
- **`forms::{Calendar, DatePicker, TimeField}`:** No date/time scheduling UI currently exists in `posthaze-ui`.
- **`layout::ResizablePaneGroup`:** `main.rs:2339-2430` already has custom `PanelMotion` collapse/expand + `RAIL_SIDEBAR_WIDTH` snap logic around `SplitSash`; keep `SplitSash` unless refactoring sidebar/inspector state.

---

## 6. Risks & Open Questions

1. **Uncommitted & Untagged `chronophoto-ui` `0.2.0`:** `e:\Development\chronophoto-ui` has uncommitted edits, untracked media/micro-motion modules, 39 unpushed commits, and no `v0.2.0` git tag. `Cargo.toml` cannot pin `tag = "v0.2.0"` until upstream is finalized and pushed.
2. **`gpui_kit::base::Root` Mounting in `posthaze-ui`:** `main.rs:128`, `preflight_window.rs:100`, and `settings_window.rs:90` return the view entity directly from `open_window` without `Root::new(view, window, cx)`. `ChronoRootPlugin` (which drives `ToastStack`, `TooltipOverlay`, `AnnouncerHost`, and `window.set_rem_size` scaling) only mounts inside `Root`. Verify whether `Root::new` should be adopted in all three `open_window` call sites.
3. **`ui_scale` vs. Hardcoded `px(...)` in `posthaze-ui`:** `posthaze-ui` uses unscaled `TYPE_*` constants (`TYPE_MICRO`, `TYPE_BODY`, etc.) and fixed `px(...)` heights across `table.rs`, `modals.rs`, `sidebar.rs`, and `settings_modal.rs`. Enabling `ThemeTypography::with_ui_scale` without migrating those call sites to `chrono.typography.scale_token(...)` / `scale(...)` will cause mixed scaling.
4. **`gpui-kit` Direct Dependency Overlap:** `crates/posthaze-ui/Cargo.toml:13` depends on `gpui-kit = "0.10.0"` directly, matching `chronophoto-ui` `0.2.0`. Keeping versions aligned avoids duplicate `gpui-kit` compilation, or `posthaze-ui` can import via `chronophoto_ui::gpui_kit`.
5. **`MIGRATION.md` Doc Drift:** Upstream `MIGRATION.md` references `.xs()` on `ControlSized` and `#[non_exhaustive]` on `CellBorder`/`ControlSize`, which do not match `src/components/shared/sizing.rs` and `tones.rs`. Rely on compiler diagnostics and source definitions rather than `MIGRATION.md` for those two details.
