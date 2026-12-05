//! Top toolbar and Download queue table/row views for [PosthazeApp].

use std::sync::Arc;
use std::time::{Duration, Instant};

use chronophoto_ui::components::actions::{GridBoxedButton, GridCellButton};
use chronophoto_ui::components::forms::GridInputBox;
use chronophoto_ui::components::indicators::{GridBadge, GridProgressTrack, GridSelectionBar};
use chronophoto_ui::components::layout::EmptyState;
use chronophoto_ui::components::menus::{
    ChronoContextMenuExt as _, ChronoDropdownMenu as _, PopupMenuItem,
};
use chronophoto_ui::components::navigation::{
    GridCheckOptionRow, GridDropdownSurface, ScrollArea, Scrollbar, ScrollbarMode,
};
use chronophoto_ui::components::shared::{BadgeTone, CellBorder, ControlSized as _, GridTone};
use chronophoto_ui::palette::ThemePalette;
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::{TYPE_BODY, TYPE_HEADER, TYPE_MICRO, TYPE_ROW_PRIMARY};
use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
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
    SelectionToolbar, SortColumn, SortDirection, derive_display_filename, format_bytes, format_eta,
    format_speed, state_icon,
};

const COL_STATE: f32 = 104.0;
const COL_SPEED: f32 = 90.0;
const COL_ETA: f32 = 64.0;
const COL_SEGS: f32 = 48.0;
const COL_ACTIONS: f32 = 148.0;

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
            description: "Enter an HTTP or HTTPS URL above, or paste from clipboard",
            icon: IconName::Download,
            action_id: "empty-paste",
            action_label: "Paste URL & Probe",
            action_icon: IconName::ClipboardPaste,
        }
    } else {
        EmptyTableStateSpec {
            id: "downloads-empty-filtered",
            heading: "No matching downloads",
            description: "Switch queue filter in the left rail or paste a new URL",
            icon: IconName::Folder,
            action_id: "empty-show-all",
            action_label: "Show all downloads",
            action_icon: IconName::Folder,
        }
    }
}

impl PosthazeApp {
    pub(crate) fn render_toolbar(&self, profile: LayoutProfile, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.chrono().palette;
        let surface_border = palette.surface_border.hsla();
        let surface_header_bg = palette.surface_header_bg.hsla();
        let surface_text = palette.surface_text.hsla();
        let input_bg = palette.input_bg.hsla();
        let accent = palette.accent.hsla();
        let accent_fg = palette.accent_foreground.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let selection = self.queue.selection_toolbar();
        let url_hidden = selection.is_some();
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(40.0))
                    .w_full()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(surface_border)
                    // Intake cell: URL field, or the selection summary while downloads are selected
                    .child(match &selection {
                        Some(sel) => self.render_selection_summary(sel, cx),
                        None => div()
                            .flex_1()
                            .min_w(px(180.0))
                            .h_full()
                            .pl_4()
                            .pr_2()
                            .border_r_1()
                            .border_color(surface_border)
                            .bg(input_bg)
                            .flex()
                            .items_center()
                            .child(GridInputBox::new(&self.url_input).framed(false))
                            .into_any_element(),
                    })
                    // ADD URL button cell (right after the URL field, full cell width & height)
                    .child(
                        div()
                            .id("add-url-btn")
                            .w(px(COL_STATE))
                            .flex_shrink_0()
                            .h_full()
                            .border_r_1()
                            .border_color(surface_border)
                            .bg(surface_header_bg)
                            .hover(move |s| s.bg(accent).text_color(accent_fg))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_1p5()
                            .font_family(mono)
                            .text_size(TYPE_MICRO)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(surface_text)
                            .tooltip(|window, cx| {
                                Tooltip::new("Probe entered URL, or Paste & Probe from clipboard")
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(move |app, _, window, cx| {
                                let has_text = !url_hidden
                                    && !app
                                        .url_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .is_empty();
                                if has_text {
                                    app.submit_url_from_input(window, cx);
                                } else {
                                    app.paste_and_probe_from_clipboard(window, cx);
                                }
                            }))
                            .child(Icon::new(IconName::Plus).size(px(14.0)))
                            .child("Add URL"),
                    )
                    // Extensible top-header tools slot
                    .child(self.render_toolbar_tools(profile, selection.as_ref(), cx)),
            )
            // Filter row (fixed 34px height prevents table shift)
            .child(self.render_filter_row(cx))
            // Merged full-width separator row between toolbar and download list
            .child(
                div()
                    .h(px(6.0))
                    .w_full()
                    .bg(surface_header_bg)
                    .border_b_1()
                    .border_color(surface_border),
            )
    }

    /// Always-on filter row; selection actions live in the top toolbar row.
    fn render_filter_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.chrono().palette;
        let surface_border = palette.surface_border.hsla();
        let surface_header_bg = palette.surface_header_bg.hsla();
        let surface_muted = palette.surface_muted.hsla();
        let input_bg = palette.input_bg.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let surface_selected = palette.surface_selected.hsla();
        let surface_text = palette.surface_text.hsla();
        let accent = palette.accent.hsla();

        let has_query = !self.search_input.read(cx).value().is_empty();
        let active_cat_label = self
            .category_filter
            .as_deref()
            .and_then(|id| self.queue.categories.iter().find(|c| c.id == id))
            .map(|c| c.name.clone());
        let has_cat_filter = active_cat_label.is_some();
        let cat_button_label = match active_cat_label {
            Some(name) => format!("{name} ▾"),
            None => "All categories ▾".to_string(),
        };
        let category_options = build_category_filter_options(
            self.queue.all_rows(),
            &self.queue.categories,
            self.queue.settings.category_url_rule_precedence,
            self.category_filter.as_deref(),
        );
        let entity = cx.entity().clone();

        div()
            .h(px(34.0))
            .w_full()
            .flex()
            .items_stretch()
            .border_b_1()
            .border_color(surface_border)
            .child(
                div()
                    .w(px(16.0 + COL_STATE))
                    .flex_shrink_0()
                    .h_full()
                    .px_3()
                    .border_r_1()
                    .border_color(surface_border)
                    .bg(surface_header_bg)
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .font_family(mono.clone())
                    .text_size(TYPE_MICRO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(surface_muted)
                    .child(Icon::new(IconName::Search).size(px(14.0)))
                    .child("Filter"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.0))
                    .h_full()
                    .px_2()
                    .bg(input_bg)
                    .flex()
                    .items_center()
                    .child(GridInputBox::new(&self.search_input).framed(false)),
            )
            .when(has_query, |el| {
                el.child(self.toolbar_cell_button(
                    "search-clear",
                    IconName::X,
                    None,
                    "Clear Filter",
                    false,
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
                GridCellButton::new("table-category-filter")
                    .h(px(33.0))
                    .icon(IconName::Folder)
                    .label(cat_button_label)
                    .selected(has_cat_filter)
                    .tone(GridTone::Surface)
                    .rest_bg(if has_cat_filter {
                        surface_selected
                    } else {
                        surface_header_bg
                    })
                    .rest_fg(if has_cat_filter {
                        accent
                    } else {
                        surface_text
                    })
                    .border(CellBorder::Start)
                    .tooltip("Filter table by download category")
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = menu.scrollable(true).max_h(px(280.0));
                        for (idx, opt) in category_options.iter().enumerate() {
                            if idx == 1 {
                                menu = menu.separator();
                            }
                            let id = opt.id.clone();
                            let entity = entity.clone();
                            menu = menu.item(
                                PopupMenuItem::new(format!("{} ({})", opt.label, opt.count))
                                    .checked(opt.selected)
                                    .on_click(move |_, _, cx| {
                                        entity.update(cx, |app, cx| {
                                            app.category_filter = id.clone();
                                            app.category_filter_dropdown_open = false;
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .when(has_cat_filter, |el| {
                el.child(
                    GridCellButton::new("category-filter-clear")
                        .h_full()
                        .icon(IconName::X)
                        .tooltip("Reset category filter")
                        .tone(GridTone::Surface)
                        .rest_bg(surface_header_bg)
                        .border(CellBorder::Start)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.category_filter = None;
                            app.category_filter_dropdown_open = false;
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    /// `N SELECTED` badge plus filename (single) or count summary, shown in place of the URL field.
    fn render_selection_summary(&self, sel: &SelectionToolbar, cx: &App) -> AnyElement {
        let palette = cx.chrono().palette;
        let surface_bg = palette.surface_bg.hsla();
        let surface_border = palette.surface_border.hsla();
        let surface_selected = palette.surface_selected.hsla();
        let surface_text = palette.surface_text.hsla();
        let accent = palette.accent.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let badge = format!("{} selected", sel.count);
        let summary = match &sel.single {
            Some(rec) => derive_display_filename(rec),
            None => format!("{} downloads selected", sel.count),
        };
        div()
            .flex_1()
            .min_w(px(180.0))
            .h_full()
            .bg(surface_bg)
            .border_r_1()
            .border_color(surface_border)
            .flex()
            .items_center()
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .px_3()
                    .border_r_1()
                    .border_color(surface_border)
                    .bg(surface_selected)
                    .flex()
                    .items_center()
                    .font_family(mono.clone())
                    .text_size(TYPE_MICRO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent)
                    .child(badge),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .font_family(mono)
                    .text_size(TYPE_BODY)
                    .text_color(surface_text)
                    .child(div().truncate().child(summary)),
            )
            .into_any_element()
    }

    /// Labelled selection actions for the top toolbar (icon-only in the compact profile).
    fn render_selection_tools(
        &self,
        profile: LayoutProfile,
        sel: &SelectionToolbar,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = profile.compact_toolbar;
        let label = |text: &str, n: Option<usize>| -> Option<SharedString> {
            (!compact).then(|| match n {
                Some(n) if sel.count > 1 => SharedString::from(format!("{text} ({n})")),
                _ => SharedString::from(text.to_string()),
            })
        };
        type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
        let button = |id: &'static str,
                      icon: IconName,
                      text: Option<SharedString>,
                      tip: &'static str,
                      tone: GridTone,
                      border: CellBorder,
                      on_click: ClickHandler| {
            GridCellButton::new(id)
                .icon(icon)
                .maybe_label(text)
                .tooltip(tip)
                .tone(tone)
                .border(border)
                .on_click(move |ev, window, cx| on_click(ev, window, cx))
        };

        let mut tools = div().h_full().flex_shrink_0().flex().items_center();

        if !sel.pause_ids.is_empty() {
            let ids = sel.pause_ids.clone();
            tools = tools.child(button(
                "sel-pause",
                IconName::Pause,
                label("Pause", Some(ids.len())),
                "Pause Selected",
                GridTone::Primary,
                CellBorder::End,
                Box::new(cx.listener(move |app, _, _, cx| {
                    for id in &ids {
                        app.pause_download(id.clone(), cx);
                    }
                })),
            ));
        }
        if !sel.resume_ids.is_empty() {
            let ids = sel.resume_ids.clone();
            tools = tools.child(button(
                "sel-resume",
                IconName::Play,
                label("Resume", Some(ids.len())),
                "Resume Selected",
                GridTone::Primary,
                CellBorder::End,
                Box::new(cx.listener(move |app, _, _, cx| {
                    for id in &ids {
                        app.resume_download(id.clone(), cx);
                    }
                })),
            ));
        }
        if !sel.restart_ids.is_empty() {
            let ids = sel.restart_ids.clone();
            tools = tools.child(button(
                "sel-restart",
                IconName::RotateCcw,
                label("Restart", Some(ids.len())),
                "Restart Fresh",
                GridTone::Surface,
                CellBorder::End,
                Box::new(cx.listener(move |app, _, _, cx| {
                    for id in &ids {
                        app.restart_fresh_download(id.clone(), cx);
                    }
                })),
            ));
        }
        if !sel.cancel_ids.is_empty() {
            let ids = sel.cancel_ids.clone();
            tools = tools.child(button(
                "sel-cancel",
                IconName::X,
                label("Cancel", Some(ids.len())),
                "Cancel Selected",
                GridTone::Surface,
                CellBorder::End,
                Box::new(cx.listener(move |app, _, _, cx| {
                    for id in &ids {
                        app.cancel_download(id.clone(), cx);
                    }
                })),
            ));
        }
        if let Some(rec) = sel
            .single
            .as_ref()
            .filter(|r| r.state == DownloadState::Completed)
        {
            let open_path = rec.output_path.clone();
            let folder_path = rec.output_path.clone();
            tools = tools
                .child(button(
                    "sel-open-file",
                    IconName::File,
                    label("Open", None),
                    "Open File",
                    GridTone::Surface,
                    CellBorder::End,
                    Box::new(cx.listener(move |app, _, _, cx| {
                        app.open_downloaded_file(open_path.clone(), cx);
                    })),
                ))
                .child(button(
                    "sel-open-dir",
                    IconName::FolderOpen,
                    label("Folder", None),
                    "Open Folder",
                    GridTone::Surface,
                    CellBorder::End,
                    Box::new(cx.listener(move |app, _, _, cx| {
                        app.open_download_folder(folder_path.clone(), cx);
                    })),
                ));
        }
        if let Some(rec) = &sel.single {
            let url = rec.url.clone();
            tools = tools.child(button(
                "sel-copy-url",
                IconName::Copy,
                None,
                "Copy URL",
                GridTone::Surface,
                CellBorder::End,
                Box::new(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                }),
            ));
        }
        tools
            .child(button(
                "sel-delete",
                IconName::Trash,
                label("Delete", None),
                "Remove / Recycle Selected (Shift+Click or Shift+Del: Permanent)",
                GridTone::Danger,
                CellBorder::End,
                Box::new(cx.listener(|app, ev: &ClickEvent, _, cx| {
                    app.request_delete_selected_with_mode(ev.modifiers().shift, cx);
                })),
            ))
            .child(button(
                "sel-clear",
                IconName::X,
                None,
                "Clear Selection",
                GridTone::Surface,
                CellBorder::None,
                Box::new(cx.listener(|app, _, _, cx| {
                    app.queue.clear_selection();
                    app.collapse_inspector_if_open(cx);
                    cx.notify();
                })),
            ))
            .into_any_element()
    }

    /// Modular tool strip on the right of the top intake row; add future header tools here.
    fn render_toolbar_tools(
        &self,
        profile: LayoutProfile,
        selection: Option<&SelectionToolbar>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(sel) = selection {
            return self.render_selection_tools(profile, sel, cx);
        }
        div()
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(self.toolbar_cell_button(
                "resume-all",
                IconName::Play,
                (!profile.compact_toolbar).then_some("Resume all"),
                "Resume All",
                true,
                cx.listener(|app, _, _, cx| {
                    app.resume_all(cx);
                }),
            ))
            .child(self.toolbar_cell_button(
                "pause-all",
                IconName::Pause,
                (!profile.compact_toolbar).then_some("Pause all"),
                "Pause All",
                true,
                cx.listener(|app, _, _, cx| {
                    app.pause_all(cx);
                }),
            ))
            .child(self.toolbar_cell_button(
                "clear-completed",
                IconName::Trash,
                (!profile.compact_toolbar).then_some("Clear completed"),
                "Clear Completed",
                false,
                cx.listener(|app, _, _, cx| {
                    app.request_clear_completed(cx);
                }),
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
        right_border: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        GridCellButton::new(id)
            .icon(icon)
            .maybe_label(label)
            .tooltip(tooltip_text)
            .tone(GridTone::Surface)
            .border(if right_border {
                CellBorder::End
            } else {
                CellBorder::None
            })
            .on_click(on_click)
            .into_any_element()
    }

    fn row_action_cell(
        &self,
        id: SharedString,
        icon: IconName,
        label: Option<&'static str>,
        tooltip_text: &'static str,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        GridCellButton::new(id)
            .icon(icon)
            .maybe_label(label)
            .tooltip(tooltip_text)
            .tone(GridTone::SurfaceSubtle)
            .border(CellBorder::Start)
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
        let surface_bg = palette.surface_bg.hsla();
        let surface_header_bg = palette.surface_header_bg.hsla();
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
                    .tone(GridTone::Primary)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.paste_and_probe_from_clipboard(window, cx);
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
                .bg(surface_bg)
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
        let scrubber = render_table_scrubber(
            self.queue.all_rows(),
            self.queue.visible_indices(),
            self.queue.selected_id.as_ref(),
            self.queue.settings.ui_show_scrollbar_minimap,
            &scroll_handle,
            &palette,
        );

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
                    .pl_4()
                    .pr(px(14.0))
                    .bg(surface_header_bg)
                    .border_b_1()
                    .border_color(surface_border)
                    .font_family(mono)
                    .text_size(TYPE_HEADER)
                    .line_height(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(surface_muted)
                    .child(self.header_cell("State", Some(COL_STATE), SortColumn::State, cx))
                    .child(self.header_cell("Filename", None, SortColumn::Filename, cx))
                    .child(self.header_cell(
                        "Progress",
                        Some(profile.progress_col_width),
                        SortColumn::Progress,
                        cx,
                    ))
                    .when(profile.show_speed, |el| {
                        el.child(self.header_cell("Speed", Some(COL_SPEED), SortColumn::Speed, cx))
                    })
                    .when(profile.show_eta, |el| {
                        el.child(
                            div()
                                .w(px(COL_ETA))
                                .h_full()
                                .flex()
                                .items_center()
                                .px_2()
                                .border_r_1()
                                .border_color(surface_border)
                                .child("ETA"),
                        )
                    })
                    .when(profile.show_segs, |el| {
                        el.child(
                            div()
                                .w(px(COL_SEGS))
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .border_r_1()
                                .border_color(surface_border)
                                .child("Segs"),
                        )
                    })
                    .child(
                        div()
                            .w(px(COL_ACTIONS))
                            .h_full()
                            .pr_3()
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
                    .bg(surface_bg)
                    .child(
                        uniform_list("downloads-table-scroll", row_count, move |range, _window, cx| {
                            entity.update(cx, |app, cx| {
                                range
                                    .filter_map(|idx| {
                                        let row = app.queue.visible_row(idx)?;
                                        Some(
                                            app.render_row(row, visible_ids.clone(), profile, cx)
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
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = cx.chrono().palette;
        let surface_border = palette.surface_border.hsla();
        let surface_text = palette.surface_text.hsla();
        let accent = palette.accent.hsla();

        let sort_icon = if self.sort_col == col {
            Some(match self.sort_dir {
                SortDirection::Ascending => IconName::ChevronUp,
                SortDirection::Descending => IconName::ChevronDown,
            })
        } else {
            None
        };
        let base = div()
            .id(SharedString::from(format!("hdr-{title}")))
            .h_full()
            .flex()
            .items_center()
            .gap_1()
            .pr_2()
            .border_r_1()
            .border_color(surface_border)
            .cursor_pointer()
            .hover(move |s| s.text_color(surface_text))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.toggle_sort(col, cx);
            }))
            .child(title)
            .when_some(sort_icon, |el, icon| {
                el.child(Icon::new(icon).size(px(14.0)).text_color(accent))
            });
        match width {
            Some(w) if col == SortColumn::State => base.w(px(w)).into_any_element(),
            Some(w) => base.w(px(w)).pl_2().into_any_element(),
            None => base.flex_1().min_w(px(120.0)).pl_2().pr_3().into_any_element(),
        }
    }

    fn render_row(
        &self,
        row: &DownloadRowView,
        visible_ids: Arc<Vec<DownloadId>>,
        profile: LayoutProfile,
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
        let danger = palette.danger.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let is_selected = self.queue.is_selected(&row.id);
        let (icon_name, label) = state_icon(row.state);
        let state_color = match row.state {
            DownloadState::Active => accent,
            DownloadState::Probing | DownloadState::Queued => info,
            DownloadState::Completed => success,
            DownloadState::Failed => danger,
            DownloadState::Paused | DownloadState::Cancelled => surface_muted,
        };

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
        let id_pause = row.id.clone();
        let id_resume = row.id.clone();
        let id_cancel = row.id.clone();
        let id_delete = row.id.clone();
        let filename_del = row.filename.clone();
        let output_path = row.output_path.clone();
        let open_path = row.output_path.clone();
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
            .pr(px(14.0))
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
                if row_state == DownloadState::Completed {
                    app.open_downloaded_file(open_path.clone(), cx);
                }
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
            // 3px selection accent bar + 13px margin = 16px left offset matching header px_4
            .child(div().mr(px(13.0)).h_full().child(GridSelectionBar::new(is_selected)))
            // State + FIFO rank badge
            .child(
                div()
                    .id(SharedString::from(format!("state-{}", row.id.as_str())))
                    .w(px(COL_STATE))
                    .flex_shrink_0()
                    .h_full()
                    .pr_2()
                    .border_r_1()
                    .border_color(surface_border)
                    .flex()
                    .items_center()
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
            // Filename
            .child(
                div()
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
                    .text_size(TYPE_ROW_PRIMARY)
                    .line_height(px(18.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(surface_text)
                    .truncate()
                    .child(row.filename.clone()),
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
                            track.border_color(success.opacity(motion_sample.completion_flash))
                        } else if motion_sample.split_flash > 0.05 {
                            track.border_color(accent.opacity(motion_sample.split_flash))
                        } else {
                            track
                        };
                        track
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(cp_pct / 100.0))
                                    .bg(if row.state == DownloadState::Completed {
                                        success
                                    } else if row.state == DownloadState::Failed {
                                        danger
                                    } else {
                                        info
                                    }),
                            )
                            .child({
                                let inflight_bar = div()
                                    .h_full()
                                    .w(relative(inflight_pct / 100.0))
                                    .bg(accent);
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
            // ETA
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
            // Segments
            .when(profile.show_segs, |el| {
                el.child(
                    div()
                        .w(px(COL_SEGS))
                        .flex_shrink_0()
                        .h_full()
                        .border_r_1()
                        .border_color(surface_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .font_family(mono)
                        .text_size(TYPE_BODY)
                        .line_height(px(16.0))
                        .text_color(surface_muted)
                        .child(if row.segment_count == 0 {
                            "—".to_string()
                        } else {
                            row.segment_count.to_string()
                        }),
                )
            })
            // Inline Actions
            .child(
                div()
                    .id(SharedString::from(format!("actions-{}", row.id.as_str())))
                    .w(px(COL_ACTIONS))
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
                        cx.listener(move |app, ev: &ClickEvent, _, cx| {
                            app.request_delete_download_with_shift(
                                id_delete.clone(),
                                filename_del.clone(),
                                ev.modifiers().shift,
                                cx,
                            );
                        }),
                    )),
            )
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
    scroll_handle: &UniformListScrollHandle,
    palette: &ThemePalette,
) -> impl IntoElement + use<> {
    let surface_border = palette.surface_border.hsla();
    let surface_header_bg = palette.surface_header_bg.hsla();
    let accent = palette.accent.hsla();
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
                                        let active_color = accent.opacity(0.85);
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
}

impl PosthazeApp {
    /// Renders the floating category filter dropdown anchored beneath the second toolbar row.
    pub(crate) fn render_category_filter_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.chrono().palette;
        let chrome_border = palette.chrome_border.hsla();
        let chrome_muted = palette.chrome_muted.hsla();
        let accent = palette.accent.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let url_precedence = self.queue.settings.category_url_rule_precedence;
        let all_rows = self.queue.all_rows();
        let total_count = all_rows.len();
        let cats = &self.queue.categories;

        let mut counts = vec![0usize; cats.len()];
        for row in all_rows {
            if let Some(eff_id) = row.effective_category_id(cats, url_precedence)
                && let Some(pos) = cats.iter().position(|c| c.id == eff_id)
            {
                counts[pos] += 1;
            }
        }

        let item_row = |idx: usize,
                        id: Option<String>,
                        label: String,
                        count: usize,
                        selected: bool,
                        cx: &mut Context<Self>| {
            let count_el = div()
                .font_family(mono.clone())
                .text_size(TYPE_MICRO)
                .text_color(if selected { accent } else { chrome_muted })
                .child(count.to_string())
                .into_any_element();
            GridCheckOptionRow::new(("table-cat-opt", idx), label)
                .height(px(28.0))
                .selected(selected)
                .trailing(count_el)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.category_filter = id.clone();
                    app.category_filter_dropdown_open = false;
                    cx.notify();
                }))
                .into_any_element()
        };

        let all_selected = self.category_filter.is_none();
        let all_row = item_row(0, None, "All categories".to_string(), total_count, all_selected, cx);
        let cat_rows: Vec<AnyElement> = cats
            .iter()
            .enumerate()
            .map(|(i, cat)| {
                let selected = self.category_filter.as_deref() == Some(cat.id.as_str());
                item_row(
                    i + 1,
                    Some(cat.id.clone()),
                    cat.name.clone(),
                    counts[i],
                    selected,
                    cx,
                )
            })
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
                    .top(px(74.0))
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
            "Enter an HTTP or HTTPS URL above, or paste from clipboard"
        );
        assert_eq!(queue_empty.action_id, "empty-paste");
        assert_eq!(queue_empty.action_label, "Paste URL & Probe");

        let filtered_empty = empty_table_state_spec(false);
        assert_eq!(filtered_empty.id, "downloads-empty-filtered");
        assert_eq!(filtered_empty.heading, "No matching downloads");
        assert_eq!(
            filtered_empty.description,
            "Switch queue filter in the left rail or paste a new URL"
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
}
