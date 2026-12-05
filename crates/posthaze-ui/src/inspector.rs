//! Bottom docked Selected Download Inspector with Graduated Interval Byte-Map Ruler.

use std::time::Duration;

use chronophoto_ui::components::actions::GridCellButton;
use chronophoto_ui::components::indicators::{
    AlertBanner, GridBadge, GridProgressTrack, GridStatusDot,
};
use chronophoto_ui::components::navigation::{Accordion, AccordionItem, AccordionMode};
use chronophoto_ui::components::shared::{AlertTone, BadgeTone, CellBorder, GridTone};
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::{TYPE_BODY, TYPE_HEADER, TYPE_MICRO};
use gpui_kit::assets::IconName;
use gpui_kit::component::Theme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use posthaze_engine::{DownloadId, DownloadState, SegmentProgress};

use crate::motion::RowMotionSample;
use crate::view_model::{
    DownloadRowView, format_bytes, normalize_byte_map_segments, progress_bar_colors,
};

pub(crate) struct InspectorCallbacks<F1, F2, F3> {
    pub on_restart_fresh: F1,
    pub on_delete: F2,
    pub on_toggle_collapse: F3,
}

pub(crate) fn render_inspector<F1, F2, F3>(
    selected: Option<&DownloadRowView>,
    segments: &[SegmentProgress],
    collapsed: bool,
    motion: RowMotionSample,
    cx: &App,
    callbacks: InspectorCallbacks<F1, F2, F3>,
) -> AnyElement
where
    F1: Fn(DownloadId, &mut Window, &mut App) + 'static,
    F2: Fn(DownloadId, bool, &mut Window, &mut App) + 'static,
    F3: Fn(&mut Window, &mut App) + 'static,
{
    let palette = cx.chrono().palette;
    let chrome_bg = palette.chrome_bg.hsla();
    let chrome_elevated = palette.chrome_elevated.hsla();
    let chrome_border = palette.chrome_border.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let success = palette.success.hsla();
    let mono = Theme::global(cx).mono_font_family.clone();

    let on_toggle_collapse = callbacks.on_toggle_collapse;

    let header = {
        let mut center = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .overflow_hidden();

        if let Some(row) = selected {
            let cp_ratio = (row.checkpoint_ratio() * 100.0).clamp(0.0, 100.0);
            center = center
                .child(
                    GridBadge::new(row.id.as_str().chars().take(8).collect::<String>())
                        .tone(BadgeTone::Muted),
                )
                .child(
                    div()
                        .text_size(TYPE_BODY)
                        .line_height(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(chrome_text)
                        .truncate()
                        .child(row.filename.clone()),
                );

            if collapsed {
                center = center.child(
                    div()
                        .flex_1()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(chrome_muted)
                        .truncate()
                        .child(format!(
                            "· Checkpoint: {} ({cp_ratio:.1}%)",
                            format_bytes(row.checkpointed_bytes)
                        )),
                );
            } else {
                center = center
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(mono.clone())
                            .text_size(TYPE_MICRO)
                            .text_color(chrome_muted)
                            .truncate()
                            .child(row.final_url.as_deref().unwrap_or(&row.url).to_string()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                GridBadge::new(if row.supports_ranges {
                                    "206 MULTI-SEGMENT"
                                } else {
                                    "200 SINGLE-STREAM"
                                })
                                .tone(BadgeTone::Neutral),
                            )
                            .when(row.sync_on_complete, |el| {
                                el.child(
                                    GridBadge::new("SYNC-ON-COMPLETE").tone(BadgeTone::Neutral),
                                )
                            })
                            .when_some(row.etag.clone(), |el, etag| {
                                el.child(
                                    GridBadge::new(format!("ETag {}", truncate_badge(&etag, 16)))
                                        .tone(BadgeTone::Neutral),
                                )
                            })
                            .when_some(row.last_modified.clone(), |el, lm| {
                                el.child(
                                    GridBadge::new(format!("LM {}", truncate_badge(&lm, 18)))
                                        .tone(BadgeTone::Neutral),
                                )
                            }),
                    );
            }
        } else {
            center = center.child(
                div()
                    .flex_1()
                    .font_family(mono.clone())
                    .text_size(TYPE_MICRO)
                    .text_color(chrome_muted)
                    .truncate()
                    .child("No download selected"),
            );
        }

        let toggle_btn = if collapsed {
            GridCellButton::new("inspector-expand")
                .icon(IconName::PanelBottomOpen)
                .label("Expand")
                .tooltip("Expand Inspector")
                .tone(GridTone::Chrome)
                .border(CellBorder::Start)
                .compact(true)
                .on_click(move |_, window, cx| on_toggle_collapse(window, cx))
        } else {
            GridCellButton::new("inspector-collapse")
                .icon(IconName::PanelBottomClose)
                .label("Collapse")
                .tooltip("Collapse Inspector")
                .tone(GridTone::Chrome)
                .border(CellBorder::Start)
                .compact(true)
                .on_click(move |_, window, cx| on_toggle_collapse(window, cx))
        };

        div()
            .h(px(28.0))
            .w_full()
            .flex_shrink_0()
            .when(!collapsed, |el| el.border_b_1().border_color(chrome_border))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .h_full()
                    .px_3()
                    .bg(chrome_elevated)
                    .border_r_1()
                    .border_color(chrome_border)
                    .flex()
                    .items_center()
                    .font_family(mono.clone())
                    .text_size(TYPE_HEADER)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(chrome_muted)
                    .child("Inspector"),
            )
            .child(center)
            .child(toggle_btn)
    };

    if collapsed {
        return div()
            .size_full()
            .flex()
            .items_center()
            .child(header)
            .into_any_element();
    }

    let Some(row) = selected else {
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
                                "Select a download above to inspect its byte-map progress and segments",
                            ),
                    ),
            )
            .into_any_element();
    };

    let normalized = normalize_byte_map_segments(segments, row.total_bytes, row.state);
    let total_label = row
        .total_bytes
        .map(format_bytes)
        .unwrap_or_else(|| "STREAM".to_string());
    let cp_ratio = (row.checkpoint_ratio() * 100.0).clamp(0.0, 100.0);
    let inflight_delta = row.bytes_downloaded.saturating_sub(row.checkpointed_bytes);

    let id_restart = row.id.clone();
    let id_delete = row.id.clone();

    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(header)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .px_4()
                .py_2p5()
                .flex()
                .flex_col()
                .gap_2()
                .overflow_hidden()
        // Diagnostic & Errata Strip for Failed Downloads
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
                                    (callbacks.on_restart_fresh)(id_restart.clone(), window, cx);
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
        // Signature Move: Graduated Interval Byte-Map Ruler
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pb_2()
                .border_b_1()
                .border_color(chrome_border)
                .child(
                    div()
                        .flex()
                        .items_end()
                        .font_family(mono.clone())
                        .text_size(TYPE_HEADER)
                        .line_height(px(14.0))
                        .text_color(chrome_muted)
                        .child(ruler_quarter_tick("0% (0 B)", false, chrome_border))
                        .child(ruler_quarter_tick(
                            row.total_bytes
                                .map(|t| format!("25% ({})", format_bytes(t / 4)))
                                .unwrap_or_else(|| "25%".to_string()),
                            true,
                            chrome_border,
                        ))
                        .child(ruler_quarter_tick(
                            row.total_bytes
                                .map(|t| format!("50% ({})", format_bytes(t / 2)))
                                .unwrap_or_else(|| "50%".to_string()),
                            true,
                            chrome_border,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .justify_between()
                                .border_l_1()
                                .border_color(chrome_border)
                                .pl_1()
                                .child(
                                    row.total_bytes
                                        .map(|t| format!("75% ({})", format_bytes((t * 3) / 4)))
                                        .unwrap_or_else(|| "75%".to_string()),
                                )
                                .child(format!("100% ({total_label})")),
                        ),
                )
                .child({
                    let bar_colors = progress_bar_colors(row.state, &palette);
                    GridProgressTrack::new("inspector-progress")
                        .height(px(22.0))
                        .border_color(if motion.completion_flash > 0.05 {
                            bar_colors
                                .completion_flash
                                .opacity(0.35 + 0.65 * motion.completion_flash)
                        } else if motion.split_flash > 0.05 {
                            bar_colors
                                .split_flash
                                .opacity(0.35 + 0.65 * motion.split_flash)
                        } else {
                            chrome_border
                        })
                        .children(normalized.into_iter().enumerate().map(|(idx, seg)| {
                            let is_active = row.state == DownloadState::Active;
                            let inflight_el = div()
                                .h_full()
                                .w(relative(seg.inflight_fill_ratio))
                                .bg(bar_colors.inflight);
                            div()
                                .h_full()
                                .w(relative(seg.width_ratio))
                                .when(idx > 0, |el| {
                                    el.border_l_1().border_color(if motion.split_flash > 0.05 {
                                        bar_colors.split_flash.opacity(motion.split_flash)
                                    } else {
                                        chrome_bg
                                    })
                                })
                                .flex()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(seg.checkpoint_fill_ratio))
                                        .bg(if seg.completed && row.state == DownloadState::Completed {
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
                        }))
                })
                .child({
                    let bar_colors = progress_bar_colors(row.state, &palette);
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .font_family(mono.clone())
                        .text_size(TYPE_HEADER)
                        .line_height(px(14.0))
                        .text_color(chrome_muted)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_4()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            GridStatusDot::new(bar_colors.checkpoint)
                                                .size(9.0)
                                                .round(false),
                                        )
                                        .child("Disk Checkpoint (Writer-Ack)"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            GridStatusDot::new(bar_colors.inflight)
                                                .size(9.0)
                                                .round(false),
                                        )
                                        .child("In-Flight Network Cursor"),
                                ),
                        )
                        .child(
                            div().text_color(chrome_text).child(format!(
                                "Checkpoint: {} ({cp_ratio:.1}%) · In-Flight: +{}",
                                format_bytes(row.checkpointed_bytes),
                                format_bytes(inflight_delta),
                            )),
                        )
                }),
        )
        // Compact Tabular Segment Grid (collapsible secondary disclosure)
        .child(
            div()
                .id("inspector-segments-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    Accordion::new(SharedString::from(format!(
                        "inspector-segments-acc-{}",
                        row.id.as_str()
                    )))
                    .mode(AccordionMode::Single)
                    .heading_level(4)
                    .item(AccordionItem::new(
                        "segments",
                        inspector_segments_disclosure_title(segments.len()),
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .children(segments.iter().map(|seg| {
                                let span = seg
                                    .end
                                    .map(|e| e.saturating_sub(seg.start))
                                    .unwrap_or(0);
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
                                } else if seg.cursor > seg.start
                                    && row.state == DownloadState::Active
                                {
                                    ("RECV", chrome_text)
                                } else {
                                    ("WAIT", chrome_muted)
                                };
                                div()
                                    .min_w(px(240.0))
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
                                            .child(
                                                div()
                                                    .text_color(chrome_text)
                                                    .child(format!("{cp_pct}%")),
                                            )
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
                                                        Animation::new(Duration::from_millis(
                                                            1400,
                                                        ))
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
                    )),
                ),
        ))
        .into_any_element()
}

pub(crate) fn inspector_segments_disclosure_title(segment_count: usize) -> String {
    format!("SEGMENT BREAKDOWN ({segment_count})")
}

fn ruler_quarter_tick(
    label: impl Into<SharedString>,
    left_tick: bool,
    border_col: Hsla,
) -> impl IntoElement {
    div()
        .flex_1()
        .when(left_tick, |el| el.border_l_1().border_color(border_col))
        .pl_1()
        .child(label.into())
}

fn truncate_badge(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::inspector_segments_disclosure_title;

    #[test]
    fn inspector_segments_disclosure_title_formats_count() {
        assert_eq!(
            inspector_segments_disclosure_title(0),
            "SEGMENT BREAKDOWN (0)"
        );
        assert_eq!(
            inspector_segments_disclosure_title(8),
            "SEGMENT BREAKDOWN (8)"
        );
    }
}
