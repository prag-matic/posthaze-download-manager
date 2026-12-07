//! Dedicated IDM-style `DownloadProgressWindow` and its deduplicating window registry.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chronophoto_ui::ChronoToastExt;
use chronophoto_ui::components::actions::{GridBoxedButton, GridCellButton};
use chronophoto_ui::components::feedback::Spinner;
use chronophoto_ui::components::forms::{
    Checkbox, CheckboxState, GridCompactInputRow, NumberInput, Switch,
};
use chronophoto_ui::components::indicators::{GridBadge, GridStatusDot};
use chronophoto_ui::components::layout::{
    BrandPlate, PaneBay, PaneBayTone, PanePlate, PanePlateTone, TitleBarPill, TitleBarVariant,
    WindowTitleBar,
};
use chronophoto_ui::components::navigation::{
    ScrollArea, Scrollbar, ScrollbarMode, TabItem, Tabs, TabsVariant,
};
use chronophoto_ui::components::overlays::GridModalFooter;
use chronophoto_ui::components::shared::{BadgeTone, CellBorder, ControlSized as _, GridTone};
use chronophoto_ui::palette::{PaletteTone, ThemeBackdrop, ThemePalette};
use chronophoto_ui::platform::{
    apply_window_backdrop, assert_window_dark_mode, is_forced_mica_polarity,
    sync_theme_and_backdrops,
};
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::{RADIUS_CONTROL, TYPE_BODY, TYPE_HEADER, TYPE_MICRO};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::Theme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use posthaze_engine::{
    DownloadId, DownloadRecord, DownloadState, FileChecksums, SegmentProgress, Settings,
    parse_expected_checksum,
};

use crate::PosthazeApp;
use crate::assets::BRAND_LOGO_SVG;
use crate::inspector::{
    InspectorStatsSummary, nice_speed_ceiling, paint_speed_oscilloscope, render_byte_map_ruler,
};
use crate::motion::RowMotionSample;
use crate::notifications::{checksum_copied_toast, integrity_result_toast};
use crate::view_model::{
    DownloadRowView, SpeedHistory, format_bytes, format_eta, format_speed,
};

const PROGRESS_WINDOW_WIDTH: f32 = 560.0;
const PROGRESS_WINDOW_HEIGHT: f32 = 615.0;
const PROGRESS_WINDOW_COLLAPSED_HEIGHT: f32 = 382.0;
const PROGRESS_WINDOW_MIN_WIDTH: f32 = 500.0;
const PROGRESS_WINDOW_MIN_HEIGHT: f32 = 340.0;

/// Tabs inside [`DownloadProgressWindow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ProgressWindowTab {
    /// Live throughput oscilloscope.
    #[default]
    Status,
    /// Per-`Segment` connection status table.
    Connections,
    /// Per-`Download` speed limiter controls (Ticket 04).
    SpeedLimiter,
    /// Post-completion automation checkboxes.
    OptionsOnCompletion,
    /// Target path, headers/metadata, and `Integrity Checksum` verification.
    DetailsAndChecksums,
}

/// Actions to execute automatically when a `Download` transitions to `Completed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CompletionActions {
    pub(crate) open_file: bool,
    pub(crate) open_folder: bool,
    pub(crate) close_window: bool,
}

/// Per-window post-completion automation options and at-most-once trigger state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProgressWindowCompletionOptions {
    pub(crate) close_on_complete: bool,
    pub(crate) open_file_on_complete: bool,
    pub(crate) open_folder_on_complete: bool,
    executed: bool,
}

impl ProgressWindowCompletionOptions {
    /// Initializes completion options from persisted [`Settings`] and the `Download`'s initial state.
    pub(crate) fn from_settings(settings: &Settings, initial_state: Option<DownloadState>) -> Self {
        Self {
            close_on_complete: settings.progress_window_close_on_complete,
            open_file_on_complete: false,
            open_folder_on_complete: false,
            executed: initial_state == Some(DownloadState::Completed),
        }
    }

    /// Evaluates a newly observed [`DownloadState`] and returns any completion actions to run once.
    pub(crate) fn on_state_observed(&mut self, next: DownloadState) -> CompletionActions {
        if self.executed || next != DownloadState::Completed {
            return CompletionActions::default();
        }
        self.executed = true;
        CompletionActions {
            open_file: self.open_file_on_complete,
            open_folder: self.open_folder_on_complete,
            close_window: self.close_on_complete,
        }
    }
}

/// Handle pair for an open [`DownloadProgressWindow`].
#[derive(Clone)]
pub(crate) struct ProgressWindowHandle {
    pub(crate) window: AnyWindowHandle,
    pub(crate) entity: WeakEntity<DownloadProgressWindow>,
}

/// Result of looking up a [`DownloadId`] in [`ProgressWindowRegistry`].
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum RegistryLookup<H> {
    /// A window is already open for this `DownloadId`.
    Existing(H),
    /// No window is open; caller should open one using `cascade_idx`.
    New { cascade_idx: usize },
}

/// Deduplicating registry of open [`DownloadProgressWindow`] handles keyed by [`DownloadId`].
#[derive(Debug)]
pub(crate) struct ProgressWindowRegistry<H> {
    windows: HashMap<DownloadId, H>,
    next_cascade: usize,
}

impl<H> Default for ProgressWindowRegistry<H> {
    fn default() -> Self {
        Self {
            windows: HashMap::new(),
            next_cascade: 0,
        }
    }
}

impl<H> ProgressWindowRegistry<H> {
    /// Allocates and returns the next cascade index from `next_cascade`.
    fn next_cascade_index(next_cascade: &mut usize) -> usize {
        let cascade_idx = *next_cascade;
        *next_cascade = next_cascade.wrapping_add(1);
        cascade_idx
    }

    /// Checks whether `id` already has an open window, or allocates the next cascade index.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn begin_open(&mut self, id: &DownloadId) -> RegistryLookup<&H> {
        if let Some(existing) = self.windows.get(id) {
            RegistryLookup::Existing(existing)
        } else {
            RegistryLookup::New {
                cascade_idx: Self::next_cascade_index(&mut self.next_cascade),
            }
        }
    }

    /// Removes any stale handle for `id` and allocates the next cascade index.
    pub(crate) fn remove_and_allocate(&mut self, id: &DownloadId) -> usize {
        self.windows.remove(id);
        Self::next_cascade_index(&mut self.next_cascade)
    }

    /// Registers an open window handle for `id`.
    pub(crate) fn insert(&mut self, id: DownloadId, handle: H) {
        self.windows.insert(id, handle);
    }

    /// Removes the window handle for `id` when closed.
    pub(crate) fn remove(&mut self, id: &DownloadId) -> Option<H> {
        self.windows.remove(id)
    }

    /// Returns the window handle for `id`, if open.
    pub(crate) fn get(&self, id: &DownloadId) -> Option<&H> {
        self.windows.get(id)
    }

    /// Iterates over all open `(DownloadId, handle)` pairs.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&DownloadId, &H)> {
        self.windows.iter()
    }

    /// Returns the number of currently tracked open progress windows.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.windows.len()
    }

    /// Computes the `(x, y)` cascade offset in pixels for `cascade_idx`.
    pub(crate) fn cascade_offset(cascade_idx: usize) -> f32 {
        ((cascade_idx % 8) as f32) * 28.0
    }
}

/// Parses and resolves the effective per-`Download` speed limit in KiB/s (`0` = unlimited).
pub(crate) fn resolve_speed_limit_kib(enabled: bool, raw_input: &str) -> Result<u64, &'static str> {
    if !enabled {
        return Ok(0);
    }
    raw_input
        .trim()
        .parse::<u64>()
        .map_err(|_| "Enter a whole number in KiB/s (0 = unlimited).")
}

/// Standalone, per-`Download` IDM-style progress and connection telemetry window.
pub(crate) struct DownloadProgressWindow {
    download_id: DownloadId,
    active_tab: ProgressWindowTab,
    tabs_expanded: bool,
    expanded_window_height: f32,
    completion_options: ProgressWindowCompletionOptions,
    checksums: Option<FileChecksums>,
    checksums_computing: bool,
    checksum_error: Option<String>,
    expected_checksum_input: Entity<InputState>,
    main_app: WeakEntity<PosthazeApp>,
    focus_handle: FocusHandle,
    speed_limit_enabled: bool,
    speed_limit_input: Entity<InputState>,
    speed_limit_error: Option<String>,
    connections_scroll: ScrollHandle,
    details_scroll: ScrollHandle,
    _appearance_subscription: Subscription,
}

struct ProgressViewSnapshot {
    row: Option<DownloadRowView>,
    record: Option<DownloadRecord>,
    segments: Vec<SegmentProgress>,
    speed_history: Option<SpeedHistory>,
    motion: RowMotionSample,
    global_speed_limit_kib: u64,
}

/// Initial snapshot passed from `PosthazeApp` when opening a [`DownloadProgressWindow`],
/// avoiding re-entrant `main_app` reads while `PosthazeApp` is being updated.
pub(crate) struct ProgressWindowInit {
    pub(crate) initial_limit_kib: u64,
    pub(crate) close_on_complete: bool,
    pub(crate) initial_state: Option<DownloadState>,
    pub(crate) theme_selection: (String, Option<String>),
}

impl DownloadProgressWindow {
    /// Opens a cascaded `DownloadProgressWindow` for `download_id`.
    pub(crate) fn open(
        download_id: DownloadId,
        cascade_idx: usize,
        init: ProgressWindowInit,
        main_app: WeakEntity<PosthazeApp>,
        cx: &mut App,
    ) -> Option<ProgressWindowHandle> {
        let mut bounds = Bounds::centered(
            None,
            size(px(PROGRESS_WINDOW_WIDTH), px(PROGRESS_WINDOW_HEIGHT)),
            cx,
        );
        let offset = ProgressWindowRegistry::<ProgressWindowHandle>::cascade_offset(cascade_idx);
        bounds.origin.x += px(offset);
        bounds.origin.y += px(offset);

        let active_palette = cx.chrono().palette;
        let theme_selection = init.theme_selection.clone();

        let mut options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_background: active_palette.backdrop.to_window_background(),
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_resizable: true,
            window_min_size: Some(size(
                px(PROGRESS_WINDOW_MIN_WIDTH),
                px(PROGRESS_WINDOW_MIN_HEIGHT),
            )),
            ..WindowTitleBar::window_options()
        };
        if let Some(tb) = options.titlebar.as_mut() {
            tb.title = Some("Download Progress".into());
        }

        let mut window_entity: Option<Entity<DownloadProgressWindow>> = None;
        let Ok((handle, _)) = gpui_kit::open_window(options, cx, |window, cx| {
            let entity = cx.new(|cx| {
                Self::new(download_id, init, main_app, window, cx)
            });
            window_entity = Some(entity.clone());
            window.activate_window();
            cx.new(|cx| gpui_kit::base::Root::new(entity, window, cx))
        }) else {
            return None;
        };
        let entity = window_entity?;

        let backdrop_failed = handle
            .update(cx, |_, window, _| {
                let res = apply_window_backdrop(
                    window,
                    active_palette.backdrop,
                    active_palette.tone,
                );
                window.activate_window();
                res.is_err()
            })
            .unwrap_or(false);
        if backdrop_failed && active_palette.backdrop != ThemeBackdrop::Opaque {
            let (theme_id, accent) = theme_selection;
            sync_theme_and_backdrops(&theme_id, accent.as_deref(), cx);
        }

        Some(ProgressWindowHandle {
            window: handle,
            entity: entity.downgrade(),
        })
    }

    fn new(
        download_id: DownloadId,
        init: ProgressWindowInit,
        main_app: WeakEntity<PosthazeApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let main_app_for_appearance = main_app.clone();
        let _appearance_subscription = window.observe_window_appearance(move |window, cx| {
            let Ok((theme_id, _)) =
                main_app_for_appearance.update(cx, |app, _| app.active_theme_selection())
            else {
                return;
            };
            if is_forced_mica_polarity(&theme_id) {
                let is_dark = cx.chrono().palette.tone == PaletteTone::Dark;
                window.defer(cx, move |window, _| {
                    assert_window_dark_mode(window, is_dark);
                });
            }
        });

        let main_app_for_close = main_app.clone();
        let id_for_close = download_id.clone();
        window.on_window_should_close(cx, move |_window, cx| {
            let _ = main_app_for_close.update(cx, |app, _| {
                app.remove_progress_window(&id_for_close);
            });
            true
        });

        let initial_limit_kib = init.initial_limit_kib;
        let speed_limit_enabled = initial_limit_kib > 0;
        let initial_input_str = if initial_limit_kib > 0 {
            initial_limit_kib.to_string()
        } else {
            "512".to_string()
        };
        let speed_limit_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx);
            st.set_value(initial_input_str, window, cx);
            st
        });

        let settings_for_completion = Settings {
            progress_window_close_on_complete: init.close_on_complete,
            ..Settings::default()
        };
        let completion_options =
            ProgressWindowCompletionOptions::from_settings(&settings_for_completion, init.initial_state);

        let expected_checksum_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste expected hash (hex, base64, or algo:hash)...")
        });
        cx.subscribe_in(&expected_checksum_input, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        Self {
            download_id,
            active_tab: ProgressWindowTab::Status,
            tabs_expanded: true,
            expanded_window_height: PROGRESS_WINDOW_HEIGHT,
            completion_options,
            checksums: None,
            checksums_computing: false,
            checksum_error: None,
            expected_checksum_input,
            main_app,
            focus_handle,
            speed_limit_enabled,
            speed_limit_input,
            speed_limit_error: None,
            connections_scroll: ScrollHandle::new(),
            details_scroll: ScrollHandle::new(),
            _appearance_subscription,
        }
    }

    fn apply_speed_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.speed_limit_input.read(cx).value().to_string();
        match resolve_speed_limit_kib(self.speed_limit_enabled, &raw) {
            Ok(limit_kib) => {
                self.speed_limit_error = None;
                if limit_kib == 0 && self.speed_limit_enabled {
                    self.speed_limit_enabled = false;
                }
                let id = self.download_id.clone();
                let _ = self.main_app.update(cx, |app, cx| {
                    app.set_download_speed_limit(id, limit_kib, cx);
                });
                cx.notify();
            }
            Err(msg) => {
                self.speed_limit_error = Some(msg.to_string());
                window.refresh();
                cx.notify();
            }
        }
    }

    fn set_speed_limit_preset(
        &mut self,
        limit_kib: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.speed_limit_enabled = limit_kib > 0;
        self.speed_limit_error = None;
        if limit_kib > 0 {
            self.speed_limit_input.update(cx, |st, cx| {
                st.set_value(limit_kib.to_string(), window, cx);
            });
        }
        let id = self.download_id.clone();
        let _ = self.main_app.update(cx, |app, cx| {
            app.set_download_speed_limit(id, limit_kib, cx);
        });
        cx.notify();
    }

    pub(crate) fn apply_completion_check(
        &mut self,
        state: DownloadState,
        output_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actions = self.completion_options.on_state_observed(state);
        if actions.open_file {
            let path = output_path.clone();
            let _ = self.main_app.update(cx, |app, cx| {
                app.open_downloaded_file(path, cx);
            });
        }
        if actions.open_folder {
            let path = output_path;
            let _ = self.main_app.update(cx, |app, cx| {
                app.open_download_folder(path, cx);
            });
        }
        if actions.close_window {
            let this = cx.entity().clone();
            window.defer(cx, move |window, cx| {
                this.update(cx, |win, cx| {
                    win.close_window(window, cx);
                });
            });
        }
    }

    fn start_checksum_computation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checksums_computing {
            return;
        }
        let Ok((bridge, filename)) = self.main_app.read_with(cx, |app, _| {
            let filename = app
                .queue
                .row_by_id(&self.download_id)
                .map(|r| r.filename.clone())
                .unwrap_or_else(|| "download".to_string());
            (app.bridge.clone(), filename)
        }) else {
            return;
        };

        self.checksums_computing = true;
        self.checksum_error = None;
        cx.notify();

        let rx = bridge.compute_checksums(self.download_id.clone());
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let res = rx.await;
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = this.update(cx, |win, cx| {
                    win.checksums_computing = false;
                    match res {
                        Ok(Ok(hashes)) => {
                            let expected_raw = win.expected_checksum_input.read(cx).value();
                            if let Some((algo, hex)) = parse_expected_checksum(&expected_raw) {
                                let toast = match hashes.match_expected(algo, &hex) {
                                    Some(matched) => {
                                        integrity_result_toast(&filename, true, matched.label())
                                    }
                                    None => integrity_result_toast(
                                        &filename,
                                        false,
                                        algo.map_or("SHA-256 / BLAKE3", |a| a.label()),
                                    ),
                                };
                                cx.push_toast(window, toast.into_toast_item());
                            }
                            win.checksums = Some(hashes);
                        }
                        Ok(Err(err)) => {
                            win.checksum_error = Some(err.to_string());
                        }
                        Err(_) => {
                            win.checksum_error = Some("Engine bridge closed".to_string());
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn read_snapshot(&self, cx: &App) -> ProgressViewSnapshot {
        let now = Instant::now();
        self.main_app
            .read_with(cx, |app, _| {
                let row = app.queue.row_by_id(&self.download_id).cloned();
                let record = app
                    .queue
                    .records
                    .iter()
                    .find(|r| r.id == self.download_id)
                    .cloned();
                let segments = app
                    .queue
                    .live_map
                    .get(&self.download_id)
                    .filter(|s| !s.segments.is_empty())
                    .map(|s| s.segments.clone())
                    .or_else(|| app.queue.persisted_segments.get(&self.download_id).cloned())
                    .unwrap_or_default();
                let speed_history = app.queue.speed_history.get(&self.download_id).cloned();
                let total_bytes = row.as_ref().and_then(|r| r.total_bytes);
                let motion = app.motion.sample(&self.download_id, total_bytes, now);
                let global_speed_limit_kib = app.queue.settings.download_speed_limit_kib;
                ProgressViewSnapshot {
                    row,
                    record,
                    segments,
                    speed_history,
                    motion,
                    global_speed_limit_kib,
                }
            })
            .unwrap_or(ProgressViewSnapshot {
                row: None,
                record: None,
                segments: Vec::new(),
                speed_history: None,
                motion: RowMotionSample::default(),
                global_speed_limit_kib: 0,
            })
    }

    fn render_titlebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = cx.chrono().palette;
        let mono = Theme::global(cx).mono_font_family.clone();
        WindowTitleBar::new("pw-titlebar")
            .variant(TitleBarVariant::Guttered)
            .start(
                TitleBarPill::new("pw-brand")
                    .child(
                        BrandPlate::new("POSTHAZE")
                            .logo_svg(BRAND_LOGO_SVG)
                            .bordered(false),
                    )
                    .child(
                        div()
                            .font_family(mono)
                            .text_size(TYPE_MICRO)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.chrome_muted.hsla())
                            .child("DOWNLOAD PROGRESS"),
                    ),
            )
    }

    fn close_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.download_id.clone();
        let _ = self.main_app.update(cx, |app, _| {
            app.remove_progress_window(&id);
        });
        window.remove_window();
    }

    fn set_tabs_expanded(&mut self, expanded: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs_expanded == expanded {
            return;
        }
        let vp = window.viewport_size();
        if !expanded {
            let cur_h = f32::from(vp.height);
            if cur_h > PROGRESS_WINDOW_COLLAPSED_HEIGHT + 24.0 {
                self.expanded_window_height = cur_h;
            }
            self.tabs_expanded = false;
            window.resize(size(vp.width, px(PROGRESS_WINDOW_COLLAPSED_HEIGHT)));
        } else {
            self.tabs_expanded = true;
            let target_h = self
                .expanded_window_height
                .max(PROGRESS_WINDOW_COLLAPSED_HEIGHT + 80.0);
            window.resize(size(vp.width, px(target_h)));
        }
        cx.notify();
    }
}

impl Render for DownloadProgressWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.chrono().palette;
        let mono = Theme::global(cx).mono_font_family.clone();
        let chrome_bg = palette.chrome_bg.hsla();
        let chrome_text = palette.chrome_text.hsla();
        let chrome_muted = palette.chrome_muted.hsla();
        let plate_tone = if palette.backdrop == ThemeBackdrop::Mica {
            PanePlateTone::ChromeElevated
        } else {
            PanePlateTone::Surface
        };

        let snap = self.read_snapshot(cx);

        let body = if let Some(row) = snap.row {
            self.apply_completion_check(row.state, row.output_path.clone(), window, cx);
            let now_instant = Instant::now();
            let now_unix = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            let stats = InspectorStatsSummary::from_row(
                &row,
                snap.speed_history.as_ref(),
                snap.segments.len(),
                now_instant,
                now_unix,
            );

            let header = render_summary_header(&row, &stats, &palette, mono.clone());
            let ruler = render_byte_map_ruler(
                "progress-window-byte-map",
                &row,
                &snap.segments,
                snap.motion,
                &palette,
                mono.clone(),
            );

            let e_tab = cx.entity().clone();
            let e_toggle_tabs = cx.entity().clone();
            let tab_bar = Tabs::new("progress-window-tabs")
                .variant(TabsVariant::Plate)
                .sm()
                .selected(self.active_tab)
                .collapsible(self.tabs_expanded, move |next_expanded, window, cx| {
                    e_toggle_tabs.update(cx, |win, cx| {
                        win.set_tabs_expanded(next_expanded, window, cx);
                    });
                })
                .item(TabItem::new(ProgressWindowTab::Status, "Status"))
                .item(TabItem::new(ProgressWindowTab::Connections, "Connections"))
                .item(TabItem::new(
                    ProgressWindowTab::SpeedLimiter,
                    "Speed Limiter",
                ))
                .item(TabItem::new(
                    ProgressWindowTab::OptionsOnCompletion,
                    "Options on Completion",
                ))
                .item(TabItem::new(
                    ProgressWindowTab::DetailsAndChecksums,
                    "Details",
                ))
                .on_change(move |tab, _, cx| {
                    e_tab.update(cx, |win, cx| {
                        win.active_tab = *tab;
                        cx.notify();
                    });
                });

            let tab_content = self.tabs_expanded.then(|| match self.active_tab {
                ProgressWindowTab::Status => render_status_tab(
                    &row,
                    snap.speed_history.as_ref(),
                    &stats,
                    &palette,
                    mono.clone(),
                ),
                ProgressWindowTab::Connections => render_connections_tab(
                    &row,
                    &snap.segments,
                    &self.connections_scroll,
                    &palette,
                    mono.clone(),
                ),
                ProgressWindowTab::SpeedLimiter => self.render_speed_limiter_tab(
                    &row,
                    snap.global_speed_limit_kib,
                    &palette,
                    mono.clone(),
                    cx,
                ),
                ProgressWindowTab::OptionsOnCompletion => render_options_on_completion_tab(
                    &self.completion_options,
                    cx.entity().clone(),
                    &palette,
                ),
                ProgressWindowTab::DetailsAndChecksums => self.render_details_and_checksums_tab(
                    &row,
                    snap.record.as_ref(),
                    &palette,
                    mono.clone(),
                    cx,
                ),
            });

            let footer = render_footer(&row, self.main_app.clone(), cx.entity().clone(), &palette);

            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    PaneBay::new("pw-bay")
                        .axis(Axis::Vertical)
                        .tone(PaneBayTone::Chrome)
                        .gutter(px(8.0))
                        .px(px(8.0))
                        .pt(px(0.0))
                        .pb(px(8.0))
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(
                            PanePlate::new("pw-summary-plate")
                                .tone(plate_tone)
                                .h_auto()
                                .flex_shrink_0()
                                .overflow_hidden()
                                .child(header),
                        )
                        .child(
                            PanePlate::new("pw-progress-plate")
                                .tone(plate_tone)
                                .h_auto()
                                .flex_shrink_0()
                                .px_4()
                                .py_2p5()
                                .child(ruler),
                        )
                        .child(
                            PanePlate::new("pw-tab-plate")
                                .tone(plate_tone)
                                .h_auto()
                                .overflow_hidden()
                                .when(self.tabs_expanded, |el| el.flex_1().min_h_0())
                                .when(!self.tabs_expanded, |el| el.flex_shrink_0())
                                .child(tab_bar)
                                .when_some(tab_content, |el, content| {
                                    el.child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .px_4()
                                            .py_3()
                                            .flex()
                                            .flex_col()
                                            .child(content),
                                    )
                                }),
                        ),
                )
                .child(div().bg(chrome_bg).child(footer))
                .into_any_element()
        } else {
            let e_close = cx.entity().clone();
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    PaneBay::new("pw-missing-bay")
                        .axis(Axis::Vertical)
                        .tone(PaneBayTone::Chrome)
                        .gutter(px(0.0))
                        .px(px(8.0))
                        .pt(px(0.0))
                        .pb(px(8.0))
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(
                            PanePlate::new("pw-missing-plate")
                                .tone(plate_tone)
                                .flex_1()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .font_family(mono)
                                        .text_size(TYPE_MICRO)
                                        .text_color(chrome_muted)
                                        .child("This download is no longer in the queue."),
                                ),
                        ),
                )
                .child(
                    div().bg(chrome_bg).child(
                        GridModalFooter::new()
                            .tone(GridTone::Chrome)
                            .child(
                                GridCellButton::new("pw-missing-close")
                                    .icon(IconName::X)
                                    .label("Close")
                                    .tone(GridTone::Chrome)
                                    .border(CellBorder::Start)
                                    .on_click(move |_, window, cx| {
                                        e_close.update(cx, |win, cx| {
                                            win.close_window(window, cx);
                                        });
                                    }),
                            ),
                    ),
                )
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .text_color(chrome_text)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|win, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key.as_str() == "escape" {
                    win.close_window(window, cx);
                }
            }))
            .child(self.render_titlebar(cx))
            .child(body)
    }
}

fn state_badge(state: DownloadState) -> (&'static str, BadgeTone) {
    match state {
        DownloadState::Active => ("ACTIVE", BadgeTone::Accent),
        DownloadState::Probing => ("PROBING", BadgeTone::Accent),
        DownloadState::Queued => ("QUEUED", BadgeTone::Neutral),
        DownloadState::Paused => ("PAUSED", BadgeTone::Warning),
        DownloadState::Completed => ("COMPLETED", BadgeTone::Success),
        DownloadState::Failed => ("FAILED", BadgeTone::Danger),
        DownloadState::Cancelled => ("CANCELLED", BadgeTone::Neutral),
    }
}

fn render_summary_header(
    row: &DownloadRowView,
    stats: &InspectorStatsSummary,
    palette: &ThemePalette,
    mono: SharedString,
) -> impl IntoElement {
    let chrome_elevated = palette.chrome_elevated.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let chrome_border = palette.chrome_border.hsla();
    let (state_label, badge_tone) = state_badge(row.state);

    let total_str = row
        .total_bytes
        .map(format_bytes)
        .unwrap_or_else(|| "Unknown".to_string());
    let downloaded_str = match row.total_bytes {
        Some(total) if total > 0 => {
            let pct = (row.bytes_downloaded as f64 / total as f64 * 100.0).clamp(0.0, 100.0);
            format!("{} ({pct:.1}%)", format_bytes(row.bytes_downloaded))
        }
        _ => format_bytes(row.bytes_downloaded),
    };
    let eta_str = match row.state {
        DownloadState::Completed => "Done".to_string(),
        DownloadState::Active => format_eta(row.eta_secs),
        _ => "—".to_string(),
    };
    let resume_str = if row.supports_ranges {
        "Supported"
    } else {
        "Not supported"
    };
    let display_url = row.final_url.as_deref().unwrap_or(&row.url).to_string();
    let soft_border = chrome_border.opacity(0.6);

    let table_cell = |label: &'static str, value: String, border_right: bool| {
        div()
            .flex_1()
            .min_w_0()
            .px_3p5()
            .py_2()
            .when(border_right, |el| el.border_r_1().border_color(soft_border))
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(TYPE_MICRO)
                    .line_height(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(chrome_muted)
                    .child(label),
            )
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(TYPE_BODY)
                    .line_height(px(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(chrome_text)
                    .truncate()
                    .child(value),
            )
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .px_3p5()
                .py_2()
                .bg(chrome_elevated.opacity(0.5))
                .border_b_1()
                .border_color(soft_border)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .font_family(mono.clone())
                        .text_size(TYPE_BODY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(chrome_text)
                        .truncate()
                        .child(row.filename.clone()),
                )
                .child(GridBadge::new(state_label).tone(badge_tone)),
        )
        .child(
            div()
                .px_3p5()
                .py_1p5()
                .border_b_1()
                .border_color(soft_border)
                .flex()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(chrome_muted)
                        .child("URL"),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_muted)
                        .truncate()
                        .child(display_url),
                ),
        )
        .child(
            div()
                .flex()
                .border_b_1()
                .border_color(soft_border)
                .child(table_cell("SIZE", total_str, true))
                .child(table_cell("DOWNLOADED", downloaded_str, true))
                .child(table_cell("SPEED", stats.current_speed.clone(), false)),
        )
        .child(
            div()
                .flex()
                .child(table_cell("ETA", eta_str, true))
                .child(table_cell("RESUME", resume_str.to_string(), true))
                .child(table_cell("WORKERS", stats.workers_label.clone(), false)),
        )
}

fn render_status_tab(
    row: &DownloadRowView,
    speed_history: Option<&SpeedHistory>,
    stats: &InspectorStatsSummary,
    palette: &ThemePalette,
    mono: SharedString,
) -> AnyElement {
    let chrome_bg = palette.chrome_bg.hsla();
    let chrome_elevated = palette.chrome_elevated.hsla();
    let chrome_border = palette.chrome_border.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let live_color = palette.accent.hsla();
    let avg_color = palette.info.hsla();

    let samples: Vec<u64> = speed_history
        .map(|h| h.samples.iter().copied().collect())
        .unwrap_or_default();
    let avg_series = speed_history
        .map(|h| h.moving_average_series(samples.len()))
        .unwrap_or_default();
    let peak = samples
        .iter()
        .copied()
        .max()
        .unwrap_or(0)
        .max(row.bytes_per_sec);
    let scale_max = nice_speed_ceiling(peak);
    let is_active = row.state == DownloadState::Active;

    let soft_border = chrome_border.opacity(0.65);
    div()
        .flex_1()
        .min_h(px(160.0))
        .flex()
        .flex_col()
        .border_1()
        .border_color(soft_border)
        .bg(chrome_elevated.opacity(0.5))
        .child(
            div()
                .px_2p5()
                .py_1p5()
                .border_b_1()
                .border_color(soft_border)
                .flex()
                .items_center()
                .justify_between()
                .font_family(mono.clone())
                .text_size(TYPE_MICRO)
                .text_color(chrome_muted)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(GridStatusDot::new(live_color))
                                .child(format!("LIVE {}", stats.current_speed)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(GridStatusDot::new(avg_color))
                                .child(format!("AVG {}", stats.avg_speed)),
                        )
                        .child(format!("PEAK {}", stats.peak_speed)),
                )
                .child(format!("ELAPSED {}", stats.elapsed_label)),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(chrome_bg)
                .overflow_hidden()
                .child(if samples.len() >= 2 {
                    let grid_col = chrome_border.opacity(0.28);
                    let area_col = live_color.opacity(0.09);
                    let samples_c = samples.clone();
                    let avg_c = avg_series.clone();
                    div()
                        .size_full()
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_speed_oscilloscope(
                                        bounds,
                                        &samples_c,
                                        &avg_c,
                                        scale_max,
                                        live_color,
                                        area_col,
                                        avg_color,
                                        grid_col,
                                        is_active,
                                        window,
                                    );
                                },
                            )
                            .size_full(),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_1()
                                .right_1p5()
                                .font_family(mono.clone())
                                .text_size(TYPE_MICRO)
                                .line_height(px(12.0))
                                .text_color(chrome_muted)
                                .child(format_speed(scale_max)),
                        )
                        .child(
                            div()
                                .absolute()
                                .bottom_1()
                                .right_1p5()
                                .font_family(mono)
                                .text_size(TYPE_MICRO)
                                .line_height(px(12.0))
                                .text_color(chrome_muted)
                                .child("0 B/s"),
                        )
                        .into_any_element()
                } else {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(mono)
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_muted)
                        .child(if is_active {
                            "Collecting live throughput samples…"
                        } else {
                            "No active throughput samples"
                        })
                        .into_any_element()
                }),
        )
        .into_any_element()
}

fn render_connections_tab(
    row: &DownloadRowView,
    segments: &[SegmentProgress],
    scroll_handle: &ScrollHandle,
    palette: &ThemePalette,
    mono: SharedString,
) -> AnyElement {
    let chrome_bg = palette.chrome_bg.hsla();
    let chrome_elevated = palette.chrome_elevated.hsla();
    let chrome_border = palette.chrome_border.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let success = palette.success.hsla();
    let accent = palette.accent.hsla();
    let is_active = row.state == DownloadState::Active;
    let soft_border = chrome_border.opacity(0.65);

    let has_overflow = scroll_handle.max_offset().y > px(0.5);
    let right_gutter = if has_overflow { px(14.0) } else { px(0.0) };
    let row_pr = px(10.0) + right_gutter;

    let segments_header = div()
        .pl_2p5()
        .pr(row_pr)
        .py_1p5()
        .bg(chrome_elevated.opacity(0.5))
        .border_b_1()
        .border_color(soft_border)
        .flex()
        .items_center()
        .gap_3()
        .font_family(mono.clone())
        .text_size(TYPE_MICRO)
        .text_color(chrome_muted)
        .child(div().w(px(48.0)).flex_shrink_0().child("SEG"))
        .child(div().flex_1().min_w_0().child("BYTE RANGE"))
        .child(div().flex_1().min_w_0().child("DOWNLOADED"))
        .child(div().w(px(68.0)).flex_shrink_0().child("STATUS"));

    let segments_body = if segments.is_empty() {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .font_family(mono)
            .text_size(TYPE_MICRO)
            .text_color(chrome_muted)
            .child("No segment connections recorded")
            .into_any_element()
    } else {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("progress-window-segments-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(scroll_handle)
                    .children(segments.iter().map(|seg| {
                let downloaded = seg.cursor.saturating_sub(seg.start);
                let span = seg.end.map(|e| e.saturating_sub(seg.start));
                let range_label = match seg.end {
                    Some(end) => format!("{} – {}", format_bytes(seg.start), format_bytes(end)),
                    None => format!("{} – EOF", format_bytes(seg.start)),
                };
                let downloaded_label = match span {
                    Some(s) if s > 0 => {
                        let pct = ((downloaded as f64 / s as f64) * 100.0).clamp(0.0, 100.0);
                        format!("{} / {} ({pct:.0}%)", format_bytes(downloaded), format_bytes(s))
                    }
                    _ => format_bytes(downloaded),
                };
                let (seg_status, seg_color) = if seg.completed {
                    ("DONE", success)
                } else if seg.cursor > seg.start && is_active {
                    ("RECV", accent)
                } else {
                    ("WAIT", chrome_muted)
                };

                div()
                    .pl_2p5()
                    .pr(row_pr)
                    .py_1p5()
                    .border_b_1()
                    .border_color(chrome_border.opacity(0.35))
                    .flex()
                    .items_center()
                    .gap_3()
                    .font_family(mono.clone())
                    .text_size(TYPE_MICRO)
                    .text_color(chrome_text)
                    .child(div().w(px(48.0)).flex_shrink_0().child(format!("#{}", seg.id)))
                    .child(div().flex_1().min_w_0().truncate().child(range_label))
                    .child(div().flex_1().min_w_0().truncate().child(downloaded_label))
                    .child(
                        div()
                            .w(px(68.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_color(seg_color)
                            .child(GridStatusDot::new(seg_color))
                            .child(seg_status),
                    )
                    })),
            )
            .when(has_overflow, |el| {
                el.child(
                    div()
                        .id("pw-segments-scrollbar-rail")
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(px(14.0))
                        .border_l_1()
                        .border_color(soft_border)
                        .bg(chrome_elevated.opacity(0.5))
                        .child(
                            Scrollbar::new(scroll_handle)
                                .axis(Axis::Vertical)
                                .mode(ScrollbarMode::Always),
                        ),
                )
            })
            .into_any_element()
    };

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .border_1()
        .border_color(soft_border)
        .bg(chrome_bg)
        .child(segments_header)
        .child(segments_body)
        .into_any_element()
}

impl DownloadProgressWindow {
    fn render_speed_limiter_tab(
        &self,
        row: &DownloadRowView,
        global_speed_limit_kib: u64,
        palette: &ThemePalette,
        mono: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let current_limit_kib = row.speed_limit_kib;
        let effective_limit_kib = match (global_speed_limit_kib, current_limit_kib) {
            (0, 0) => 0,
            (0, dl) => dl,
            (g, 0) => g,
            (g, dl) => g.min(dl),
        };
        let current_cap_label = if current_limit_kib == 0 {
            "Unlimited".to_string()
        } else {
            format!("{current_limit_kib} KiB/s")
        };
        let effective_cap_label = if effective_limit_kib == 0 {
            "Unlimited".to_string()
        } else if global_speed_limit_kib > 0
            && (current_limit_kib == 0 || global_speed_limit_kib < current_limit_kib)
        {
            format!("{effective_limit_kib} KiB/s (capped by global limit)")
        } else {
            format!("{effective_limit_kib} KiB/s")
        };

        let e_toggle = cx.entity().clone();
        let e_apply = cx.entity().clone();
        let presets: &[(&str, u64)] = &[
            ("Unlimited", 0),
            ("256 KiB/s", 256),
            ("512 KiB/s", 512),
            ("1 MiB/s", 1024),
            ("4 MiB/s", 4096),
        ];

        let mut preset_row = div().flex().items_center().gap_1p5().flex_wrap();
        for &(label, kib) in presets {
            let e_preset = cx.entity().clone();
            let is_active = current_limit_kib == kib;
            preset_row = preset_row.child(
                GridBoxedButton::new(SharedString::from(format!("pw-spd-preset-{kib}")))
                    .sm()
                    .label(label)
                    .tone(if is_active {
                        GridTone::Primary
                    } else {
                        GridTone::Chrome
                    })
                    .on_click(move |_, window, cx| {
                        e_preset.update(cx, |win, cx| {
                            win.set_speed_limit_preset(kib, window, cx);
                        });
                    }),
            );
        }

        let soft_border = palette.chrome_border.hsla().opacity(0.55);
        let chrome_muted = palette.chrome_muted.hsla();
        let chrome_text = palette.chrome_text.hsla();

        ScrollArea::new("pw-speed-scroll")
            .mode(ScrollbarMode::Always)
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .w_full()
                    .min_h_full()
                    .flex()
                    .flex_col()
                    .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_size(TYPE_HEADER)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(chrome_text)
                                    .child("Enable Speed Limiter"),
                            )
                            .child(
                                div()
                                    .text_size(TYPE_MICRO)
                                    .text_color(chrome_muted)
                                    .child("Cap bandwidth for this download live without affecting other transfers."),
                            ),
                    )
                    .child(
                        Switch::new("pw-speed-limit-toggle")
                            .checked(self.speed_limit_enabled)
                            .accessibility_label("Enable per-download speed limiter")
                            .on_change(move |checked, window, cx| {
                                e_toggle.update(cx, |win, cx| {
                                    win.speed_limit_enabled = checked;
                                    if checked {
                                        let cur = win.speed_limit_input.read(cx).value().trim().to_string();
                                        if cur.is_empty() || cur == "0" {
                                            win.speed_limit_input.update(cx, |st, cx| {
                                                st.set_value("512".to_string(), window, cx);
                                            });
                                        }
                                    }
                                    win.apply_speed_limit(window, cx);
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_size(TYPE_BODY)
                            .text_color(chrome_text)
                            .child("Maximum Speed (KiB/s, 0 = unlimited)"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                NumberInput::new(&self.speed_limit_input)
                                    .id("pw-speed-limit-input")
                                    .min(0.0)
                                    .step(64.0)
                                    .unit("KiB/s")
                                    .disabled(!self.speed_limit_enabled)
                                    .md()
                                    .w(px(168.0)),
                            )
                            .child(
                                GridBoxedButton::new("pw-speed-limit-apply")
                                    .md()
                                    .label("Apply")
                                    .tone(GridTone::Primary)
                                    .on_click(move |_, window, cx| {
                                        e_apply.update(cx, |win, cx| {
                                            win.apply_speed_limit(window, cx);
                                        });
                                    }),
                            ),
                    ),
            )
            .when_some(self.speed_limit_error.as_ref(), |d, err| {
                d.child(
                    div()
                        .text_size(TYPE_MICRO)
                        .text_color(palette.danger.hsla())
                        .child(err.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_size(TYPE_MICRO)
                            .text_color(chrome_muted)
                            .child("QUICK PRESETS"),
                    )
                    .child(preset_row),
            )
            .child(
                div()
                    .mt_auto()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(soft_border)
                    .grid()
                    .grid_cols(2)
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_size(TYPE_MICRO)
                                    .text_color(chrome_muted)
                                    .child("PER-DOWNLOAD CAP"),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_size(TYPE_BODY)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(chrome_text)
                                    .truncate()
                                    .child(current_cap_label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_size(TYPE_MICRO)
                                    .text_color(chrome_muted)
                                    .child("EFFECTIVE CAP"),
                            )
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_size(TYPE_BODY)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(chrome_text)
                                    .truncate()
                                    .child(effective_cap_label),
                            ),
                    ),
            ),
            )
            .into_any_element()
    }
}

fn render_options_on_completion_tab(
    options: &ProgressWindowCompletionOptions,
    window_entity: Entity<DownloadProgressWindow>,
    palette: &ThemePalette,
) -> AnyElement {
    let chrome_border = palette.chrome_border.hsla();
    let chrome_muted = palette.chrome_muted.hsla();

    let e_close = window_entity.clone();
    let e_open_file = window_entity.clone();
    let e_open_folder = window_entity;

    let soft_border = chrome_border.opacity(0.55);
    let option_row = |el: AnyElement, desc: &'static str, has_border: bool| {
        div()
            .py_2()
            .when(has_border, |d| d.border_b_1().border_color(soft_border))
            .flex()
            .flex_col()
            .gap_0p5()
            .child(el)
            .child(
                div()
                    .pl(px(24.0))
                    .text_size(TYPE_MICRO)
                    .text_color(chrome_muted)
                    .child(desc),
            )
    };

    ScrollArea::new("pw-options-scroll")
        .mode(ScrollbarMode::Always)
        .flex_1()
        .min_h_0()
        .child(
            div()
                .w_full()
                .min_h_full()
                .flex()
                .flex_col()
                .gap_2()
        .child(
            div()
                .flex()
                .flex_col()
                .child(option_row(
                    Checkbox::new("pw-opt-close-on-complete")
                        .label("Close window when done")
                        .checked(options.close_on_complete)
                        .on_change(move |next, _, cx| {
                            e_close.update(cx, |win, cx| {
                                win.completion_options.close_on_complete =
                                    next == CheckboxState::Checked;
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                    "Automatically close this Download Progress Window after completion actions run.",
                    true,
                ))
                .child(option_row(
                    Checkbox::new("pw-opt-open-file")
                        .label("Open file when done")
                        .checked(options.open_file_on_complete)
                        .on_change(move |next, _, cx| {
                            e_open_file.update(cx, |win, cx| {
                                win.completion_options.open_file_on_complete =
                                    next == CheckboxState::Checked;
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                    "Launch the downloaded file with the system default application upon completion.",
                    true,
                ))
                .child(option_row(
                    Checkbox::new("pw-opt-open-folder")
                        .label("Open folder when done")
                        .checked(options.open_folder_on_complete)
                        .on_change(move |next, _, cx| {
                            e_open_folder.update(cx, |win, cx| {
                                win.completion_options.open_folder_on_complete =
                                    next == CheckboxState::Checked;
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                    "Reveal the downloaded file in the system file manager upon completion.",
                    false,
                )),
        ),
        )
        .into_any_element()
}

impl DownloadProgressWindow {
    fn render_details_and_checksums_tab(
        &self,
        row: &DownloadRowView,
        record: Option<&DownloadRecord>,
        palette: &ThemePalette,
        mono: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let chrome_bg = palette.chrome_bg.hsla();
        let chrome_elevated = palette.chrome_elevated.hsla();
        let chrome_border = palette.chrome_border.hsla();
        let chrome_text = palette.chrome_text.hsla();
        let chrome_muted = palette.chrome_muted.hsla();
        let accent = palette.accent.hsla();
        let success = palette.success.hsla();
        let danger = palette.danger.hsla();

        let output_path_str = row
            .output_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Pending…".to_string());
        let part_path_str = record
            .and_then(|r| r.part_path.as_ref())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "—".to_string());
        let final_url_str = row.final_url.as_deref().unwrap_or("—").to_string();
        let etag_str = row.etag.as_deref().unwrap_or("—").to_string();
        let last_mod_str = row.last_modified.as_deref().unwrap_or("—").to_string();
        let size_str = row
            .total_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "Unknown".to_string());
        let max_workers_str = record
            .map(|r| r.max_workers.to_string())
            .unwrap_or_else(|| row.segment_count.max(1).to_string());
        let headers: Vec<(String, String)> = record.map(|r| r.headers.clone()).unwrap_or_default();

        let is_completed = row.state == DownloadState::Completed;
        let expected_raw = self.expected_checksum_input.read(cx).value();
        let parsed_expected = parse_expected_checksum(&expected_raw);
        let verdict = match (self.checksums.as_ref(), parsed_expected.as_ref()) {
            (Some(sums), Some((algo, hex))) => match sums.match_expected(*algo, hex) {
                Some(matched) => Some((true, format!("MATCH ({})", matched.label()))),
                None => Some((
                    false,
                    format!(
                        "MISMATCH ({})",
                        algo.map_or("SHA-256 / BLAKE3", |a| a.label())
                    ),
                )),
            },
            (None, Some(_)) => None,
            _ if !expected_raw.trim().is_empty() => Some((
                false,
                "Unrecognized checksum format (expected 8/32/40/64/128 hex)".to_string(),
            )),
            _ => None,
        };

        let e_paste = cx.entity().clone();
        let e_compute = cx.entity().clone();

        let kv_line = |label: &'static str, value: String| {
            div()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(chrome_border)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .w(px(110.0))
                        .flex_shrink_0()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_muted)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_text)
                        .truncate()
                        .child(value),
                )
        };

        let metadata_section = div()
            .border_1()
            .border_color(chrome_border.opacity(0.65))
            .bg(chrome_elevated.opacity(0.5))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(chrome_border)
                    .font_family(mono.clone())
                    .text_size(TYPE_HEADER)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(chrome_text)
                    .child("PATH & REQUEST METADATA"),
            )
            .child(kv_line("TARGET PATH", output_path_str))
            .child(kv_line("PART PATH", part_path_str))
            .child(kv_line("SOURCE URL", row.url.clone()))
            .child(kv_line("FINAL URL", final_url_str))
            .child(kv_line("SIZE", size_str))
            .child(kv_line(
                "RANGE / WORKERS",
                format!(
                    "{} · {} max workers",
                    if row.supports_ranges {
                        "Resumable"
                    } else {
                        "Single-stream"
                    },
                    max_workers_str
                ),
            ))
            .child(kv_line("ETAG", etag_str))
            .child(kv_line("LAST-MODIFIED", last_mod_str))
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_size(TYPE_MICRO)
                            .text_color(chrome_muted)
                            .child(format!("REQUEST HEADERS ({})", headers.len())),
                    )
                    .child(if headers.is_empty() {
                        div()
                            .font_family(mono.clone())
                            .text_size(TYPE_MICRO)
                            .text_color(chrome_muted)
                            .child("None")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .children(headers.into_iter().map(|(k, v)| {
                                div()
                                    .font_family(mono.clone())
                                    .text_size(TYPE_MICRO)
                                    .text_color(chrome_text)
                                    .truncate()
                                    .child(format!("{k}: {v}"))
                            }))
                            .into_any_element()
                    }),
            );

        let checksum_section = div()
            .border_1()
            .border_color(chrome_border.opacity(0.65))
            .bg(chrome_elevated.opacity(0.5))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_size(TYPE_HEADER)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(chrome_text)
                            .child("INTEGRITY CHECKSUM"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when_some(verdict, |el, (matched, text)| {
                                el.child(GridBadge::new(text).tone(if matched {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Danger
                                }))
                            })
                            .when(is_completed && !self.checksums_computing, |el| {
                                el.child(
                                    GridBoxedButton::new("pw-compute-checksums")
                                        .md()
                                        .icon(IconName::Check)
                                        .label(if self.checksums.is_some() {
                                            "Recompute"
                                        } else {
                                            "Compute Checksums"
                                        })
                                        .tone(GridTone::Primary)
                                        .on_click(move |_, window, cx| {
                                            e_compute.update(cx, |win, cx| {
                                                win.start_checksum_computation(window, cx);
                                            });
                                        }),
                                )
                            }),
                    ),
            )
            .when(!is_completed, |el| {
                el.child(
                    div()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_muted)
                        .child("Integrity checksums can be computed once the download reaches Completed."),
                )
            })
            .when(is_completed, |el| {
                el.child(
                    GridCompactInputRow::new("EXPECT", &self.expected_checksum_input)
                        .trailing_action(
                            GridCellButton::new("pw-paste-expected-hash")
                                .icon(IconName::Clipboard)
                                .label("PASTE")
                                .tooltip("Paste expected SHA-256 / SHA-512 / MD5 / CRC32 / BLAKE3 hash")
                                .tone(GridTone::Chrome)
                                .border(CellBorder::Start)
                                .on_click(move |_, window, cx| {
                                    if let Some(clip) =
                                        cx.read_from_clipboard().and_then(|c| c.text())
                                    {
                                        e_paste.update(cx, |win, cx| {
                                            win.expected_checksum_input.update(cx, |st, cx| {
                                                st.set_value(clip.trim().to_string(), window, cx);
                                            });
                                            cx.notify();
                                        });
                                    }
                                })
                                .into_any_element(),
                        ),
                )
            })
            .when_some(self.checksum_error.clone(), |el, err| {
                el.child(
                    div()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(danger)
                        .child(err),
                )
            })
            .when(self.checksums_computing, |el| {
                el.child(
                    div()
                        .p_2()
                        .bg(chrome_bg)
                        .border_1()
                        .border_color(chrome_border)
                        .rounded(RADIUS_CONTROL)
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Spinner::new("pw-checksum-spinner")
                                .sm()
                                .accessibility_label("Computing file checksums"),
                        )
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(TYPE_MICRO)
                                .text_color(accent)
                                .child("Computing BLAKE3, SHA-256, SHA-512, SHA-1, MD5, and CRC32 digests…"),
                        ),
                )
            })
            .when_some(self.checksums.clone(), |el, sums| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(render_checksum_copy_row(
                            "BLAKE3",
                            sums.blake3,
                            "pw-copy-blake3",
                            chrome_bg,
                            chrome_border,
                            chrome_muted,
                            success,
                            mono.clone(),
                        ))
                        .child(render_checksum_copy_row(
                            "SHA-256",
                            sums.sha256,
                            "pw-copy-sha256",
                            chrome_bg,
                            chrome_border,
                            chrome_muted,
                            success,
                            mono.clone(),
                        ))
                        .child(render_checksum_copy_row(
                            "SHA-512",
                            sums.sha512,
                            "pw-copy-sha512",
                            chrome_bg,
                            chrome_border,
                            chrome_muted,
                            success,
                            mono.clone(),
                        ))
                        .child(render_checksum_copy_row(
                            "MD5",
                            sums.md5,
                            "pw-copy-md5",
                            chrome_bg,
                            chrome_border,
                            chrome_muted,
                            success,
                            mono.clone(),
                        ))
                        .child(render_checksum_copy_row(
                            "CRC32",
                            sums.crc32,
                            "pw-copy-crc32",
                            chrome_bg,
                            chrome_border,
                            chrome_muted,
                            success,
                            mono.clone(),
                        )),
                )
            });

        let has_scrollbar = self.details_scroll.max_offset().y > px(0.5);

        ScrollArea::new("pw-details-scroll")
            .mode(ScrollbarMode::Always)
            .handle(&self.details_scroll)
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .w_full()
                    .pr(if has_scrollbar { px(16.0) } else { px(0.0) })
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(metadata_section)
                    .child(checksum_section),
            )
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_checksum_copy_row(
    label: &'static str,
    value: String,
    id_key: &'static str,
    bg: Hsla,
    border: Hsla,
    muted: Hsla,
    success: Hsla,
    mono: SharedString,
) -> impl IntoElement {
    let value_for_copy = value.clone();
    div()
        .bg(bg)
        .border_1()
        .border_color(border)
        .rounded(RADIUS_CONTROL)
        .overflow_hidden()
        .flex()
        .items_stretch()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px_2p5()
                .py_1()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(muted)
                        .child(label),
                )
                .child(
                    div()
                        .font_family(mono)
                        .text_size(TYPE_MICRO)
                        .text_color(success)
                        .truncate()
                        .child(value),
                ),
        )
        .child(
            GridCellButton::new(id_key)
                .icon(IconName::Copy)
                .label("COPY")
                .tone(GridTone::Chrome)
                .border(CellBorder::Start)
                .on_click(move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(value_for_copy.clone()));
                    cx.push_toast(window, checksum_copied_toast(label).into_toast_item());
                }),
        )
}

fn render_footer(
    row: &DownloadRowView,
    main_app: WeakEntity<PosthazeApp>,
    window_entity: Entity<DownloadProgressWindow>,
    palette: &ThemePalette,
) -> impl IntoElement {
    let chrome_text = palette.chrome_text.hsla();
    let id = row.id.clone();
    let output_path = row.output_path.clone();

    let can_pause = matches!(
        row.state,
        DownloadState::Active | DownloadState::Queued | DownloadState::Probing
    );
    let can_resume = matches!(row.state, DownloadState::Paused | DownloadState::Failed)
        && !row.is_resource_changed;
    let can_cancel = matches!(
        row.state,
        DownloadState::Active
            | DownloadState::Queued
            | DownloadState::Probing
            | DownloadState::Paused
    );
    let is_completed = row.state == DownloadState::Completed;

    let app_pause = main_app.clone();
    let id_pause = id.clone();
    let app_resume = main_app.clone();
    let id_resume = id.clone();
    let app_cancel = main_app.clone();
    let id_cancel = id.clone();
    let app_open = main_app.clone();
    let path_open = output_path.clone();
    let app_folder = main_app;
    let path_folder = output_path;

    GridModalFooter::new()
        .tone(GridTone::Chrome)
        .when(can_pause, |el| {
            el.child(
                GridCellButton::new("pw-pause")
                    .icon(IconName::Pause)
                    .label("Pause")
                    .tone(GridTone::Chrome)
                    .border(CellBorder::Start)
                    .on_click(move |_, _, cx| {
                        let id = id_pause.clone();
                        let _ = app_pause.update(cx, |app, cx| {
                            app.pause_download(id, cx);
                        });
                    }),
            )
        })
        .when(can_resume, |el| {
            el.child(
                GridCellButton::new("pw-resume")
                    .icon(IconName::Play)
                    .label("Resume")
                    .tone(GridTone::Chrome)
                    .rest_fg(chrome_text)
                    .border(CellBorder::Start)
                    .on_click(move |_, _, cx| {
                        let id = id_resume.clone();
                        let _ = app_resume.update(cx, |app, cx| {
                            app.resume_download(id, cx);
                        });
                    }),
            )
        })
        .when(can_cancel, |el| {
            el.child(
                GridCellButton::new("pw-cancel")
                    .icon(IconName::X)
                    .label("Cancel")
                    .tone(GridTone::Chrome)
                    .border(CellBorder::Start)
                    .on_click(move |_, _, cx| {
                        let id = id_cancel.clone();
                        let _ = app_cancel.update(cx, |app, cx| {
                            app.cancel_download(id, cx);
                        });
                    }),
            )
        })
        .when(is_completed, |el| {
            el.child(
                GridCellButton::new("pw-open-file")
                    .icon(IconName::File)
                    .label("Open")
                    .tone(GridTone::Chrome)
                    .rest_fg(chrome_text)
                    .border(CellBorder::Start)
                    .on_click(move |_, _, cx| {
                        let path = path_open.clone();
                        let _ = app_open.update(cx, |app, cx| {
                            app.open_downloaded_file(path, cx);
                        });
                    }),
            )
            .child(
                GridCellButton::new("pw-open-folder")
                    .icon(IconName::FolderOpen)
                    .label("Open Folder")
                    .tone(GridTone::Chrome)
                    .border(CellBorder::Start)
                    .on_click(move |_, _, cx| {
                        let path = path_folder.clone();
                        let _ = app_folder.update(cx, |app, cx| {
                            app.open_download_folder(path, cx);
                        });
                    }),
            )
        })
        .child(
            GridCellButton::new("pw-close")
                .icon(IconName::X)
                .label("Close")
                .tone(GridTone::Chrome)
                .border(CellBorder::Start)
                .on_click(move |_, window, cx| {
                    window_entity.update(cx, |win, cx| {
                        win.close_window(window, cx);
                    });
                }),
        )
}

#[cfg(test)]
mod tests {
    use posthaze_engine::{DownloadId, DownloadState, ProgressSnapshot, Settings};

    use super::{
        CompletionActions, ProgressWindowCompletionOptions, ProgressWindowRegistry, RegistryLookup,
    };
    use crate::view_model::QueueController;

    #[test]
    fn registry_deduplicates_by_download_id_and_cascades_new_windows() {
        let mut registry = ProgressWindowRegistry::default();
        let id_a = DownloadId::from("dl-a");
        let id_b = DownloadId::from("dl-b");

        assert_eq!(registry.begin_open(&id_a), RegistryLookup::New { cascade_idx: 0 });
        registry.insert(id_a.clone(), "handle-a");
        assert_eq!(registry.len(), 1);

        // Re-opening the same DownloadId returns Existing and does not advance cascade.
        assert_eq!(
            registry.begin_open(&id_a),
            RegistryLookup::Existing(&"handle-a")
        );

        // Opening a different DownloadId gets cascade_idx 1.
        assert_eq!(registry.begin_open(&id_b), RegistryLookup::New { cascade_idx: 1 });
        registry.insert(id_b.clone(), "handle-b");
        assert_eq!(registry.len(), 2);

        assert_eq!(ProgressWindowRegistry::<&str>::cascade_offset(0), 0.0);
        assert_eq!(ProgressWindowRegistry::<&str>::cascade_offset(1), 28.0);
        assert_eq!(ProgressWindowRegistry::<&str>::cascade_offset(8), 0.0);

        // Removing id_a allows re-opening it with a fresh cascade index.
        assert_eq!(registry.remove(&id_a), Some("handle-a"));
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.begin_open(&id_a), RegistryLookup::New { cascade_idx: 2 });
    }

    #[test]
    fn registry_remove_and_allocate_clears_stale_entry_and_advances_cascade() {
        let mut registry = ProgressWindowRegistry::default();
        let id_a = DownloadId::from("dl-a");
        let id_b = DownloadId::from("dl-b");

        assert_eq!(registry.remove_and_allocate(&id_a), 0);
        registry.insert(id_a.clone(), "handle-a");
        assert_eq!(registry.len(), 1);

        // Replacing a stale entry for id_a removes it and allocates cascade_idx 1.
        assert_eq!(registry.remove_and_allocate(&id_a), 1);
        assert_eq!(registry.len(), 0);
        assert_eq!(registry.get(&id_a), None);

        // Next new entry gets cascade_idx 2.
        assert_eq!(registry.remove_and_allocate(&id_b), 2);
    }

    #[test]
    fn speed_history_updates_across_progress_snapshot_events() {
        let mut queue = QueueController::default();
        let id = DownloadId::from("dl-speed");

        let active_1 = ProgressSnapshot {
            bytes_downloaded: 1024,
            total_bytes: Some(10_240),
            bytes_per_sec: 4096,
            eta_secs: Some(2),
            state: DownloadState::Active,
            active_workers: 2,
            segments: Vec::new(),
        };
        queue.on_progress_updated(id.clone(), active_1);

        let hist = queue.speed_history.get(&id).expect("speed history created");
        assert_eq!(hist.samples.len(), 1);
        assert_eq!(hist.peak_bytes_per_sec, 4096);
        assert!(hist.active_started_at.is_some());

        // Transitioning to Paused clears active_started_at without dropping peak/samples.
        let paused = ProgressSnapshot {
            bytes_downloaded: 1024,
            total_bytes: Some(10_240),
            bytes_per_sec: 0,
            eta_secs: None,
            state: DownloadState::Paused,
            active_workers: 0,
            segments: Vec::new(),
        };
        queue.on_progress_updated(id.clone(), paused);

        let hist = queue.speed_history.get(&id).expect("speed history retained");
        assert_eq!(hist.samples.len(), 1);
        assert_eq!(hist.peak_bytes_per_sec, 4096);
        assert!(hist.active_started_at.is_none());

        // Resuming with a higher speed updates peak and live_map.
        let active_2 = ProgressSnapshot {
            bytes_downloaded: 5120,
            total_bytes: Some(10_240),
            bytes_per_sec: 8192,
            eta_secs: Some(1),
            state: DownloadState::Active,
            active_workers: 4,
            segments: Vec::new(),
        };
        queue.on_progress_updated(id.clone(), active_2);

        let hist = queue.speed_history.get(&id).expect("speed history updated");
        assert_eq!(hist.peak_bytes_per_sec, 8192);
        assert!(hist.active_started_at.is_some());
        assert_eq!(queue.live_map.get(&id).unwrap().bytes_per_sec, 8192);
    }

    #[test]
    fn resolve_speed_limit_kib_parses_toggle_and_numeric_input() {
        use super::resolve_speed_limit_kib;
        assert_eq!(resolve_speed_limit_kib(false, "512"), Ok(0));
        assert_eq!(resolve_speed_limit_kib(false, "invalid"), Ok(0));
        assert_eq!(resolve_speed_limit_kib(true, " 512 "), Ok(512));
        assert_eq!(resolve_speed_limit_kib(true, "0"), Ok(0));
        assert!(resolve_speed_limit_kib(true, "").is_err());
        assert!(resolve_speed_limit_kib(true, "-10").is_err());
        assert!(resolve_speed_limit_kib(true, "abc").is_err());
    }

    #[test]
    fn completion_options_initialize_from_settings_default() {
        let mut settings = Settings::default();
        assert!(!settings.progress_window_close_on_complete);

        let opts_default =
            ProgressWindowCompletionOptions::from_settings(&settings, Some(DownloadState::Active));
        assert!(!opts_default.close_on_complete);
        assert!(!opts_default.open_file_on_complete);
        assert!(!opts_default.open_folder_on_complete);

        settings.progress_window_close_on_complete = true;
        let opts_enabled =
            ProgressWindowCompletionOptions::from_settings(&settings, Some(DownloadState::Active));
        assert!(opts_enabled.close_on_complete);
        assert!(!opts_enabled.open_file_on_complete);
        assert!(!opts_enabled.open_folder_on_complete);
    }

    #[test]
    fn completion_actions_trigger_once_on_transition_to_completed() {
        let settings = Settings {
            progress_window_close_on_complete: true,
            ..Settings::default()
        };
        let mut opts =
            ProgressWindowCompletionOptions::from_settings(&settings, Some(DownloadState::Active));
        opts.open_file_on_complete = true;

        assert_eq!(
            opts.on_state_observed(DownloadState::Active),
            CompletionActions::default()
        );
        assert_eq!(
            opts.on_state_observed(DownloadState::Completed),
            CompletionActions {
                open_file: true,
                open_folder: false,
                close_window: true,
            }
        );
        // Subsequent Completed notifications must not re-trigger.
        assert_eq!(
            opts.on_state_observed(DownloadState::Completed),
            CompletionActions::default()
        );

        // Opening a window for an already-completed download must not auto-trigger.
        let mut already_done = ProgressWindowCompletionOptions::from_settings(
            &settings,
            Some(DownloadState::Completed),
        );
        already_done.open_file_on_complete = true;
        already_done.open_folder_on_complete = true;
        assert_eq!(
            already_done.on_state_observed(DownloadState::Completed),
            CompletionActions::default()
        );
    }
}
