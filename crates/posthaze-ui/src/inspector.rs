//! Bottom docked Selected Download Inspector with Graduated Interval Byte-Map Ruler
//! and Tabbed Plate Telemetry (Speed Oscilloscope, Segment Breakdown, and Metadata Ledger).

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chronophoto_ui::components::actions::GridCellButton;
use chronophoto_ui::components::indicators::{
    AlertBanner, GridProgressTrack, GridStatusDot,
};
use chronophoto_ui::components::layout::GridKvRow;
use chronophoto_ui::components::navigation::{TabItem, Tabs, TabsVariant};
use chronophoto_ui::components::shared::{
    AlertTone, CellBorder, ControlSized as _, GridTone,
};
use chronophoto_ui::palette::ThemePalette;
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::{TYPE_BODY, TYPE_HEADER, TYPE_MICRO};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use posthaze_engine::{DownloadId, DownloadState, SegmentProgress};

use crate::motion::RowMotionSample;
use crate::view_model::{
    ByteMapSegment, DownloadRowView, InspectorTab, SpeedHistory, format_bytes, format_duration_hms,
    format_eta, format_speed, format_unix_timestamp_local, normalize_byte_map_segments,
    progress_bar_colors,
};

pub(crate) struct InspectorCallbacks<F1, F2, F3, F4> {
    pub on_restart_fresh: F1,
    pub on_delete: F2,
    pub on_toggle_collapse: F3,
    pub on_select_tab: F4,
}

/// Computed timing and throughput summary for the selected download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InspectorStatsSummary {
    pub added_label: String,
    pub updated_key: &'static str,
    pub updated_label: String,
    pub elapsed_label: String,
    pub completion_key: &'static str,
    pub completion_label: String,
    pub current_speed: String,
    pub avg_speed: String,
    pub peak_speed: String,
    pub workers_label: String,
}

impl InspectorStatsSummary {
    pub(crate) fn from_row(
        row: &DownloadRowView,
        history: Option<&SpeedHistory>,
        segments_len: usize,
        now_instant: Instant,
        now_unix_secs: i64,
    ) -> Self {
        let added_label = format_unix_timestamp_local(row.created_at);
        let updated_key = match row.state {
            DownloadState::Completed => "COMPLETED",
            DownloadState::Failed => "FAILED AT",
            _ => "UPDATED",
        };
        let updated_label = format_unix_timestamp_local(row.updated_at);

        let session_elapsed = history.and_then(|h| h.session_elapsed_secs(now_instant));
        let persisted_span = (row.updated_at > 0 && row.created_at > 0)
            .then(|| row.updated_at.saturating_sub(row.created_at) as u64);

        let elapsed_secs = match row.state {
            DownloadState::Active => session_elapsed.or_else(|| {
                (row.created_at > 0 && now_unix_secs >= row.created_at)
                    .then(|| (now_unix_secs - row.created_at) as u64)
            }),
            DownloadState::Completed => session_elapsed.filter(|&s| s > 0).or(persisted_span),
            _ => session_elapsed.or(persisted_span),
        };

        let elapsed_label = elapsed_secs
            .map(format_duration_hms)
            .unwrap_or_else(|| "—".to_string());

        let (completion_key, completion_label) = match row.state {
            DownloadState::Completed => (
                "TIME TO COMPLETE",
                session_elapsed
                    .filter(|&s| s > 0)
                    .or_else(|| persisted_span.filter(|&s| s > 0))
                    .map(format_duration_hms)
                    .unwrap_or_else(|| "—".to_string()),
            ),
            DownloadState::Active => match (elapsed_secs, row.eta_secs) {
                (Some(el), Some(eta)) => (
                    "EST. TOTAL / ETA",
                    format!("~{} (ETA {})", format_duration_hms(el + eta), format_eta(Some(eta))),
                ),
                (None, Some(eta)) => ("ETA REMAINING", format_eta(Some(eta))),
                _ => ("EST. TOTAL", "Calculating…".to_string()),
            },
            _ => (
                "TIME TO COMPLETE",
                row.eta_secs
                    .map(|eta| format!("ETA {}", format_eta(Some(eta))))
                    .unwrap_or_else(|| "—".to_string()),
            ),
        };

        let hist_avg = history.map_or(0, SpeedHistory::average_bytes_per_sec);
        let derived_avg = if row.state == DownloadState::Completed && hist_avg == 0 {
            let secs = persisted_span.filter(|&s| s > 0).or(session_elapsed.filter(|&s| s > 0));
            secs.map_or(0, |s| row.bytes_downloaded / s)
        } else {
            hist_avg
        };
        let peak_bps = history
            .map_or(0, |h| h.peak_bytes_per_sec)
            .max(row.bytes_per_sec);

        let seg_count = segments_len.max(row.segment_count);
        let workers_label = if row.state == DownloadState::Active {
            format!("{} active · {} segs", row.active_workers, seg_count)
        } else {
            format!("{seg_count} segs")
        };

        Self {
            added_label,
            updated_key,
            updated_label,
            elapsed_label,
            completion_key,
            completion_label,
            current_speed: format_speed(row.bytes_per_sec),
            avg_speed: format_speed(derived_avg),
            peak_speed: format_speed(peak_bps),
            workers_label,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_inspector<F1, F2, F3, F4>(
    selected: Option<&DownloadRowView>,
    segments: &[SegmentProgress],
    speed_history: Option<&SpeedHistory>,
    active_tab: InspectorTab,
    collapsed: bool,
    motion: RowMotionSample,
    cx: &App,
    callbacks: InspectorCallbacks<F1, F2, F3, F4>,
) -> AnyElement
where
    F1: Fn(DownloadId, &mut Window, &mut App) + 'static,
    F2: Fn(DownloadId, bool, &mut Window, &mut App) + 'static,
    F3: Fn(&mut Window, &mut App) + 'static,
    F4: Fn(InspectorTab, &mut Window, &mut App) + 'static,
{
    let palette = cx.chrono().palette;
    let chrome_muted = palette.chrome_muted.hsla();
    let mono = Theme::global(cx).mono_font_family.clone();

    let on_toggle_collapse = callbacks.on_toggle_collapse;
    let on_select_tab = callbacks.on_select_tab;

    let Some(row) = selected else {
        let header = render_inspector_empty_header(
            collapsed,
            &palette,
            mono.clone(),
            on_toggle_collapse,
        );
        if collapsed {
            return div()
                .size_full()
                .flex()
                .items_center()
                .child(header)
                .into_any_element();
        }
        return div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .font_family(mono)
                            .text_size(TYPE_BODY)
                            .line_height(px(18.0))
                            .text_color(chrome_muted)
                            .child(
                                "Select a download above to inspect its byte-map progress, speed telemetry, and segments",
                            ),
                    ),
            )
            .into_any_element();
    };

    let tab_bar = Tabs::new("inspector-plate-tabs")
        .variant(TabsVariant::Plate)
        .sm()
        .selected(active_tab)
        .collapsible(!collapsed, move |_, window, cx| {
            on_toggle_collapse(window, cx);
        })
        .item(TabItem::new(InspectorTab::Telemetry, "TELEMETRY"))
        .item(TabItem::new(
            InspectorTab::Segments,
            inspector_segments_disclosure_title(segments.len()),
        ))
        .item(TabItem::new(InspectorTab::Ledger, "LEDGER"))
        .on_change(move |tab, window, cx| on_select_tab(*tab, window, cx));

    if collapsed {
        return div()
            .size_full()
            .flex()
            .items_center()
            .child(div().w_full().child(tab_bar))
            .into_any_element();
    }

    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let stats = InspectorStatsSummary::from_row(
        row,
        speed_history,
        segments.len(),
        Instant::now(),
        now_unix_secs,
    );

    let id_restart = row.id.clone();
    let id_delete = row.id.clone();

    let tab_body = match active_tab {
        InspectorTab::Telemetry => render_telemetry_tab(
            row,
            speed_history,
            &stats,
            &palette,
            mono.clone(),
        ),
        InspectorTab::Segments => {
            render_segments_tab(row, segments, motion, &palette, mono.clone())
        }
        InspectorTab::Ledger => render_ledger_tab(row, &stats, segments.len(), &palette, mono.clone()),
    };

    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        // Unified drawer header: Line Tabs + built-in collapse toggle
        .child(div().w_full().flex_shrink_0().child(tab_bar))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .px_4()
                .pt_2()
                .pb_2p5()
                .flex()
                .flex_col()
                .gap_1p5()
                .overflow_hidden()
                .when(row.state == DownloadState::Failed, |el| {
                    let diag = crate::errors::describe_error(
                        row.error_message.as_deref().unwrap_or(""),
                        row.is_resource_changed,
                    );
                    let msg = format!("{}: {}", diag.headline, diag.detail);
                    let tip_full = match diag.tip {
                        Some(t) => format!("{msg}\n{t}"),
                        None => msg.clone(),
                    };
                    el.child(
                        AlertBanner::new("errata-diagnostic-text", msg)
                            .tone(AlertTone::Danger)
                            .tooltip(tip_full)
                            .when(row.is_resource_changed, |banner| {
                                banner.action(
                                    GridCellButton::new("errata-restart-fresh")
                                        .icon(IconName::RotateCcw)
                                        .label("Restart fresh")
                                        .tooltip("Restart Fresh")
                                        .tone(GridTone::Chrome)
                                        .border(CellBorder::Start)
                                        .compact(true)
                                        .on_click(move |_, window, cx| {
                                            (callbacks.on_restart_fresh)(
                                                id_restart.clone(),
                                                window,
                                                cx,
                                            );
                                        }),
                                )
                            })
                            .action(
                                GridCellButton::new("errata-delete")
                                    .icon(IconName::Trash)
                                    .label("Delete")
                                    .tooltip("Remove / Recycle (Shift+Click: Permanent)")
                                    .tone(GridTone::Danger)
                                    .border(CellBorder::Start)
                                    .compact(true)
                                    .on_click(move |ev, window, cx| {
                                        (callbacks.on_delete)(
                                            id_delete.clone(),
                                            ev.modifiers().shift,
                                            window,
                                            cx,
                                        );
                                    }),
                            ),
                    )
                })
                // Active Tab Plate
                .child(div().flex_1().min_h_0().overflow_hidden().child(tab_body)),
        )
        .into_any_element()
}

fn render_inspector_empty_header<F>(
    collapsed: bool,
    palette: &ThemePalette,
    mono: SharedString,
    on_toggle_collapse: F,
) -> impl IntoElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let plate_bg = palette.chrome_elevated.hsla().opacity(0.5);
    let soft_border = palette.chrome_border.hsla().opacity(0.65);
    let surface_hover = palette.surface_hover.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let toggle_icon = if collapsed {
        IconName::ChevronDown
    } else {
        IconName::ChevronUp
    };

    div()
        .h(px(28.0))
        .w_full()
        .flex_shrink_0()
        .bg(plate_bg)
        .when(!collapsed, |el| el.border_b_1().border_color(soft_border))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .px_3()
                .flex()
                .items_center()
                .font_family(mono)
                .text_size(TYPE_MICRO)
                .text_color(chrome_muted)
                .truncate()
                .child("NO DOWNLOAD SELECTED"),
        )
        .child(
            div()
                .id("inspector-empty-collapse-toggle")
                .w(px(28.0))
                .h(px(28.0))
                .flex_shrink_0()
                .border_l_1()
                .border_color(soft_border)
                .flex()
                .items_center()
                .justify_center()
                .text_color(chrome_muted)
                .cursor_pointer()
                .hover(move |s| s.bg(surface_hover).text_color(chrome_text))
                .on_click(move |_, window, cx| on_toggle_collapse(window, cx))
                .child(Icon::new(toggle_icon).size(px(12.0))),
        )
}

fn render_telemetry_tab(
    row: &DownloadRowView,
    speed_history: Option<&SpeedHistory>,
    stats: &InspectorStatsSummary,
    palette: &ThemePalette,
    mono: SharedString,
) -> AnyElement {
    let chrome_border = palette.chrome_border.hsla();
    let chrome_bg = palette.chrome_bg.hsla();
    let chrome_elevated = palette.chrome_elevated.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let live_color = if row.state == DownloadState::Completed {
        palette.success.hsla()
    } else {
        palette.accent.hsla()
    };
    let avg_color = palette.info.hsla();

    let samples: Vec<u64> = speed_history
        .map(|h| h.samples.iter().copied().collect())
        .unwrap_or_default();
    let avg_series: Vec<u64> = speed_history
        .map(|h| h.moving_average_series(6))
        .unwrap_or_default();
    let max_sample = samples
        .iter()
        .copied()
        .chain(avg_series.iter().copied())
        .max()
        .unwrap_or(0)
        .max(1024);
    let scale_max = nice_speed_ceiling(max_sample);
    let is_active = row.state == DownloadState::Active;
    let empty_msg = if row.state == DownloadState::Completed {
        format!(
            "Completed · Mean throughput {} in {}",
            stats.avg_speed, stats.completion_label
        )
    } else if is_active {
        "Sampling live throughput…".to_string()
    } else {
        "No live session samples — start or resume to plot throughput".to_string()
    };

    let graph_pane = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .font_family(mono.clone())
                .text_size(TYPE_MICRO)
                .line_height(px(14.0))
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
                                .child(GridStatusDot::new(live_color).size(7.0).round(false))
                                .child("INSTANT"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(GridStatusDot::new(avg_color).size(7.0).round(false))
                                .child("MOVING AVG"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(format!("CUR {}", stats.current_speed))
                        .child(format!("AVG {}", stats.avg_speed))
                        .child(
                            div()
                                .text_color(chrome_text)
                                .child(format!("PEAK {}", stats.peak_speed)),
                        ),
                ),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(chrome_bg)
                .border_1()
                .border_color(chrome_border)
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
                        .px_3()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_muted)
                        .child(empty_msg)
                        .into_any_element()
                }),
        );

    let stats_pane = div()
        .id("inspector-telemetry-stats-scroll")
        .w(px(310.0))
        .flex_shrink_0()
        .h_full()
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .border_1()
                .border_color(chrome_border)
                .bg(chrome_elevated)
                .flex()
                .flex_col()
                .child(compact_stat_row(
                    "ADDED",
                    &stats.added_label,
                    false,
                    palette,
                    mono.clone(),
                ))
                .child(compact_stat_row(
                    stats.updated_key,
                    &stats.updated_label,
                    true,
                    palette,
                    mono.clone(),
                ))
                .child(compact_stat_row(
                    "ELAPSED",
                    &stats.elapsed_label,
                    true,
                    palette,
                    mono.clone(),
                ))
                .child(compact_stat_row(
                    stats.completion_key,
                    &stats.completion_label,
                    true,
                    palette,
                    mono.clone(),
                ))
                .child(compact_stat_row(
                    "PEAK / AVG",
                    &format!("{} / {}", stats.peak_speed, stats.avg_speed),
                    true,
                    palette,
                    mono.clone(),
                ))
                .child(compact_stat_row(
                    "WORKERS",
                    &stats.workers_label,
                    true,
                    palette,
                    mono,
                )),
        );

    div()
        .size_full()
        .pt_1()
        .flex()
        .gap_3()
        .overflow_hidden()
        .child(graph_pane)
        .child(stats_pane)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_speed_oscilloscope(
    bounds: Bounds<Pixels>,
    samples: &[u64],
    avg_series: &[u64],
    scale_max: u64,
    live_color: Hsla,
    area_color: Hsla,
    avg_color: Hsla,
    grid_color: Hsla,
    is_active: bool,
    window: &mut Window,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 8.0 || h <= 8.0 || samples.len() < 2 {
        return;
    }

    // 1px horizontal quartile gridlines (25%, 50%, 75%)
    for q in 1..=3 {
        let y = bounds.origin.y + px(h * (q as f32 / 4.0));
        window.paint_quad(fill(
            Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, px(1.0))),
            grid_color,
        ));
    }
    // Vertical quarter time markers
    for q in 1..=3 {
        let x = bounds.origin.x + px(w * (q as f32 / 4.0));
        window.paint_quad(fill(
            Bounds::new(point(x, bounds.origin.y), size(px(1.0), bounds.size.height)),
            grid_color.opacity(0.65),
        ));
    }

    let pad_y = 4.0_f32;
    let plot_h = (h - pad_y * 2.0).max(1.0);
    let denom = scale_max.max(1) as f32;
    let step_x = w / (samples.len() - 1) as f32;

    let pt_for = |idx: usize, val: u64| -> Point<Pixels> {
        let ratio = (val as f32 / denom).clamp(0.0, 1.0);
        let x = bounds.origin.x + px(idx as f32 * step_x);
        let y = bounds.origin.y + px(pad_y + plot_h * (1.0 - ratio));
        point(x, y)
    };

    // Translucent area under instantaneous speed curve
    let bottom_y = bounds.origin.y + bounds.size.height;
    let mut area = PathBuilder::fill();
    area.move_to(point(bounds.origin.x, bottom_y));
    for (i, &val) in samples.iter().enumerate() {
        area.line_to(pt_for(i, val));
    }
    area.line_to(point(bounds.origin.x + bounds.size.width, bottom_y));
    area.close();
    if let Ok(path) = area.build() {
        window.paint_path(path, area_color);
    }

    // Cyanotype Blue moving-average baseline
    if avg_series.len() == samples.len() {
        let mut avg_path = PathBuilder::stroke(px(1.25));
        for (i, &val) in avg_series.iter().enumerate() {
            let p = pt_for(i, val);
            if i == 0 {
                avg_path.move_to(p);
            } else {
                avg_path.line_to(p);
            }
        }
        if let Ok(path) = avg_path.build() {
            window.paint_path(path, avg_color.opacity(0.9));
        }
    }

    // Selenium Amber instantaneous trace
    let mut live_path = PathBuilder::stroke(px(1.75));
    let mut last_pt = point(bounds.origin.x, bottom_y);
    for (i, &val) in samples.iter().enumerate() {
        let p = pt_for(i, val);
        if i == 0 {
            live_path.move_to(p);
        } else {
            live_path.line_to(p);
        }
        last_pt = p;
    }
    if let Ok(path) = live_path.build() {
        window.paint_path(path, live_color);
    }

    // Live terminal cursor reticle on the latest sample
    if is_active {
        window.paint_quad(fill(
            Bounds::new(
                point(last_pt.x - px(3.0), last_pt.y - px(2.5)),
                size(px(5.0), px(5.0)),
            ),
            live_color,
        ));
    }
}

fn compact_stat_row(
    label: &str,
    value: &str,
    border_top: bool,
    palette: &ThemePalette,
    mono: SharedString,
) -> impl IntoElement {
    let chrome_border = palette.chrome_border.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();

    div()
        .w_full()
        .min_h(px(22.0))
        .px_2p5()
        .py_0p5()
        .when(border_top, |el| el.border_t_1().border_color(chrome_border))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .font_family(mono)
        .text_size(TYPE_MICRO)
        .line_height(px(15.0))
        .child(
            div()
                .flex_shrink_0()
                .text_color(chrome_muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(chrome_text)
                .child(value.to_string()),
        )
}

#[derive(IntoElement)]
pub(crate) struct ByteMapRuler {
    track_id: &'static str,
    normalized: Vec<ByteMapSegment>,
    total_label: String,
    cp_ratio: f32,
    checkpointed_bytes: u64,
    inflight_delta: u64,
    state: DownloadState,
    motion: RowMotionSample,
    palette: ThemePalette,
    mono: SharedString,
}

impl RenderOnce for ByteMapRuler {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let chrome_bg = self.palette.chrome_bg.hsla();
        let chrome_border = self.palette.chrome_border.hsla();
        let chrome_text = self.palette.chrome_text.hsla();
        let chrome_muted = self.palette.chrome_muted.hsla();
        let success = self.palette.success.hsla();
        let bar_colors = progress_bar_colors(self.state, &self.palette);
        let is_active = self.state == DownloadState::Active;
        let is_completed = self.state == DownloadState::Completed;

        let hover_state = window.use_keyed_state(
            (ElementId::from(self.track_id), "hover-seg"),
            cx,
            |_, _| None::<usize>,
        );
        let hovered_idx = *hover_state.read(cx);
        let hovered_seg = hovered_idx.and_then(|i| self.normalized.get(i)).cloned();

        let major_tick = chrome_muted.opacity(0.65);
        let medium_tick = chrome_border.opacity(0.8);
        let minor_tick = chrome_border.opacity(0.45);
        let baseline_col = chrome_border.opacity(0.5);

        let track_id = self.track_id;
        let has_hover = hovered_idx.is_some();

        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .font_family(self.mono.clone())
                            .text_size(TYPE_MICRO)
                            .line_height(px(13.0))
                            .text_color(chrome_muted)
                            .child(div().flex_1().child("0 B"))
                            .child(div().flex_1().child("25%"))
                            .child(div().flex_1().child("50%"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child("75%")
                                    .child(
                                        div()
                                            .truncate()
                                            .child(format!("100% · {}", self.total_label)),
                                    ),
                            ),
                    )
                    .child(
                        div().h(px(6.0)).w_full().child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let w = f32::from(bounds.size.width);
                                    let h = f32::from(bounds.size.height);
                                    if w <= 2.0 {
                                        return;
                                    }
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(bounds.origin.x, bounds.origin.y + px(h - 1.0)),
                                            size(px(w), px(1.0)),
                                        ),
                                        baseline_col,
                                    ));
                                    for step in 0..=20 {
                                        let ratio = step as f32 / 20.0;
                                        let x = bounds.origin.x
                                            + px((ratio * (w - 1.0)).round());
                                        let (tick_h, col) = if step % 5 == 0 {
                                            (h, major_tick)
                                        } else if step % 2 == 0 {
                                            (4.0, medium_tick)
                                        } else {
                                            (2.5, minor_tick)
                                        };
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(x, bounds.origin.y + px(h - tick_h)),
                                                size(px(1.0), px(tick_h)),
                                            ),
                                            col,
                                        ));
                                    }
                                },
                            )
                            .size_full(),
                        ),
                    ),
            )
            .child(
                GridProgressTrack::new(track_id)
                    .height(px(20.0))
                    .border_color(if self.motion.completion_flash > 0.05 {
                        bar_colors
                            .completion_flash
                            .opacity(0.35 + 0.65 * self.motion.completion_flash)
                    } else if self.motion.split_flash > 0.05 {
                        bar_colors
                            .split_flash
                            .opacity(0.35 + 0.65 * self.motion.split_flash)
                    } else {
                        chrome_border
                    })
                    .children(self.normalized.into_iter().enumerate().map(|(idx, seg)| {
                        let is_seg_hovered = hovered_idx == Some(idx);
                        let hover_handle = hover_state.clone();
                        let inflight_el = div()
                            .h_full()
                            .w(relative(seg.inflight_fill_ratio))
                            .bg(bar_colors.inflight);
                        div()
                            .id((track_id, idx))
                            .relative()
                            .h_full()
                            .w(relative(seg.width_ratio))
                            .when(idx > 0, |el| {
                                el.border_l_1().border_color(if self.motion.split_flash > 0.05 {
                                    bar_colors.split_flash.opacity(self.motion.split_flash)
                                } else {
                                    chrome_bg
                                })
                            })
                            .when(has_hover && !is_seg_hovered, |el| el.opacity(0.55))
                            .when(is_seg_hovered, |el| {
                                el.border_t_1()
                                    .border_b_1()
                                    .border_color(chrome_text.opacity(0.65))
                            })
                            .on_hover(move |hovered, window, cx| {
                                hover_handle.update(cx, |cur, cx| {
                                    let next = if *hovered {
                                        Some(idx)
                                    } else if *cur == Some(idx) {
                                        None
                                    } else {
                                        *cur
                                    };
                                    if *cur != next {
                                        *cur = next;
                                        cx.notify();
                                        window.refresh();
                                    }
                                });
                            })
                            .flex()
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(seg.checkpoint_fill_ratio))
                                    .bg(if seg.completed && is_completed {
                                        success
                                    } else {
                                        bar_colors.checkpoint
                                    }),
                            )
                            .child(if is_active && seg.inflight_fill_ratio > 0.0 {
                                inflight_el
                                    .with_animation(
                                        SharedString::from(format!("insp-seg-inflight-{idx}")),
                                        Animation::new(Duration::from_millis(1400))
                                            .repeat()
                                            .with_easing(pulsating_between(0.72, 1.0)),
                                        |el, delta| el.opacity(delta),
                                    )
                                    .into_any_element()
                            } else {
                                inflight_el.into_any_element()
                            })
                    })),
            )
            .child(
                div()
                    .pt_0p5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .font_family(self.mono)
                    .text_size(TYPE_MICRO)
                    .line_height(px(14.0))
                    .text_color(chrome_muted)
                    .child(if let Some(seg) = hovered_seg {
                        let seg_pct = ((seg.checkpoint_fill_ratio + seg.inflight_fill_ratio) * 100.0)
                            .clamp(0.0, 100.0);
                        let range = match seg.end {
                            Some(end) => format!("{} – {}", format_bytes(seg.start), format_bytes(end)),
                            None => format!("{} – EOF", format_bytes(seg.start)),
                        };
                        let dot_col = if seg.completed && is_completed {
                            success
                        } else {
                            bar_colors.checkpoint
                        };
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(GridStatusDot::new(dot_col).size(7.0).round(false))
                            .child(
                                div()
                                    .text_color(chrome_text)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("SEG #{}", seg.id)),
                            )
                            .child(div().truncate().child(format!("· {range} · {seg_pct:.0}%")))
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        GridStatusDot::new(bar_colors.checkpoint)
                                            .size(7.0)
                                            .round(false),
                                    )
                                    .child("Disk Checkpoint"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        GridStatusDot::new(bar_colors.inflight)
                                            .size(7.0)
                                            .round(false),
                                    )
                                    .child("In-Flight Cursor"),
                            )
                            .into_any_element()
                    })
                    .child(
                        div().flex_shrink_0().text_color(chrome_text).child(format!(
                            "{} ({:.1}%) · +{} in-flight",
                            format_bytes(self.checkpointed_bytes),
                            self.cp_ratio,
                            format_bytes(self.inflight_delta),
                        )),
                    ),
            )
    }
}

pub(crate) fn render_byte_map_ruler(
    track_id: &'static str,
    row: &DownloadRowView,
    segments: &[SegmentProgress],
    motion: RowMotionSample,
    palette: &ThemePalette,
    mono: SharedString,
) -> ByteMapRuler {
    let normalized = normalize_byte_map_segments(segments, row.total_bytes, row.state);
    let total_label = row
        .total_bytes
        .map(format_bytes)
        .unwrap_or_else(|| "STREAM".to_string());
    let cp_ratio = (row.checkpoint_ratio() * 100.0).clamp(0.0, 100.0);
    let inflight_delta = row.bytes_downloaded.saturating_sub(row.checkpointed_bytes);

    ByteMapRuler {
        track_id,
        normalized,
        total_label,
        cp_ratio,
        checkpointed_bytes: row.checkpointed_bytes,
        inflight_delta,
        state: row.state,
        motion,
        palette: *palette,
        mono,
    }
}

fn render_segments_tab(
    row: &DownloadRowView,
    segments: &[SegmentProgress],
    motion: RowMotionSample,
    palette: &ThemePalette,
    mono: SharedString,
) -> AnyElement {
    let chrome_elevated = palette.chrome_elevated.hsla();
    let chrome_border = palette.chrome_border.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let success = palette.success.hsla();
    let accent = palette.accent.hsla();

    let ruler = div()
        .pb_1p5()
        .border_b_1()
        .border_color(chrome_border)
        .child(render_byte_map_ruler(
            "inspector-progress",
            row,
            segments,
            motion,
            palette,
            mono.clone(),
        ));

    let body = if segments.is_empty() {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .font_family(mono)
            .text_size(TYPE_MICRO)
            .text_color(chrome_muted)
            .child("No segment records available for this download")
            .into_any_element()
    } else {
        div()
            .id("inspector-segments-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(segments.iter().map(|seg| {
                        let span = seg.end.map(|e| e.saturating_sub(seg.start)).unwrap_or(0);
                        let cp_pct = if seg.completed {
                            100
                        } else {
                            (seg.checkpointed_cursor.saturating_sub(seg.start) * 100)
                                .checked_div(span)
                                .unwrap_or(0)
                                .min(100)
                        };
                        let (seg_status, seg_color) = if seg.completed {
                            ("DONE", success)
                        } else if seg.cursor > seg.start && row.state == DownloadState::Active {
                            ("RECV", accent)
                        } else {
                            ("WAIT", chrome_muted)
                        };
                        div()
                            .min_w(px(230.0))
                            .flex_1()
                            .px_2p5()
                            .py_1()
                            .bg(chrome_elevated)
                            .border_1()
                            .border_color(chrome_border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .font_family(mono.clone())
                            .text_size(TYPE_HEADER)
                            .line_height(px(15.0))
                            .text_color(chrome_muted)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(chrome_text)
                                            .child(format!("#{:02}", seg.id)),
                                    )
                                    .child(format!(
                                        "[{}..{})",
                                        format_bytes(seg.start),
                                        seg.end
                                            .map(format_bytes)
                                            .unwrap_or_else(|| "∞".to_string())
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_color(chrome_text).child(format!("{cp_pct}%")))
                                    .child(if seg_status == "RECV" {
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(seg_color)
                                            .child(seg_status)
                                            .with_animation(
                                                SharedString::from(format!(
                                                    "insp-seg-recv-{}",
                                                    seg.id
                                                )),
                                                Animation::new(Duration::from_millis(1400))
                                                    .repeat()
                                                    .with_easing(pulsating_between(0.55, 1.0)),
                                                |el, delta| el.opacity(delta),
                                            )
                                            .into_any_element()
                                    } else {
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(seg_color)
                                            .child(seg_status)
                                            .into_any_element()
                                    }),
                            )
                    })),
            )
            .into_any_element()
    };

    div()
        .size_full()
        .pt_1()
        .flex()
        .flex_col()
        .gap_2()
        .overflow_hidden()
        .child(ruler)
        .child(body)
        .into_any_element()
}

fn render_ledger_tab(
    row: &DownloadRowView,
    stats: &InspectorStatsSummary,
    segments_len: usize,
    palette: &ThemePalette,
    mono: SharedString,
) -> AnyElement {
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let dest = row
        .output_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "Pending allocation".to_string());
    let mode_label = if row.supports_ranges {
        "HTTP 206 Partial Content (Multi-Segment)"
    } else {
        "HTTP 200 Single Stream"
    };
    let validators = match (row.etag.as_deref(), row.last_modified.as_deref()) {
        (Some(e), Some(lm)) => format!("ETag {e} · Last-Modified {lm}"),
        (Some(e), None) => format!("ETag {e}"),
        (None, Some(lm)) => format!("Last-Modified {lm}"),
        (None, None) => "None".to_string(),
    };

    let kv_val = |text: String, muted: bool| {
        div()
            .font_family(mono.clone())
            .text_size(TYPE_MICRO)
            .text_color(if muted { chrome_muted } else { chrome_text })
            .truncate()
            .child(text)
    };

    div()
        .id("inspector-ledger-scroll")
        .size_full()
        .pt_1()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .child(
            GridKvRow::new("DOWNLOAD ID", kv_val(row.id.as_str().to_string(), true))
                .label_width(148.0)
                .tone(GridTone::Chrome),
        )
        .child(
            GridKvRow::new("ADDED AT", kv_val(stats.added_label.clone(), false))
                .label_width(148.0)
                .tone(GridTone::Chrome)
                .flush_top(true),
        )
        .child(
            GridKvRow::new(stats.updated_key, kv_val(stats.updated_label.clone(), false))
                .label_width(148.0)
                .tone(GridTone::Chrome)
                .flush_top(true),
        )
        .child(
            GridKvRow::new(
                stats.completion_key,
                kv_val(stats.completion_label.clone(), false),
            )
            .label_width(148.0)
            .tone(GridTone::Chrome)
            .flush_top(true),
        )
        .child(
            GridKvRow::new("DESTINATION", kv_val(dest, false))
                .label_width(148.0)
                .tone(GridTone::Chrome)
                .flush_top(true),
        )
        .child(
            GridKvRow::new("SOURCE URL", kv_val(row.url.clone(), true))
                .label_width(148.0)
                .tone(GridTone::Chrome)
                .flush_top(true),
        )
        .when_some(row.final_url.clone(), |el, final_url| {
            el.child(
                GridKvRow::new("FINAL URL", kv_val(final_url, true))
                    .label_width(148.0)
                    .tone(GridTone::Chrome)
                    .flush_top(true),
            )
        })
        .child(
            GridKvRow::new("TRANSFER MODE", kv_val(mode_label.to_string(), false))
                .label_width(148.0)
                .tone(GridTone::Chrome)
                .flush_top(true),
        )
        .child(
            GridKvRow::new("VALIDATORS", kv_val(validators, true))
                .label_width(148.0)
                .tone(GridTone::Chrome)
                .flush_top(true),
        )
        .child(
            GridKvRow::new(
                "SEGMENTS / SYNC",
                kv_val(
                    format!(
                        "{} segment(s) · {}",
                        segments_len.max(row.segment_count),
                        if row.sync_on_complete {
                            "fsync() on complete"
                        } else {
                            "Standard OS flush"
                        }
                    ),
                    false,
                ),
            )
            .label_width(148.0)
            .tone(GridTone::Chrome)
            .flush_top(true),
        )
        .into_any_element()
}

pub(crate) fn inspector_segments_disclosure_title(segment_count: usize) -> String {
    format!("SEGMENTS ({segment_count})")
}

/// Rounds `peak` up to a clean binary-unit ceiling for the oscilloscope Y-axis.
pub(crate) fn nice_speed_ceiling(peak: u64) -> u64 {
    const STEPS: &[u64] = &[
        1024,
        4 * 1024,
        16 * 1024,
        64 * 1024,
        256 * 1024,
        512 * 1024,
        1024 * 1024,
        2 * 1024 * 1024,
        5 * 1024 * 1024,
        10 * 1024 * 1024,
        25 * 1024 * 1024,
        50 * 1024 * 1024,
        100 * 1024 * 1024,
        250 * 1024 * 1024,
        500 * 1024 * 1024,
        1024 * 1024 * 1024,
    ];
    for &step in STEPS {
        if peak <= step {
            return step;
        }
    }
    peak
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use posthaze_engine::{DownloadId, DownloadRecord, DownloadState};

    use super::{
        InspectorStatsSummary, inspector_segments_disclosure_title, nice_speed_ceiling,
    };
    use crate::view_model::{DownloadRowView, SpeedHistory};

    #[test]
    fn inspector_segments_disclosure_title_formats_count() {
        assert_eq!(inspector_segments_disclosure_title(0), "SEGMENTS (0)");
        assert_eq!(inspector_segments_disclosure_title(8), "SEGMENTS (8)");
    }

    #[test]
    fn nice_speed_ceiling_rounds_to_clean_steps() {
        assert_eq!(nice_speed_ceiling(500), 1024);
        assert_eq!(nice_speed_ceiling(150_000), 256 * 1024);
        assert_eq!(nice_speed_ceiling(12 * 1024 * 1024), 25 * 1024 * 1024);
    }

    #[test]
    fn inspector_stats_summary_derives_completed_duration_and_avg_speed() {
        let record = DownloadRecord {
            id: DownloadId::from("dl-insp-1".to_string()),
            url: "https://example.com/file.iso".to_string(),
            final_url: None,
            output_dir: Some(PathBuf::from("C:/Downloads")),
            output_path: Some(PathBuf::from("C:/Downloads/file.iso")),
            part_path: None,
            state: DownloadState::Completed,
            content_length: Some(10_485_760),
            bytes_downloaded: 10_485_760,
            etag: None,
            last_modified: None,
            supports_ranges: true,
            max_workers: 8,
            sync_on_complete: true,
            headers: Vec::new(),
            error_message: None,
            created_at: 1_700_000_000,
            updated_at: 1_700_000_010,
            category_id: None,
            speed_telemetry: None,
            speed_limit_kib: 0,
        };
        let row = DownloadRowView::from_record(&record, None, 8, None);
        let summary = InspectorStatsSummary::from_row(
            &row,
            None,
            8,
            Instant::now(),
            1_700_000_100,
        );
        assert_eq!(summary.updated_key, "COMPLETED");
        assert_eq!(summary.completion_key, "TIME TO COMPLETE");
        assert_eq!(summary.completion_label, "00:10");
        assert_eq!(summary.elapsed_label, "00:10");
        assert_eq!(summary.avg_speed, "1.0 MiB/s");
        assert_eq!(summary.workers_label, "8 segs");
    }

    #[test]
    fn inspector_stats_summary_uses_live_history_for_active_download() {
        let record = DownloadRecord {
            id: DownloadId::from("dl-insp-2".to_string()),
            url: "https://example.com/file.iso".to_string(),
            final_url: None,
            output_dir: None,
            output_path: None,
            part_path: None,
            state: DownloadState::Active,
            content_length: Some(20_971_520),
            bytes_downloaded: 10_485_760,
            etag: None,
            last_modified: None,
            supports_ranges: true,
            max_workers: 4,
            sync_on_complete: false,
            headers: Vec::new(),
            error_message: None,
            created_at: 1_700_000_000,
            updated_at: 1_700_000_005,
            category_id: None,
            speed_telemetry: None,
            speed_limit_kib: 0,
        };
        let mut row = DownloadRowView::from_record(&record, None, 4, None);
        row.bytes_per_sec = 2 * 1024 * 1024;
        row.eta_secs = Some(5);
        row.active_workers = 4;

        let t0 = Instant::now();
        let mut hist = SpeedHistory::default();
        hist.record(1024 * 1024, DownloadState::Active, t0);
        hist.record(3 * 1024 * 1024, DownloadState::Active, t0 + Duration::from_millis(300));

        let summary = InspectorStatsSummary::from_row(
            &row,
            Some(&hist),
            4,
            t0 + Duration::from_secs(5),
            1_700_000_005,
        );
        assert_eq!(summary.completion_key, "EST. TOTAL / ETA");
        assert_eq!(summary.completion_label, "~00:10 (ETA 00:05)");
        assert_eq!(summary.peak_speed, "3.0 MiB/s");
        assert_eq!(summary.avg_speed, "2.0 MiB/s");
        assert_eq!(summary.workers_label, "4 active · 4 segs");
    }
}
