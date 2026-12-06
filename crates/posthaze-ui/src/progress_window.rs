//! Dedicated IDM-style `DownloadProgressWindow` and its deduplicating window registry.

use std::collections::HashMap;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chronophoto_ui::components::actions::{GridBoxedButton, GridCellButton};
use chronophoto_ui::components::forms::{NumberInput, Switch};
use chronophoto_ui::components::indicators::{GridBadge, GridStatusDot};
use chronophoto_ui::components::layout::{BrandPlate, GridKvRow};
use chronophoto_ui::components::navigation::{TabItem, Tabs, TabsVariant};
use chronophoto_ui::components::overlays::GridModalFooter;
use chronophoto_ui::components::shared::{BadgeTone, CellBorder, ControlSized as _, GridTone};
use chronophoto_ui::palette::{PaletteTone, ThemeBackdrop, ThemePalette};
use chronophoto_ui::platform::{
    apply_window_backdrop, assert_window_dark_mode, is_forced_mica_polarity,
    sync_theme_and_backdrops,
};
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::{TYPE_BODY, TYPE_HEADER, TYPE_MICRO};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Theme, TitleBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use posthaze_engine::{DownloadId, DownloadState, SegmentProgress};

use crate::PosthazeApp;
use crate::assets::BRAND_LOGO_SVG;
use crate::inspector::{
    InspectorStatsSummary, nice_speed_ceiling, paint_speed_oscilloscope, render_byte_map_ruler,
};
use crate::motion::RowMotionSample;
use crate::view_model::{
    DownloadRowView, SpeedHistory, format_bytes, format_eta, format_speed,
};

const PROGRESS_WINDOW_WIDTH: f32 = 640.0;
const PROGRESS_WINDOW_HEIGHT: f32 = 540.0;
const PROGRESS_WINDOW_MIN_WIDTH: f32 = 520.0;
const PROGRESS_WINDOW_MIN_HEIGHT: f32 = 420.0;

/// Tabs inside [`DownloadProgressWindow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ProgressWindowTab {
    /// Live throughput graph and per-`Segment` connection status.
    #[default]
    StatusAndConnections,
    /// Per-`Download` speed limiter controls (Ticket 04).
    SpeedLimiter,
    /// Post-completion automation checkboxes (Ticket 04).
    OptionsOnCompletion,
    /// Target path, headers/metadata, and `Integrity Checksum` verification (Ticket 05).
    DetailsAndChecksums,
}

/// Handle pair for an open [`DownloadProgressWindow`].
#[derive(Clone)]
pub(crate) struct ProgressWindowHandle {
    pub(crate) window: AnyWindowHandle,
    pub(crate) entity: WeakEntity<DownloadProgressWindow>,
}

/// Result of looking up a [`DownloadId`] in [`ProgressWindowRegistry`].
#[derive(Debug, PartialEq, Eq)]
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
    /// Checks whether `id` already has an open window, or allocates the next cascade index.
    pub(crate) fn begin_open(&mut self, id: &DownloadId) -> RegistryLookup<&H> {
        if let Some(existing) = self.windows.get(id) {
            RegistryLookup::Existing(existing)
        } else {
            let cascade_idx = self.next_cascade;
            self.next_cascade = self.next_cascade.wrapping_add(1);
            RegistryLookup::New { cascade_idx }
        }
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
    main_app: WeakEntity<PosthazeApp>,
    focus_handle: FocusHandle,
    speed_limit_enabled: bool,
    speed_limit_input: Entity<InputState>,
    speed_limit_error: Option<String>,
    _appearance_subscription: Subscription,
}

struct ProgressViewSnapshot {
    row: Option<DownloadRowView>,
    segments: Vec<SegmentProgress>,
    speed_history: Option<SpeedHistory>,
    motion: RowMotionSample,
    global_speed_limit_kib: u64,
}

impl DownloadProgressWindow {
    /// Opens a cascaded `DownloadProgressWindow` for `download_id`.
    pub(crate) fn open(
        download_id: DownloadId,
        cascade_idx: usize,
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
        let main_app_for_fallback = main_app.clone();

        let options = WindowOptions {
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
            ..TitleBar::window_options()
        };

        let mut window_entity: Option<Entity<DownloadProgressWindow>> = None;
        let Ok((handle, _)) = gpui_kit::open_window(options, cx, |window, cx| {
            let entity = cx.new(|cx| {
                Self::new(download_id, main_app, window, cx)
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
        if backdrop_failed
            && active_palette.backdrop != ThemeBackdrop::Opaque
            && let Ok((theme_id, accent)) =
                main_app_for_fallback.update(cx, |app, _| app.active_theme_selection())
        {
            sync_theme_and_backdrops(&theme_id, accent.as_deref(), cx);
        }

        Some(ProgressWindowHandle {
            window: handle,
            entity: entity.downgrade(),
        })
    }

    fn new(
        download_id: DownloadId,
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

        let initial_limit_kib = main_app
            .read_with(cx, |app, _| {
                app.queue
                    .row_by_id(&download_id)
                    .map_or(0, |r| r.speed_limit_kib)
            })
            .unwrap_or(0);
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

        Self {
            download_id,
            active_tab: ProgressWindowTab::StatusAndConnections,
            main_app,
            focus_handle,
            speed_limit_enabled,
            speed_limit_input,
            speed_limit_error: None,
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

    fn read_snapshot(&self, cx: &App) -> ProgressViewSnapshot {
        let now = Instant::now();
        self.main_app
            .read_with(cx, |app, _| {
                let row = app.queue.row_by_id(&self.download_id).cloned();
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
                    segments,
                    speed_history,
                    motion,
                    global_speed_limit_kib,
                }
            })
            .unwrap_or(ProgressViewSnapshot {
                row: None,
                segments: Vec::new(),
                speed_history: None,
                motion: RowMotionSample::default(),
                global_speed_limit_kib: 0,
            })
    }

    fn render_titlebar(&self, filename: Option<&str>, cx: &Context<Self>) -> impl IntoElement {
        let chrono = cx.chrono();
        let palette = chrono.palette;
        let control_radius = chrono.tokens.radii.control;
        let title_label = match filename {
            Some(name) if !name.is_empty() => format!("{name} — Download Progress"),
            _ => "Download Progress".to_string(),
        };
        TitleBar::new()
            .h(px(40.0))
            .pl(px(8.0))
            .pr(px(6.0))
            .bg(palette.chrome_bg.hsla())
            .border_b_0()
            .child(
                div().w_full().h_full().flex().items_center().child(
                    div()
                        .h(px(24.0))
                        .px_2p5()
                        .rounded(control_radius)
                        .border_1()
                        .border_color(palette.chrome_border.hsla())
                        .bg(palette.chrome_elevated.hsla())
                        .flex()
                        .items_center()
                        .gap_2()
                        .overflow_hidden()
                        .child(BrandPlate::new("POSTHAZE").logo_svg(BRAND_LOGO_SVG))
                        .child(
                            div()
                                .font_family(Theme::global(cx).mono_font_family.clone())
                                .text_size(TYPE_MICRO)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.chrome_muted.hsla())
                                .truncate()
                                .child(title_label),
                        ),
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
}

impl Render for DownloadProgressWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.chrono().palette;
        let mono = Theme::global(cx).mono_font_family.clone();
        let chrome_bg = palette.chrome_bg.hsla();
        let chrome_elevated = palette.chrome_elevated.hsla();
        let chrome_border = palette.chrome_border.hsla();
        let chrome_text = palette.chrome_text.hsla();
        let chrome_muted = palette.chrome_muted.hsla();

        let snap = self.read_snapshot(cx);
        let filename_opt = snap.row.as_ref().map(|r| r.filename.clone());

        let body = if let Some(row) = snap.row {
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
            let tab_bar = Tabs::new("progress-window-tabs")
                .variant(TabsVariant::Line)
                .sm()
                .selected(self.active_tab)
                .item(TabItem::new(
                    ProgressWindowTab::StatusAndConnections,
                    "Status & Connections",
                ))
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
                    "Details & Checksums",
                ))
                .on_change(move |tab, _, cx| {
                    e_tab.update(cx, |win, cx| {
                        win.active_tab = *tab;
                        cx.notify();
                    });
                });

            let tab_content = match self.active_tab {
                ProgressWindowTab::StatusAndConnections => render_status_and_connections_tab(
                    &row,
                    &snap.segments,
                    snap.speed_history.as_ref(),
                    &stats,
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
                ProgressWindowTab::OptionsOnCompletion => render_placeholder_tab(
                    "OPTIONS ON COMPLETION",
                    "Configure close-on-complete, open file, and open folder actions in Ticket 04.",
                    &palette,
                    mono.clone(),
                ),
                ProgressWindowTab::DetailsAndChecksums => render_placeholder_tab(
                    "DETAILS & CHECKSUMS",
                    "Inspect target path, HTTP metadata, and integrity checksum verification in Ticket 05.",
                    &palette,
                    mono.clone(),
                ),
            };

            let footer = render_footer(&row, self.main_app.clone(), cx.entity().clone(), &palette);

            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .bg(chrome_bg)
                .child(
                    div()
                        .px_3()
                        .pt_2p5()
                        .pb_2()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .bg(chrome_elevated)
                        .border_b_1()
                        .border_color(chrome_border)
                        .child(header)
                        .child(ruler),
                )
                .child(
                    div()
                        .px_3()
                        .border_b_1()
                        .border_color(chrome_border)
                        .bg(chrome_bg)
                        .child(tab_bar),
                )
                .child(div().flex_1().min_h_0().p_3().flex().flex_col().child(tab_content))
                .child(footer)
                .into_any_element()
        } else {
            let e_close = cx.entity().clone();
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .bg(chrome_bg)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(mono)
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_muted)
                        .child("This download is no longer in the queue."),
                )
                .child(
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
            .child(self.render_titlebar(filename_opt.as_deref(), cx))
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

    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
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
                .font_family(mono.clone())
                .text_size(TYPE_MICRO)
                .text_color(chrome_muted)
                .truncate()
                .child(display_url),
        )
        .child(
            div()
                .grid()
                .grid_cols(3)
                .gap_x_3()
                .gap_y_0p5()
                .pt_1()
                .border_t_1()
                .border_color(chrome_border)
                .child(GridKvRow::new("SIZE", total_str))
                .child(GridKvRow::new("DOWNLOADED", downloaded_str))
                .child(GridKvRow::new("SPEED", stats.current_speed.clone()))
                .child(GridKvRow::new("ETA", eta_str))
                .child(GridKvRow::new("RESUME", resume_str))
                .child(GridKvRow::new("WORKERS", stats.workers_label.clone())),
        )
}

fn render_status_and_connections_tab(
    row: &DownloadRowView,
    segments: &[SegmentProgress],
    speed_history: Option<&SpeedHistory>,
    stats: &InspectorStatsSummary,
    palette: &ThemePalette,
    mono: SharedString,
) -> AnyElement {
    let chrome_bg = palette.chrome_bg.hsla();
    let chrome_elevated = palette.chrome_elevated.hsla();
    let chrome_border = palette.chrome_border.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let live_color = palette.accent.hsla();
    let avg_color = palette.info.hsla();
    let success = palette.success.hsla();
    let accent = palette.accent.hsla();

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

    let graph_panel = div()
        .h(px(140.0))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .border_1()
        .border_color(chrome_border)
        .bg(chrome_elevated)
        .child(
            div()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(chrome_border)
                .flex()
                .items_center()
                .justify_between()
                .font_family(mono.clone())
                .text_size(TYPE_HEADER)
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
                    let grid_col = chrome_border.opacity(0.45);
                    let area_col = live_color.opacity(0.14);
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
                                .font_family(mono.clone())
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
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_muted)
                        .child(if is_active {
                            "Collecting live throughput samples…"
                        } else {
                            "No active throughput samples"
                        })
                        .into_any_element()
                }),
        );

    let segments_header = div()
        .px_2()
        .py_1()
        .bg(chrome_elevated)
        .border_b_1()
        .border_color(chrome_border)
        .grid()
        .grid_cols(4)
        .gap_2()
        .font_family(mono.clone())
        .text_size(TYPE_HEADER)
        .text_color(chrome_muted)
        .child("SEG")
        .child("BYTE RANGE")
        .child("DOWNLOADED")
        .child("STATUS");

    let segments_body = if segments.is_empty() {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .font_family(mono.clone())
            .text_size(TYPE_MICRO)
            .text_color(chrome_muted)
            .child("No segment connections recorded")
            .into_any_element()
    } else {
        div()
            .id("progress-window-segments-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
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
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(chrome_border.opacity(0.5))
                    .grid()
                    .grid_cols(4)
                    .gap_2()
                    .items_center()
                    .font_family(mono.clone())
                    .text_size(TYPE_MICRO)
                    .text_color(chrome_text)
                    .child(format!("#{}", seg.id))
                    .child(div().truncate().child(range_label))
                    .child(div().truncate().child(downloaded_label))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_color(seg_color)
                            .child(GridStatusDot::new(seg_color))
                            .child(seg_status),
                    )
            }))
            .into_any_element()
    };

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(graph_panel)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .border_1()
                .border_color(chrome_border)
                .bg(chrome_bg)
                .child(segments_header)
                .child(segments_body),
        )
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

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .border_1()
            .border_color(palette.chrome_border.hsla())
            .bg(palette.chrome_elevated.hsla())
            .p_3()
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
                                    .text_color(palette.chrome_text.hsla())
                                    .child("Enable Speed Limiter"),
                            )
                            .child(
                                div()
                                    .text_size(TYPE_MICRO)
                                    .text_color(palette.chrome_muted.hsla())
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
                            .text_color(palette.chrome_text.hsla())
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
                            .text_color(palette.chrome_muted.hsla())
                            .child("QUICK PRESETS"),
                    )
                    .child(preset_row),
            )
            .child(
                div()
                    .mt_auto()
                    .pt_2()
                    .border_t_1()
                    .border_color(palette.chrome_border.hsla())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(GridKvRow::new("PER-DOWNLOAD CAP", current_cap_label))
                    .child(GridKvRow::new("EFFECTIVE CAP", effective_cap_label)),
            )
            .into_any_element()
    }
}

fn render_placeholder_tab(
    title: &'static str,
    description: &'static str,
    palette: &ThemePalette,
    mono: SharedString,
) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1p5()
        .border_1()
        .border_color(palette.chrome_border.hsla())
        .bg(palette.chrome_elevated.hsla())
        .p_4()
        .child(
            div()
                .font_family(mono.clone())
                .text_size(TYPE_HEADER)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette.chrome_text.hsla())
                .child(title),
        )
        .child(
            div()
                .font_family(mono)
                .text_size(TYPE_MICRO)
                .text_color(palette.chrome_muted.hsla())
                .child(description),
        )
        .into_any_element()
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
    use posthaze_engine::{DownloadId, DownloadState, ProgressSnapshot};

    use super::{ProgressWindowRegistry, RegistryLookup};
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
}
