//! Top toolbar and Download queue table/row views for [PosthazeApp].

use std::sync::Arc;
use std::time::{Duration, Instant};

use chronophoto_ui::components::actions::{GridBoxedButton, GridCellButton};
use chronophoto_ui::components::forms::{Checkbox, CheckboxState, GridInputBox};
use chronophoto_ui::components::indicators::{GridBadge, GridProgressTrack};
use chronophoto_ui::components::layout::EmptyState;
use chronophoto_ui::components::menus::ChronoContextMenuExt as _;
use chronophoto_ui::components::navigation::{
    GridCheckOptionRow, GridDropdownSurface, ScrollArea, Scrollbar, ScrollbarMode,
};
use chronophoto_ui::components::shared::{BadgeTone, CellBorder, ControlSized as _, GridTone};
use chronophoto_ui::palette::{ThemeBackdrop, ThemePalette};
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::{TYPE_BODY, TYPE_HEADER, TYPE_MICRO, TYPE_ROW_PRIMARY};
use gpui_kit::assets::IconName;
use gpui_kit::base::{Transition, transition};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, InteractiveElementExt as _, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use posthaze_engine::{DownloadCategory, DownloadId, DownloadState};

use crate::PosthazeApp;
use crate::context_menu::build_row_popup_menu;
use crate::motion::RowMotionSample;
use crate::view_model::{
    COLLAPSED_INSPECTOR_HEIGHT, DownloadRowView, FilterTab, LayoutProfile,
    SelectionToolbar, SortColumn, SortDirection, format_bytes, format_eta,
    format_speed, progress_bar_colors, state_icon,
};

const COL_SELECT: f32 = 36.0;
const COL_SIZE: f32 = 88.0;
const COL_STATE: f32 = 104.0;
const COL_SPEED: f32 = 90.0;
const COL_ETA: f32 = 76.0;
const ACTION_ICON_CELL_W: f32 = 31.0;
const ACTION_RESTART_CELL_W: f32 = 88.0;
const MIN_ACTIONS_COL_W: f32 = 62.0;

pub(crate) fn visible_actions_col_width(
    all_rows: &[DownloadRowView],
    visible_indices: &[usize],
) -> f32 {
    visible_indices
        .iter()
        .filter_map(|&idx| all_rows.get(idx))
        .map(|row| match row.state {
            DownloadState::Active | DownloadState::Queued | DownloadState::Probing => {
                ACTION_ICON_CELL_W * 3.0
            }
            DownloadState::Paused | DownloadState::Failed if row.is_resource_changed => {
                ACTION_RESTART_CELL_W + ACTION_ICON_CELL_W
            }
            DownloadState::Paused | DownloadState::Failed | DownloadState::Completed => {
                ACTION_ICON_CELL_W * 2.0
            }
            DownloadState::Cancelled => ACTION_ICON_CELL_W,
        })
        .fold(MIN_ACTIONS_COL_W, f32::max)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CategoryFilterOption {
    pub id: Option<String>,
    pub label: String,
    pub count: usize,
    pub selected: bool,
}

pub(crate) fn build_category_filter_options(
    all_rows: &[DownloadRowView],
    categories: &[DownloadCategory],
    url_precedence: bool,
    active_filter: Option<&str>,
) -> Vec<CategoryFilterOption> {
    let mut counts = vec![0usize; categories.len()];
    for row in all_rows {
        if let Some(eff_id) = row.effective_category_id(categories, url_precedence)
            && let Some(pos) = categories.iter().position(|c| c.id == eff_id)
        {
            counts[pos] += 1;
        }
    }

    let mut options = Vec::with_capacity(categories.len() + 1);
    options.push(CategoryFilterOption {
        id: None,
        label: "All categories".to_string(),
        count: all_rows.len(),
        selected: active_filter.is_none(),
    });
    for (idx, cat) in categories.iter().enumerate() {
        options.push(CategoryFilterOption {
            id: Some(cat.id.clone()),
            label: cat.name.clone(),
            count: counts[idx],
            selected: active_filter == Some(cat.id.as_str()),
        });
    }
    options
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EmptyTableStateSpec {
    pub id: &'static str,
    pub heading: &'static str,
    pub description: &'static str,
    pub icon: IconName,
    pub action_id: &'static str,
    pub action_label: &'static str,
    pub action_icon: IconName,
}

pub(crate) fn empty_table_state_spec(is_empty_queue: bool) -> EmptyTableStateSpec {
    if is_empty_queue {
        EmptyTableStateSpec {
            id: "downloads-empty-queue",
            heading: "No downloads in queue",
            description: "Add a URL (Ctrl+N), paste from clipboard (Ctrl+V), or drop a link here",
            icon: IconName::Download,
            action_id: "empty-add-url",
            action_label: "Add URL",
            action_icon: IconName::Plus,
        }
    } else {
        EmptyTableStateSpec {
            id: "downloads-empty-filtered",
            heading: "No matching downloads",
            description: "Clear your search or switch filters in the sidebar",
            icon: IconName::Folder,
            action_id: "empty-show-all",
            action_label: "Show all downloads",
            action_icon: IconName::Folder,
        }
    }
}

fn table_header_fill(palette: &ThemePalette) -> Hsla {
    if palette.backdrop == ThemeBackdrop::Mica {
        palette.chrome_elevated.hsla()
    } else {
        palette.surface_header_bg.hsla()
    }
}

impl PosthazeApp {
    pub(crate) fn render_toolbar(
        &self,
        profile: LayoutProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = cx.chrono().palette;
        let chrome_border = palette.chrome_border.hsla();
        let chrome_text = palette.chrome_text.hsla();
        let chrome_muted = palette.chrome_muted.hsla();
        let chrome_hover = palette.chrome_hover.hsla();
        let accent = palette.accent.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let selection = self.queue.selection_toolbar();
        let has_query = !self.search_input.read(cx).value().is_empty();
        let search_focused = self.search_input.read(cx).focus_handle(cx).is_focused(window);
        let active_cat_label = self
            .category_filter
            .as_deref()
            .and_then(|id| self.queue.categories.iter().find(|c| c.id == id))
            .map(|c| c.name.clone());
        let has_cat_filter = active_cat_label.is_some();
        let cat_button_label = active_cat_label.unwrap_or_else(|| "All categories".to_string());
        let search_expanded = search_focused || has_query;
        let expanded_search_w = if profile.compact_toolbar { 160.0 } else { 220.0 };
        let collapsed_search_w = 38.0_f32;
        let target_search_w = if search_expanded {
            expanded_search_w
        } else {
            collapsed_search_w
        };
        let search_w = transition(
            "toolbar-search-width",
            target_search_w,
            Transition::new(Duration::from_millis(160)),
            window,
            cx,
        );

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            // Left-aligned icon-only tools (persistent across selected and unselected states)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(self.render_left_toolbar_tools(selection.as_ref(), cx)),
            )
            // Right-aligned search filter + category dropdown
            .child(
                div()
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id("toolbar-search-cell")
                            .relative()
                            .w(px(search_w))
                            .h_full()
                            .when(search_expanded, |el| el.px_3().gap_2())
                            .when(!search_expanded, |el| el.justify_center())
                            .border_l_1()
                            .border_color(chrome_border)
                            .bg(if search_expanded {
                                chrome_hover.opacity(0.65)
                            } else {
                                Hsla::transparent_black()
                            })
                            .hover(move |s| s.bg(chrome_hover.opacity(0.5)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .tooltip(|window, cx| {
                                Tooltip::new("Filter downloads (Ctrl+F)").build(window, cx)
                            })
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.search_input.update(cx, |state, cx| {
                                    state.focus(window, cx);
                                });
                                cx.notify();
                            }))
                            .child(
                                Icon::new(IconName::Search)
                                    .size(px(14.0))
                                    .text_color(if search_focused {
                                        accent
                                    } else if has_query {
                                        chrome_text
                                    } else {
                                        chrome_muted
                                    }),
                            )
                            .when(search_expanded || search_w > collapsed_search_w + 12.0, |el| {
                                el.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .child(
                                            GridInputBox::new(&self.search_input)
                                                .framed(false)
                                                .text_size(TYPE_MICRO)
                                                .line_height(px(16.0)),
                                        ),
                                )
                            })
                            .when(search_focused, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .bottom_0()
                                        .left_0()
                                        .right_0()
                                        .h(px(2.0))
                                        .bg(accent),
                                )
                            }),
                    )
                    .when(has_query, |el| {
                        el.child(self.toolbar_cell_button(
                            "search-clear",
                            IconName::X,
                            None,
                            "Clear Filter",
                            Hsla::transparent_black(),
                            CellBorder::Start,
                            cx.listener(|app, _, window, cx| {
                                app.search_input.update(cx, |state, cx| {
                                    state.set_value("", window, cx);
                                });
                                app.focus_handle.focus(window, cx);
                                cx.notify();
                            }),
                        ))
                    })
                    .child(
                        div()
                            .id("table-category-filter")
                            .h_full()
                            .px_3()
                            .border_l_1()
                            .border_color(chrome_border)
                            .bg(if self.category_filter_dropdown_open || has_cat_filter {
                                chrome_hover
                            } else {
                                Hsla::transparent_black()
                            })
                            .hover(move |s| s.bg(chrome_hover))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .font_family(mono)
                            .text_size(TYPE_MICRO)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(chrome_text)
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.category_filter_dropdown_open =
                                    !app.category_filter_dropdown_open;
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Folder).size(px(14.0)).text_color(chrome_text))
                            .child(cat_button_label)
                            .child(
                                Icon::new(if self.category_filter_dropdown_open {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .size(px(12.0))
                                .text_color(chrome_muted),
                            ),
                    )
                    .when(has_cat_filter, |el| {
                        el.child(
                            GridCellButton::new("category-filter-clear")
                                .h_full()
                                .icon(IconName::X)
                                .tooltip("Reset category filter")
                                .tone(GridTone::Chrome)
                                .rest_bg(Hsla::transparent_black())
                                .rest_fg(chrome_text)
                                .border(CellBorder::Start)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.category_filter = None;
                                    app.category_filter_dropdown_open = false;
                                    cx.notify();
                                })),
                        )
                    }),
            )
    }

    /// Persistent left-aligned icon-only toolbar tools; selection-scoped actions disable when inapplicable.
    fn render_left_toolbar_tools(
        &self,
        selection: Option<&SelectionToolbar>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
        let chrome_text = cx.chrono().palette.chrome_text.hsla();
        let tool_btn = |id: &'static str,
                        icon: IconName,
                        tip: &'static str,
                        tone: GridTone,
                        disabled: bool,
                        on_click: ClickHandler| {
            GridCellButton::new(id)
                .icon(icon)
                .tooltip(tip)
                .tone(tone)
                .disabled(disabled)
                .when(tone == GridTone::Chrome && !disabled, |b| {
                    b.rest_bg(Hsla::transparent_black()).rest_fg(chrome_text)
                })
                .border(CellBorder::End)
                .on_click(move |ev, window, cx| on_click(ev, window, cx))
        };

        let has_selection = selection.is_some();
        let pause_ids = selection.map(|s| s.pause_ids.clone()).unwrap_or_default();
        let resume_ids = selection.map(|s| s.resume_ids.clone()).unwrap_or_default();
        let restart_ids = selection.map(|s| s.restart_ids.clone()).unwrap_or_default();
        let cancel_ids = selection.map(|s| s.cancel_ids.clone()).unwrap_or_default();
        let single = selection.and_then(|s| s.single.as_ref());
        let completed_path = single
            .filter(|r| r.state == DownloadState::Completed)
            .and_then(|r| r.output_path.clone());
        let single_url = single.map(|r| r.url.clone());

        div()
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(tool_btn(
                "add-url-btn",
                IconName::Plus,
                "Add URL (Ctrl+L)",
                GridTone::Chrome,
                false,
                Box::new(cx.listener(|app, _, _, cx| {
                    app.open_add_url_window(cx);
                })),
            ))
            .child(tool_btn(
                "sel-resume",
                IconName::Play,
                "Resume Selected",
                GridTone::Chrome,
                resume_ids.is_empty(),
                Box::new(cx.listener(move |app, _, _, cx| {
                    for id in &resume_ids {
                        app.resume_download(id.clone(), cx);
                    }
                })),
            ))
            .child(tool_btn(
                "sel-pause",
                IconName::Pause,
                "Pause Selected",
                GridTone::Chrome,
                pause_ids.is_empty(),
                Box::new(cx.listener(move |app, _, _, cx| {
                    for id in &pause_ids {
                        app.pause_download(id.clone(), cx);
                    }
                })),
            ))
            .child(tool_btn(
                "sel-restart",
                IconName::RotateCcw,
                "Restart Fresh",
                GridTone::Chrome,
                restart_ids.is_empty(),
                Box::new(cx.listener(move |app, _, _, cx| {
                    for id in &restart_ids {
                        app.restart_fresh_download(id.clone(), cx);
                    }
                })),
            ))
            .child(tool_btn(
                "sel-cancel",
                IconName::X,
                "Cancel Selected",
                GridTone::Chrome,
                cancel_ids.is_empty(),
                Box::new(cx.listener(move |app, _, _, cx| {
                    for id in &cancel_ids {
                        app.cancel_download(id.clone(), cx);
                    }
                })),
            ))
            .child({
                let open_path = completed_path.clone();
                let disabled = open_path.is_none();
                tool_btn(
                    "sel-open-file",
                    IconName::File,
                    "Open File",
                    GridTone::Chrome,
                    disabled,
                    Box::new(cx.listener(move |app, _, _, cx| {
                        if open_path.is_some() {
                            app.open_downloaded_file(open_path.clone(), cx);
                        }
                    })),
                )
            })
            .child({
                let folder_path = completed_path;
                let disabled = folder_path.is_none();
                tool_btn(
                    "sel-open-dir",
                    IconName::FolderOpen,
                    "Open Folder",
                    GridTone::Chrome,
                    disabled,
                    Box::new(cx.listener(move |app, _, _, cx| {
                        if folder_path.is_some() {
                            app.open_download_folder(folder_path.clone(), cx);
                        }
                    })),
                )
            })
            .child({
                let disabled = single_url.is_none();
                tool_btn(
                    "sel-copy-url",
                    IconName::Copy,
                    "Copy URL",
                    GridTone::Chrome,
                    disabled,
                    Box::new(move |_, _, cx| {
                        if let Some(url) = &single_url {
                            cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                        }
                    }),
                )
            })
            .child(tool_btn(
                "clear-completed",
                IconName::Eraser,
                "Clear Completed",
                GridTone::Chrome,
                false,
                Box::new(cx.listener(|app, _, _, cx| {
                    app.request_clear_completed(cx);
                })),
            ))
            .child(tool_btn(
                "sel-delete",
                IconName::Trash,
                "Remove / Recycle Selected (Shift+Click or Shift+Del: Permanent)",
                if has_selection {
                    GridTone::Danger
                } else {
                    GridTone::Chrome
                },
                !has_selection,
                Box::new(cx.listener(|app, ev: &ClickEvent, _, cx| {
                    app.request_delete_selected_with_mode(ev.modifiers().shift, cx);
                })),
            ))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn toolbar_cell_button(
        &self,
        id: impl Into<ElementId>,
        icon: IconName,
        label: Option<&'static str>,
        tooltip_text: &'static str,
        rest_bg: Hsla,
        border: CellBorder,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        GridCellButton::new(id)
            .icon(icon)
            .maybe_label(label)
            .tooltip(tooltip_text)
            .tone(GridTone::Surface)
            .rest_bg(rest_bg)
            .border(border)
            .on_click(on_click)
            .into_any_element()
    }

    fn row_action_cell(
        &self,
        id: SharedString,
        icon: IconName,
        label: Option<&'static str>,
        tooltip_text: &'static str,
        border: CellBorder,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        GridCellButton::new(id)
            .icon(icon)
            .maybe_label(label)
            .tooltip(tooltip_text)
            .tone(GridTone::SurfaceSubtle)
            .border(border)
            .compact(true)
            .on_click(on_click)
            .into_any_element()
    }

    pub(crate) fn render_table(
        &self,
        visible_ids: Arc<Vec<DownloadId>>,
        is_empty_queue: bool,
        profile: LayoutProfile,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = cx.chrono().palette;
        let surface_header_bg = table_header_fill(&palette);
        let surface_border = palette.surface_border.hsla();
        let surface_muted = palette.surface_muted.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let row_count = self.queue.visible_indices().len();
        if row_count == 0 {
            let spec = empty_table_state_spec(is_empty_queue);
            let action = if is_empty_queue {
                GridBoxedButton::new(spec.action_id)
                    .lg()
                    .icon(spec.action_icon)
                    .label(spec.action_label)
                    .tone(GridTone::Surface)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.open_add_url_window(cx);
                    }))
            } else {
                GridBoxedButton::new(spec.action_id)
                    .lg()
                    .icon(spec.action_icon)
                    .label(spec.action_label)
                    .tone(GridTone::Surface)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.filter = FilterTab::All;
                        app.category_filter = None;
                        app.category_filter_dropdown_open = false;
                        app.search_input.update(cx, |state, cx| {
                            state.set_value("", window, cx);
                        });
                        cx.notify();
                    }))
            };
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .child(
                    EmptyState::new(spec.id, spec.heading)
                        .icon(spec.icon)
                        .description(spec.description)
                        .action(action)
                        .max_w(px(480.0)),
                )
                .into_any_element();
        }

        let entity = cx.entity().clone();
        let scroll_handle = self.table_scroll_handle.clone();
        let has_overflow = {
            let inner = scroll_handle.0.borrow();
            inner.base_handle.max_offset().y > px(0.5)
        };
        let right_gutter = if has_overflow { px(14.0) } else { px(0.0) };
        let actions_col_w = visible_actions_col_width(
            self.queue.all_rows(),
            self.queue.visible_indices(),
        );
        let scrubber = render_table_scrubber(
            self.queue.all_rows(),
            self.queue.visible_indices(),
            self.queue.selected_id.as_ref(),
            self.queue.settings.ui_show_scrollbar_minimap,
            has_overflow,
            &scroll_handle,
            &palette,
        );

        let selected_visible_count = visible_ids
            .iter()
            .filter(|id| self.queue.is_selected(id))
            .count();
        let header_check_state = if selected_visible_count == 0 {
            CheckboxState::Unchecked
        } else if selected_visible_count >= visible_ids.len() {
            CheckboxState::Checked
        } else {
            CheckboxState::Indeterminate
        };
        let visible_ids_for_hdr = visible_ids.clone();
        let entity_for_hdr_check = entity.clone();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            // Table Header (shared column constants with render_row)
            .child(
                div()
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .pr(right_gutter)
                    .bg(surface_header_bg)
                    .border_b_1()
                    .border_color(surface_border)
                    .font_family(mono)
                    .text_size(TYPE_HEADER)
                    .line_height(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(surface_muted)
                    .child(
                        div()
                            .w(px(COL_SELECT))
                            .flex_shrink_0()
                            .h_full()
                            .border_r_1()
                            .border_color(surface_border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Checkbox::new("tbl-select-all")
                                    .state(header_check_state)
                                    .accessibility_label("Select all visible downloads")
                                    .on_change(move |next, _, cx| {
                                        entity_for_hdr_check.update(cx, |app, cx| {
                                            if next == CheckboxState::Checked {
                                                app.queue.select_all(&visible_ids_for_hdr);
                                            } else {
                                                app.queue.clear_selection();
                                            }
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .child(self.header_cell("Name", None, SortColumn::Filename, false, cx))
                    .child(self.header_cell("Size", Some(COL_SIZE), SortColumn::Size, false, cx))
                    .child(self.header_cell("Status", Some(COL_STATE), SortColumn::State, true, cx))
                    .child(self.header_cell(
                        "Progress",
                        Some(profile.progress_col_width),
                        SortColumn::Progress,
                        false,
                        cx,
                    ))
                    .when(profile.show_speed, |el| {
                        el.child(self.header_cell("Speed", Some(COL_SPEED), SortColumn::Speed, false, cx))
                    })
                    .when(profile.show_eta, |el| {
                        el.child(
                            div()
                                .w(px(COL_ETA))
                                .flex_shrink_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .px_2()
                                .border_r_1()
                                .border_color(surface_border)
                                .child("Time Left"),
                        )
                    })
                    .child(
                        div()
                            .w(px(actions_col_w))
                            .flex_shrink_0()
                            .h_full()
                            .pr_2()
                            .flex()
                            .items_center()
                            .justify_end()
                            .child("Actions"),
                    ),
            )
            // Virtualized Scrollable Rows + Calibrated Telemetry Scrubber
            .child(
                div()
                    .relative()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(
                        uniform_list("downloads-table-scroll", row_count, move |range, _window, cx| {
                            entity.update(cx, |app, cx| {
                                range
                                    .filter_map(|idx| {
                                        let row = app.queue.visible_row(idx)?;
                                        Some(
                                            app.render_row(
                                                row,
                                                visible_ids.clone(),
                                                profile,
                                                actions_col_w,
                                                right_gutter,
                                                cx,
                                            )
                                            .into_any_element(),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                        })
                        .size_full()
                        .track_scroll(&scroll_handle),
                    )
                    .child(scrubber),
            )
            .into_any_element()
    }

    fn header_cell(
        &self,
        title: &'static str,
        width: Option<f32>,
        col: SortColumn,
        centered: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = cx.chrono().palette;
        let surface_border = palette.surface_border.hsla();
        let surface_text = palette.surface_text.hsla();
        let accent = palette.accent.hsla();
        let is_sorted = self.sort_col == col;

        let sort_icon = is_sorted.then_some(match self.sort_dir {
            SortDirection::Ascending => IconName::ChevronUp,
            SortDirection::Descending => IconName::ChevronDown,
        });
        let base = div()
            .id(SharedString::from(format!("hdr-{title}")))
            .relative()
            .h_full()
            .flex()
            .items_center()
            .when(centered, |el| el.justify_center())
            .gap_1()
            .px_2()
            .border_r_1()
            .border_color(surface_border)
            .when(is_sorted, |el| el.text_color(surface_text))
            .cursor_pointer()
            .hover(move |s| s.text_color(surface_text))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.toggle_sort(col, cx);
            }))
            .when(is_sorted, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.0))
                        .bg(accent),
                )
            })
            .child(title)
            .when_some(sort_icon, |el, icon| {
                el.child(Icon::new(icon).size(px(13.0)).text_color(accent))
            });
        match width {
            Some(w) => base.w(px(w)).flex_shrink_0().into_any_element(),
            None => base.flex_1().min_w(px(140.0)).pr_3().into_any_element(),
        }
    }

    fn render_row(
        &self,
        row: &DownloadRowView,
        visible_ids: Arc<Vec<DownloadId>>,
        profile: LayoutProfile,
        actions_col_w: f32,
        right_gutter: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = cx.chrono().palette;
        let surface_selected = palette.surface_selected.hsla();
        let surface_hover = palette.surface_hover.hsla();
        let surface_border = palette.surface_border.hsla();
        let surface_text = palette.surface_text.hsla();
        let surface_muted = palette.surface_muted.hsla();
        let accent = palette.accent.hsla();
        let info = palette.info.hsla();
        let success = palette.success.hsla();
        let warning = palette.warning.hsla();
        let danger = palette.danger.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let is_selected = self.queue.is_selected(&row.id);
        let (icon_name, label) = state_icon(row.state);
        let state_color = match row.state {
            DownloadState::Active => accent,
            DownloadState::Probing => warning,
            DownloadState::Queued => info,
            DownloadState::Completed => success,
            DownloadState::Failed => danger,
            DownloadState::Paused | DownloadState::Cancelled => surface_muted,
        };
        let bar_colors = progress_bar_colors(row.state, &palette);

        let motion_sample: RowMotionSample =
            self.motion.sample(&row.id, row.total_bytes, Instant::now());
        let cp_pct = (motion_sample
            .checkpoint_ratio
            .unwrap_or_else(|| row.checkpoint_ratio())
            * 100.0)
            .clamp(0.0, 100.0);
        let total_pct = (motion_sample
            .downloaded_ratio
            .unwrap_or_else(|| row.total_ratio())
            * 100.0)
            .clamp(0.0, 100.0);
        let inflight_pct = (total_pct - cp_pct).max(0.0);

        let id_select = row.id.clone();
        let id_dbl = row.id.clone();
        let id_pause = row.id.clone();
        let id_resume = row.id.clone();
        let id_cancel = row.id.clone();
        let id_delete = row.id.clone();
        let filename_del = row.filename.clone();
        let output_path = row.output_path.clone();
        let row_state = row.state;
        let row_for_menu = row.clone();
        let entity_for_menu = cx.entity().clone();

        let failed_tooltip = (row.state == DownloadState::Failed)
            .then(|| row.error_message.clone())
            .flatten();

        let row_height = self.queue.settings.ui_table_density.row_height_px();

        div()
            .id(SharedString::from(format!("row-{}", row.id.as_str())))
            .w_full()
            .h(px(row_height))
            .flex()
            .items_center()
            .pr(right_gutter)
            .border_b_1()
            .border_color(surface_border)
            .bg(if is_selected {
                surface_selected
            } else {
                Hsla::transparent_black()
            })
            .hover(move |s| s.bg(surface_hover))
            .cursor_pointer()
            .when(row_state == DownloadState::Completed, |el| {
                let id_drag = row.id.clone();
                el.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, ev: &MouseDownEvent, _, _| {
                        let paths = app.collect_drag_paths(&id_drag);
                        if paths.is_empty() {
                            app.pending_file_drag = None;
                        } else {
                            app.pending_file_drag = Some(crate::PendingFileDrag {
                                start_pos: ev.position,
                                paths,
                            });
                        }
                    }),
                )
            })
            .on_click(cx.listener(move |app, ev: &ClickEvent, window, cx| {
                app.focus_handle.focus(window, cx);
                let mods = ev.modifiers();
                let ctrl = mods.control || mods.platform;
                let shift = mods.shift;
                let is_double_click = ev.click_count() >= 2;
                let mut deselected = false;
                if shift {
                    app.queue
                        .select_range(&visible_ids, id_select.clone(), ctrl);
                } else if ctrl {
                    app.queue.toggle_select(id_select.clone());
                } else if is_double_click {
                    app.queue.select_single(id_select.clone());
                } else {
                    let selected = app.queue.selected_list();
                    if selected.len() == 1 && selected[0] == id_select {
                        app.queue.clear_selection();
                        deselected = true;
                    } else {
                        app.queue.select_single(id_select.clone());
                    }
                }
                if let Some(lead) = app.queue.selected_id.clone() {
                    app.load_segments_for(lead, cx);
                } else {
                    app.collapse_inspector_if_open(cx);
                }
                if !deselected
                    && !ctrl
                    && !shift
                    && app.queue.settings.ui_click_row_opens_inspector
                    && app.inspector_collapsed
                {
                    app.inspector_collapsed = false;
                    app.motion
                        .animate_inspector(COLLAPSED_INSPECTOR_HEIGHT, app.inspector_height);
                    app.ensure_motion_loop(cx);
                }
                cx.notify();
            }))
            .on_double_click(cx.listener(move |app, _, _, cx| {
                app.open_progress_window(id_dbl.clone(), cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let id_ctx = row.id.clone();
                    move |app, _ev: &MouseDownEvent, window, cx| {
                        app.focus_handle.focus(window, cx);
                        if !app.queue.is_selected(&id_ctx) {
                            app.queue.select_single(id_ctx.clone());
                            app.load_segments_for(id_ctx.clone(), cx);
                        }
                        cx.notify();
                    }
                }),
            )
            .chrono_context_menu(move |menu, window, cx| {
                let entity = entity_for_menu.clone();
                build_row_popup_menu(menu, &row_for_menu, window, cx, move |id, action, window, cx| {
                    entity.update(cx, |app, cx| {
                        app.execute_context_menu_action(id, action, window, cx);
                    });
                })
            })
            // Select checkbox
            .child({
                let id_chk = row.id.clone();
                let entity_chk = cx.entity().clone();
                div()
                    .id(SharedString::from(format!("sel-{}", row.id.as_str())))
                    .w(px(COL_SELECT))
                    .flex_shrink_0()
                    .h_full()
                    .border_r_1()
                    .border_color(surface_border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        Checkbox::new(SharedString::from(format!("chk-{}", row.id.as_str())))
                            .checked(is_selected)
                            .accessibility_label(format!("Select {}", row.filename))
                            .on_change(move |_, _, cx| {
                                entity_chk.update(cx, |app, cx| {
                                    app.queue.toggle_select(id_chk.clone());
                                    cx.notify();
                                });
                            }),
                    )
            })
            // Name
            .child({
                let full_name = row.filename.clone();
                div()
                    .id(SharedString::from(format!("name-{}", row.id.as_str())))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pl_2()
                    .pr_3()
                    .border_r_1()
                    .border_color(surface_border)
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .tooltip(move |window, cx| Tooltip::new(full_name.clone()).build(window, cx))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(TYPE_ROW_PRIMARY)
                            .line_height(px(18.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(surface_text)
                            .truncate()
                            .child(row.filename.clone()),
                    )
            })
            // Size
            .child(
                div()
                    .w(px(COL_SIZE))
                    .flex_shrink_0()
                    .h_full()
                    .px_2()
                    .border_r_1()
                    .border_color(surface_border)
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .font_family(mono.clone())
                    .text_size(TYPE_BODY)
                    .line_height(px(16.0))
                    .text_color(surface_muted)
                    .child(
                        row.total_bytes
                            .map(format_bytes)
                            .unwrap_or_else(|| "—".to_string()),
                    ),
            )
            // Status (centered)
            .child(
                div()
                    .id(SharedString::from(format!("state-{}", row.id.as_str())))
                    .w(px(COL_STATE))
                    .flex_shrink_0()
                    .h_full()
                    .px_2()
                    .border_r_1()
                    .border_color(surface_border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .gap_1p5()
                    .font_family(mono.clone())
                    .text_size(TYPE_MICRO)
                    .line_height(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(state_color)
                    .when_some(failed_tooltip, |el, msg| {
                        el.tooltip(move |window, cx| Tooltip::new(msg.clone()).build(window, cx))
                    })
                    .child(Icon::new(icon_name).size(px(14.0)).text_color(state_color))
                    .child(if let Some(rank) = row.fifo_rank {
                        GridBadge::new(if rank == 1 {
                            "#1 Next".to_string()
                        } else {
                            format!("#{rank}")
                        })
                        .tone(BadgeTone::Neutral)
                        .into_any_element()
                    } else {
                        div().child(label).into_any_element()
                    }),
            )
            // Dual-tone progress bar + byte/percent readout
            .child(
                div()
                    .w(px(profile.progress_col_width))
                    .flex_shrink_0()
                    .h_full()
                    .px_2p5()
                    .border_r_1()
                    .border_color(surface_border)
                    .flex()
                    .flex_col()
                    .justify_center()
                    .overflow_hidden()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .font_family(mono.clone())
                            .text_size(TYPE_MICRO)
                            .line_height(px(13.0))
                            .child(
                                div()
                                    .text_color(surface_muted)
                                    .child(match row.total_bytes {
                                        Some(total) => format!(
                                            "{} / {}",
                                            format_bytes(row.bytes_downloaded),
                                            format_bytes(total)
                                        ),
                                        None => format!("{} / Stream", format_bytes(row.bytes_downloaded)),
                                    }),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(surface_text)
                                    .child(if row.total_bytes.is_some() {
                                        format!("{total_pct:.1}%")
                                    } else {
                                        "Stream".to_string()
                                    }),
                            ),
                    )
                    .child({
                        let track = GridProgressTrack::new(SharedString::from(format!(
                            "row-progress-{}",
                            row.id
                        )))
                        .height(px(6.0));
                        let track = if motion_sample.completion_flash > 0.05 {
                            track.border_color(
                                bar_colors
                                    .completion_flash
                                    .opacity(motion_sample.completion_flash),
                            )
                        } else if motion_sample.split_flash > 0.05 {
                            track.border_color(
                                bar_colors.split_flash.opacity(motion_sample.split_flash),
                            )
                        } else {
                            track
                        };
                        track
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(cp_pct / 100.0))
                                    .bg(bar_colors.checkpoint),
                            )
                            .child({
                                let inflight_bar = div()
                                    .h_full()
                                    .w(relative(inflight_pct / 100.0))
                                    .bg(bar_colors.inflight);
                                if row.state == DownloadState::Active && inflight_pct > 0.0 {
                                    inflight_bar
                                        .with_animation(
                                            SharedString::from(format!(
                                                "row-inflight-pulse-{}",
                                                row.id.as_str()
                                            )),
                                            Animation::new(Duration::from_millis(1400))
                                                .repeat()
                                                .with_easing(pulsating_between(0.72, 1.0)),
                                            |el, delta| el.opacity(delta),
                                        )
                                        .into_any_element()
                                } else {
                                    inflight_bar.into_any_element()
                                }
                            })
                    }),
            )
            // Speed
            .when(profile.show_speed, |el| {
                el.child(
                    div()
                        .w(px(COL_SPEED))
                        .flex_shrink_0()
                        .h_full()
                        .px_2()
                        .border_r_1()
                        .border_color(surface_border)
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .font_family(mono.clone())
                        .text_size(TYPE_BODY)
                        .line_height(px(16.0))
                        .text_color(surface_text)
                        .child(format_speed(row.bytes_per_sec)),
                )
            })
            // Time Left
            .when(profile.show_eta, |el| {
                el.child(
                    div()
                        .w(px(COL_ETA))
                        .flex_shrink_0()
                        .h_full()
                        .px_2()
                        .border_r_1()
                        .border_color(surface_border)
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .font_family(mono.clone())
                        .text_size(TYPE_BODY)
                        .line_height(px(16.0))
                        .text_color(surface_muted)
                        .child(format_eta(row.eta_secs)),
                )
            })
            // Inline Actions
            .child({
                let has_leading_action = matches!(
                    row.state,
                    DownloadState::Active
                        | DownloadState::Queued
                        | DownloadState::Probing
                        | DownloadState::Paused
                        | DownloadState::Failed
                        | DownloadState::Completed
                );
                let delete_border = if has_leading_action {
                    CellBorder::Start
                } else {
                    CellBorder::None
                };
                div()
                    .id(SharedString::from(format!("actions-{}", row.id.as_str())))
                    .w(px(actions_col_w))
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .when(
                        matches!(
                            row.state,
                            DownloadState::Active | DownloadState::Queued | DownloadState::Probing
                        ),
                        |el| {
                            el.child(self.row_action_cell(
                                SharedString::from(format!("pause-{}", row.id.as_str())),
                                IconName::Pause,
                                None,
                                "Pause",
                                CellBorder::None,
                                cx.listener(move |app, _, _, cx| {
                                    app.pause_download(id_pause.clone(), cx);
                                }),
                            ))
                        },
                    )
                    .when(
                        matches!(row.state, DownloadState::Paused | DownloadState::Failed),
                        |el| {
                            let id_action = id_resume.clone();
                            if row.is_resource_changed {
                                el.child(self.row_action_cell(
                                    SharedString::from(format!("restart-{}", row.id.as_str())),
                                    IconName::RotateCcw,
                                    Some("Restart"),
                                    "Restart Fresh",
                                    CellBorder::None,
                                    cx.listener(move |app, _, _, cx| {
                                        app.restart_fresh_download(id_action.clone(), cx);
                                    }),
                                ))
                            } else {
                                el.child(self.row_action_cell(
                                    SharedString::from(format!("resume-{}", row.id.as_str())),
                                    IconName::Play,
                                    None,
                                    "Resume",
                                    CellBorder::None,
                                    cx.listener(move |app, _, _, cx| {
                                        app.resume_download(id_action.clone(), cx);
                                    }),
                                ))
                            }
                        },
                    )
                    .when(
                        matches!(
                            row.state,
                            DownloadState::Active | DownloadState::Queued | DownloadState::Probing
                        ),
                        |el| {
                            el.child(self.row_action_cell(
                                SharedString::from(format!("cancel-{}", row.id.as_str())),
                                IconName::X,
                                None,
                                "Cancel",
                                CellBorder::Start,
                                cx.listener(move |app, _, _, cx| {
                                    app.cancel_download(id_cancel.clone(), cx);
                                }),
                            ))
                        },
                    )
                    .when(row.state == DownloadState::Completed, |el| {
                        el.child(self.row_action_cell(
                            SharedString::from(format!("open-dir-{}", row.id.as_str())),
                            IconName::FolderOpen,
                            None,
                            "Open Folder",
                            CellBorder::None,
                            cx.listener(move |app, _, _, cx| {
                                app.open_download_folder(output_path.clone(), cx);
                            }),
                        ))
                    })
                    .child(self.row_action_cell(
                        SharedString::from(format!("del-{}", row.id.as_str())),
                        IconName::Trash,
                        None,
                        "Remove / Recycle (Shift+Click: Permanent)",
                        delete_border,
                        cx.listener(move |app, ev: &ClickEvent, _, cx| {
                            app.request_delete_download_with_shift(
                                id_delete.clone(),
                                filename_del.clone(),
                                ev.modifiers().shift,
                                cx,
                            );
                        }),
                    ))
            })
    }
}

const MINIMAP_BUCKETS: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MinimapMark {
    None,
    Active,
    Failed,
}

fn render_table_scrubber(
    all_rows: &[DownloadRowView],
    visible_indices: &[usize],
    selected_id: Option<&DownloadId>,
    show_minimap: bool,
    has_overflow: bool,
    scroll_handle: &UniformListScrollHandle,
    palette: &ThemePalette,
) -> AnyElement {
    if !has_overflow {
        return div().into_any_element();
    }
    let surface_border = palette.surface_border.hsla();
    let surface_header_bg = table_header_fill(palette);
    let info = palette.info.hsla();
    let danger = palette.danger.hsla();

    let row_count = visible_indices.len();
    let mut buckets = [MinimapMark::None; MINIMAP_BUCKETS];
    let mut selected_ratio = None;

    if show_minimap && row_count > 0 {
        for (idx, &row_idx) in visible_indices.iter().enumerate() {
            let row = &all_rows[row_idx];
            let bucket = (idx * MINIMAP_BUCKETS) / row_count;
            match row.state {
                DownloadState::Failed => buckets[bucket] = MinimapMark::Failed,
                DownloadState::Active | DownloadState::Probing
                    if buckets[bucket] != MinimapMark::Failed =>
                {
                    buckets[bucket] = MinimapMark::Active;
                }
                _ => {}
            }
            if selected_id == Some(&row.id) {
                selected_ratio = Some((idx as f32 + 0.5) / row_count as f32);
            }
        }
    }

    let has_overflow = {
        let inner = scroll_handle.0.borrow();
        inner.base_handle.max_offset().y > px(0.5)
    };

    div()
        .id("downloads-table-scrubber")
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(14.0))
        .when(has_overflow, |this| {
            this.border_l_1()
                .border_color(surface_border)
                .bg(surface_header_bg.opacity(0.65))
                .when(show_minimap, |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let track_h = f32::from(bounds.size.height);
                                        if track_h <= 4.0 {
                                            return;
                                        }
                                        let active_color = info.opacity(0.85);
                                        let failed_color = danger.opacity(0.9);
                                        for (i, mark) in buckets.iter().enumerate() {
                                            let color = match mark {
                                                MinimapMark::None => continue,
                                                MinimapMark::Active => active_color,
                                                MinimapMark::Failed => failed_color,
                                            };
                                            let y = bounds.origin.y
                                                + px(
                                                    (i as f32 / MINIMAP_BUCKETS as f32)
                                                        * (track_h - 3.0),
                                                );
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    point(bounds.origin.x + px(1.0), y),
                                                    size(px(3.0), px(2.5)),
                                                ),
                                                color,
                                            ));
                                        }
                                        if let Some(ratio) = selected_ratio {
                                            let y = bounds.origin.y + px(ratio * (track_h - 3.0));
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    point(bounds.origin.x + px(1.0), y),
                                                    size(px(12.0), px(2.0)),
                                                ),
                                                info.opacity(0.75),
                                            ));
                                        }
                                    },
                                )
                                .size_full(),
                            ),
                    )
                })
        })
        .child(
            div()
                .absolute()
                .inset_0()
                .child(
                    Scrollbar::new(scroll_handle)
                        .axis(Axis::Vertical)
                        .mode(ScrollbarMode::Always),
                ),
        )
        .into_any_element()
}

impl PosthazeApp {
    /// Renders the floating category filter dropdown anchored beneath the second toolbar row.
    pub(crate) fn render_category_filter_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.chrono().palette;
        let chrome_border = palette.chrome_border.hsla();
        let chrome_text = palette.chrome_text.hsla();
        let chrome_muted = palette.chrome_muted.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let options = build_category_filter_options(
            self.queue.all_rows(),
            &self.queue.categories,
            self.queue.settings.category_url_rule_precedence,
            self.category_filter.as_deref(),
        );

        let item_row = |idx: usize, opt: CategoryFilterOption, cx: &mut Context<Self>| {
            let count_el = div()
                .font_family(mono.clone())
                .text_size(TYPE_MICRO)
                .text_color(if opt.selected {
                    chrome_text
                } else {
                    chrome_muted
                })
                .child(opt.count.to_string())
                .into_any_element();
            let id = opt.id;
            GridCheckOptionRow::new(("table-cat-opt", idx), opt.label)
                .height(px(28.0))
                .selected(opt.selected)
                .trailing(count_el)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.category_filter = id.clone();
                    app.category_filter_dropdown_open = false;
                    cx.notify();
                }))
                .into_any_element()
        };

        let mut opt_iter = options.into_iter().enumerate();
        let (_, all_opt) = opt_iter.next().expect("All categories option always present");
        let all_row = item_row(0, all_opt, cx);
        let cat_rows: Vec<AnyElement> = opt_iter
            .map(|(idx, opt)| item_row(idx, opt, cx))
            .collect();

        div()
            .id("table-cat-overlay-root")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.category_filter_dropdown_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(42.0))
                    .right_0()
                    .w(px(224.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        GridDropdownSurface::new("table-cat-menu").child(
                            ScrollArea::new("table-cat-menu-scroll")
                                .mode(ScrollbarMode::Scrolling)
                                .max_h(px(280.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(all_row)
                                        .child(div().w_full().h(px(1.0)).bg(chrome_border))
                                        .children(cat_rows),
                                ),
                        ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn empty_table_state_spec_covers_empty_queue_and_filtered_states() {
        let queue_empty = empty_table_state_spec(true);
        assert_eq!(queue_empty.id, "downloads-empty-queue");
        assert_eq!(queue_empty.heading, "No downloads in queue");
        assert_eq!(
            queue_empty.description,
            "Add a URL (Ctrl+N), paste from clipboard (Ctrl+V), or drop a link here"
        );
        assert_eq!(queue_empty.action_id, "empty-add-url");
        assert_eq!(queue_empty.action_label, "Add URL");

        let filtered_empty = empty_table_state_spec(false);
        assert_eq!(filtered_empty.id, "downloads-empty-filtered");
        assert_eq!(filtered_empty.heading, "No matching downloads");
        assert_eq!(
            filtered_empty.description,
            "Clear your search or switch filters in the sidebar"
        );
        assert_eq!(filtered_empty.action_id, "empty-show-all");
        assert_eq!(filtered_empty.action_label, "Show all downloads");
    }

    #[::core::prelude::v1::test]
    fn category_filter_options_include_all_and_category_counts() {
        use posthaze_engine::{DownloadCategory, DownloadRecord};
        use std::path::PathBuf;

        let cats = vec![
            DownloadCategory {
                id: "archives".to_string(),
                name: "Archives".to_string(),
                extensions: vec!["zip".to_string()],
                url_patterns: Vec::new(),
                output_dir: Some(PathBuf::from("C:/Downloads/Archives")),
                remember_last_folder: false,
                is_builtin: true,
                sort_order: 0,
            },
            DownloadCategory {
                id: "videos".to_string(),
                name: "Videos".to_string(),
                extensions: vec!["mp4".to_string()],
                url_patterns: Vec::new(),
                output_dir: Some(PathBuf::from("C:/Downloads/Videos")),
                remember_last_folder: false,
                is_builtin: true,
                sort_order: 1,
            },
        ];

        let mk_row = |id: &str, url: &str| {
            let record = DownloadRecord {
                id: DownloadId::from(id.to_string()),
                url: url.to_string(),
                final_url: None,
                output_dir: Some(PathBuf::from("C:/Downloads")),
                output_path: None,
                part_path: None,
                state: DownloadState::Queued,
                content_length: None,
                bytes_downloaded: 0,
                etag: None,
                last_modified: None,
                supports_ranges: true,
                max_workers: 4,
                sync_on_complete: false,
                headers: Vec::new(),
                error_message: None,
                created_at: 1,
                updated_at: 1,
                category_id: None,
                speed_telemetry: None,
                speed_limit_kib: 0,
            };
            DownloadRowView::from_record(&record, None, 0, None)
        };

        let rows = vec![
            mk_row("dl-1", "https://example.com/bundle.zip"),
            mk_row("dl-2", "https://example.com/clip.mp4"),
        ];

        let opts = build_category_filter_options(&rows, &cats, false, Some("archives"));
        assert_eq!(opts.len(), 3);
        assert_eq!(opts[0].id, None);
        assert_eq!(opts[0].label, "All categories");
        assert_eq!(opts[0].count, 2);
        assert!(!opts[0].selected);

        assert_eq!(opts[1].id.as_deref(), Some("archives"));
        assert_eq!(opts[1].label, "Archives");
        assert_eq!(opts[1].count, 1);
        assert!(opts[1].selected);

        assert_eq!(opts[2].id.as_deref(), Some("videos"));
        assert_eq!(opts[2].label, "Videos");
        assert_eq!(opts[2].count, 1);
        assert!(!opts[2].selected);
    }

    #[::core::prelude::v1::test]
    fn visible_actions_col_width_scales_with_available_actions() {
        use super::{ACTION_ICON_CELL_W, ACTION_RESTART_CELL_W, MIN_ACTIONS_COL_W, visible_actions_col_width};
        use posthaze_engine::{DownloadId, DownloadRecord, DownloadState};
        use std::path::PathBuf;

        let mk_row = |id: &str, state: DownloadState, error_message: Option<&str>| {
            let record = DownloadRecord {
                id: DownloadId::from(id.to_string()),
                url: "https://example.com/file.zip".to_string(),
                final_url: None,
                output_dir: Some(PathBuf::from("C:/Downloads")),
                output_path: None,
                part_path: None,
                state,
                content_length: None,
                bytes_downloaded: 0,
                etag: None,
                last_modified: None,
                supports_ranges: true,
                max_workers: 4,
                sync_on_complete: false,
                headers: Vec::new(),
                error_message: error_message.map(str::to_string),
                created_at: 1,
                updated_at: 1,
                category_id: None,
                speed_telemetry: None,
                speed_limit_kib: 0,
            };
            DownloadRowView::from_record(&record, None, 0, None)
        };

        let rows = vec![
            mk_row("done", DownloadState::Completed, None),
            mk_row("active", DownloadState::Active, None),
            mk_row(
                "changed",
                DownloadState::Failed,
                Some("remote resource changed"),
            ),
        ];

        assert_eq!(visible_actions_col_width(&rows, &[]), MIN_ACTIONS_COL_W);
        assert_eq!(
            visible_actions_col_width(&rows, &[0]),
            ACTION_ICON_CELL_W * 2.0
        );
        assert_eq!(
            visible_actions_col_width(&rows, &[0, 1]),
            ACTION_ICON_CELL_W * 3.0
        );
        assert_eq!(
            visible_actions_col_width(&rows, &[0, 1, 2]),
            ACTION_RESTART_CELL_W + ACTION_ICON_CELL_W
        );
    }
}
