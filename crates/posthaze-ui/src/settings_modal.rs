//! Comprehensive multi-tab Settings modal (`General`, `Downloads`, `Network`, `Automation`, `Interface`, `Reset`).

use std::path::PathBuf;
use std::time::Duration;

use chronophoto_ui::components::actions::{
    GridBoxedButton, GridCellButton, SegmentItem, SegmentedControl, SegmentedSelectionMode,
};
use chronophoto_ui::components::forms::{
    GridInputBox, NumberInput, Select, SelectOption, SelectState, Switch,
};
use chronophoto_ui::components::indicators::{GridBadge, GridProgressTrack};
use chronophoto_ui::components::layout::{
    GridSectionHeader, PaneBay, PaneBayTone, PanePlate, PanePlateTone,
};
use chronophoto_ui::components::navigation::{GridNavRow, ScrollArea, ScrollbarMode};
use chronophoto_ui::components::overlays::GridModalFooter;
use chronophoto_ui::components::shared::{
    BadgeTone, CellBorder, ControlSized as _, GridTone, NavRowTone,
};
use chronophoto_ui::palette::{
    BUILTIN_THEME_PRESETS, ThemeBackdrop, ThemeBadge, ThemeCatalog, ThemePreset,
};
use chronophoto_ui::platform::{
    MicaFallbackReason, mica_availability, sync_theme_and_backdrops_in_window,
};
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::{TYPE_BODY, TYPE_HEADER, TYPE_HEADING, TYPE_MICRO};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Icon, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use posthaze_engine::{
    CollisionPolicy, DeleteDefaultAction, DownloadCategory, DownloadWorkflow, GENERAL_CATEGORY_ID,
    ProxyMode, Settings, TableDensity, default_builtin_categories, effective_category_dir,
    find_extension_conflicts, normalize_extension_list, normalize_pattern_list, resolve_category,
};

use crate::modals::labeled_input;
use crate::updater::UpdateState;

/// Width of the left navigation sidebar in the standalone Settings window (shared with `TitleBar`
/// so the vertical hairline divider runs cleanly from titlebar into sidebar).
pub(crate) const SETTINGS_SIDEBAR_WIDTH: f32 = 176.0;

/// Uniform width for all `NumberInput` counters in the Settings window.
const SETTINGS_COUNTER_WIDTH: f32 = 164.0;

/// Navigation tabs inside the Settings window (`General`, `Downloads`, `Network`, `Appearance`,
/// `Integrations`, `System`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    General,
    Downloads,
    Network,
    Appearance,
    Integrations,
    System,
}

impl SettingsTab {
    pub const ALL: [Self; 6] = [
        Self::General,
        Self::Downloads,
        Self::Network,
        Self::Appearance,
        Self::Integrations,
        Self::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Downloads => "Downloads",
            Self::Network => "Network",
            Self::Appearance => "Appearance",
            Self::Integrations => "Integrations",
            Self::System => "System",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::General => "Startup, system tray, and desktop notifications",
            Self::Downloads => "Save folder, Pre-Flight prompts, categories, and file handling",
            Self::Network => "Proxy settings, speed limit, and concurrent connections",
            Self::Appearance => "Themes, table layout, interface scale, and window chrome",
            Self::Integrations => "Browser extension host and post-download commands",
            Self::System => "Updates, diagnostics, reset, and about",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::General => IconName::Settings,
            Self::Downloads => IconName::Download,
            Self::Network => IconName::Globe,
            Self::Appearance => IconName::LayoutDashboard,
            Self::Integrations => IconName::ShieldCheck,
            Self::System => IconName::RefreshCw,
        }
    }
}

/// Pure, headless form draft for [`Settings`] validation without GPUI dependencies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SettingsDraft {
    pub dir: String,
    pub workers: String,
    pub concurrent: String,
    pub proxy_url: String,
    pub speed_limit: String,
    pub auto_retry: String,
    pub cmd_path: String,
    pub cmd_args: String,
    pub sync_on_complete: bool,
    pub proxy_mode: ProxyMode,
    pub auto_categorize_folders: bool,
    pub category_url_rule_precedence: bool,
    pub set_file_time_from_server: bool,
    pub collision_policy: CollisionPolicy,
    pub delete_action_default: DeleteDefaultAction,
    pub completion_cmd_enabled: bool,
    pub notify_on_added: bool,
    pub notify_on_started: bool,
    pub notify_on_completed: bool,
    pub notify_on_failed: bool,
    pub notify_only_inactive: bool,
    pub ui_click_row_opens_inspector: bool,
    pub ui_show_add_paused: bool,
    pub ui_zoom_percent: u16,
    pub ui_theme: String,
    pub ui_table_density: TableDensity,
    pub ui_show_speed_col: bool,
    pub ui_show_eta_col: bool,
    pub ui_show_segs_col: bool,
    pub ui_show_toolbar_labels: bool,
    pub ui_show_scrollbar_minimap: bool,
    pub ui_show_titlebar_telemetry: bool,
    pub ui_start_sidebar_collapsed: bool,
    pub ui_lock_file_extension: bool,
    pub ui_close_to_tray: bool,
    pub launch_on_startup: bool,
    pub auto_check_updates: bool,
    pub default_workflow: DownloadWorkflow,
    pub browser_capture_workflow: Option<DownloadWorkflow>,
    pub manual_add_workflow: Option<DownloadWorkflow>,
    pub auto_workflow_start_paused: bool,
    pub auto_workflow_focus_main_window: bool,
    pub auto_workflow_select_row: bool,
    pub auto_workflow_open_inspector: bool,
    pub progress_window_close_on_complete: bool,
}

impl SettingsDraft {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            dir: settings.default_output_dir.to_string_lossy().to_string(),
            workers: settings.max_workers.to_string(),
            concurrent: settings.max_concurrent_downloads.to_string(),
            proxy_url: settings.proxy_url.clone(),
            speed_limit: settings.download_speed_limit_kib.to_string(),
            auto_retry: settings.auto_retry_count.to_string(),
            cmd_path: settings.completion_cmd_path.clone(),
            cmd_args: settings.completion_cmd_args.clone(),
            sync_on_complete: settings.sync_on_complete,
            proxy_mode: settings.proxy_mode,
            auto_categorize_folders: settings.auto_categorize_folders,
            category_url_rule_precedence: settings.category_url_rule_precedence,
            set_file_time_from_server: settings.set_file_time_from_server,
            collision_policy: settings.collision_policy,
            delete_action_default: settings.delete_action_default,
            completion_cmd_enabled: settings.completion_cmd_enabled,
            notify_on_added: settings.notify_on_added,
            notify_on_started: settings.notify_on_started,
            notify_on_completed: settings.notify_on_completed,
            notify_on_failed: settings.notify_on_failed,
            notify_only_inactive: settings.notify_only_inactive,
            ui_click_row_opens_inspector: settings.ui_click_row_opens_inspector,
            ui_show_add_paused: settings.ui_show_add_paused,
            ui_zoom_percent: settings.ui_zoom_percent,
            ui_theme: settings.ui_theme.clone(),
            ui_table_density: settings.ui_table_density,
            ui_show_speed_col: settings.ui_show_speed_col,
            ui_show_eta_col: settings.ui_show_eta_col,
            ui_show_segs_col: settings.ui_show_segs_col,
            ui_show_toolbar_labels: settings.ui_show_toolbar_labels,
            ui_show_scrollbar_minimap: settings.ui_show_scrollbar_minimap,
            ui_show_titlebar_telemetry: settings.ui_show_titlebar_telemetry,
            ui_start_sidebar_collapsed: settings.ui_start_sidebar_collapsed,
            ui_lock_file_extension: settings.ui_lock_file_extension,
            ui_close_to_tray: settings.ui_close_to_tray,
            launch_on_startup: settings.launch_on_startup,
            auto_check_updates: settings.auto_check_updates,
            default_workflow: settings.default_workflow,
            browser_capture_workflow: settings.browser_capture_workflow,
            manual_add_workflow: settings.manual_add_workflow,
            auto_workflow_start_paused: settings.auto_workflow_start_paused,
            auto_workflow_focus_main_window: settings.auto_workflow_focus_main_window,
            auto_workflow_select_row: settings.auto_workflow_select_row,
            auto_workflow_open_inspector: settings.auto_workflow_open_inspector,
            progress_window_close_on_complete: settings.progress_window_close_on_complete,
        }
    }

    pub fn into_settings(self) -> Result<Settings, String> {
        let dir = self.dir.trim().to_string();
        if dir.is_empty() {
            return Err("Save folder cannot be empty.".to_string());
        }
        let max_workers = self
            .workers
            .trim()
            .parse::<usize>()
            .map_err(|_| "Workers per download must be an integer between 1 and 32.".to_string())?;
        if !(1..=32).contains(&max_workers) {
            return Err("Workers per download must be between 1 and 32.".to_string());
        }
        let max_concurrent_downloads = self
            .concurrent
            .trim()
            .parse::<usize>()
            .map_err(|_| "Parallel downloads must be at least 1.".to_string())?;
        let download_speed_limit_kib = self
            .speed_limit
            .trim()
            .parse::<u64>()
            .map_err(|_| "Speed limit must be a non-negative integer (KiB/s).".to_string())?;
        let auto_retry_count = self
            .auto_retry
            .trim()
            .parse::<u32>()
            .map_err(|_| "Auto-retry count must be between 0 and 10.".to_string())?;
        if auto_retry_count > 10 {
            return Err("Auto-retry count cannot exceed 10.".to_string());
        }

        let completion_cmd_path = self.cmd_path.trim().to_string();
        let completion_cmd_args = self.cmd_args.trim().to_string();
        if self.completion_cmd_enabled && completion_cmd_path.is_empty() {
            return Err("Program path is required when post-download command is enabled.".to_string());
        }

        let settings = Settings {
            default_output_dir: PathBuf::from(dir),
            max_workers,
            max_concurrent_downloads,
            sync_on_complete: self.sync_on_complete,
            proxy_mode: self.proxy_mode,
            proxy_url: self.proxy_url.trim().to_string(),
            download_speed_limit_kib,
            auto_categorize_folders: self.auto_categorize_folders,
            category_url_rule_precedence: self.category_url_rule_precedence,
            set_file_time_from_server: self.set_file_time_from_server,
            collision_policy: self.collision_policy,
            delete_action_default: self.delete_action_default,
            auto_retry_count,
            completion_cmd_enabled: self.completion_cmd_enabled,
            completion_cmd_path,
            completion_cmd_args: if completion_cmd_args.is_empty() {
                "%path%".to_string()
            } else {
                completion_cmd_args
            },
            notify_on_added: self.notify_on_added,
            notify_on_started: self.notify_on_started,
            notify_on_completed: self.notify_on_completed,
            notify_on_failed: self.notify_on_failed,
            notify_only_inactive: self.notify_only_inactive,
            ui_click_row_opens_inspector: self.ui_click_row_opens_inspector,
            ui_show_add_paused: self.ui_show_add_paused,
            ui_zoom_percent: self.ui_zoom_percent,
            ui_theme: self.ui_theme,
            ui_table_density: self.ui_table_density,
            ui_show_speed_col: self.ui_show_speed_col,
            ui_show_eta_col: self.ui_show_eta_col,
            ui_show_segs_col: self.ui_show_segs_col,
            ui_show_toolbar_labels: self.ui_show_toolbar_labels,
            ui_show_scrollbar_minimap: self.ui_show_scrollbar_minimap,
            ui_show_titlebar_telemetry: self.ui_show_titlebar_telemetry,
            ui_start_sidebar_collapsed: self.ui_start_sidebar_collapsed,
            ui_accent_override: None,
            ui_lock_file_extension: self.ui_lock_file_extension,
            ui_close_to_tray: self.ui_close_to_tray,
            launch_on_startup: self.launch_on_startup,
            auto_check_updates: self.auto_check_updates,
            default_workflow: self.default_workflow,
            browser_capture_workflow: self.browser_capture_workflow,
            manual_add_workflow: self.manual_add_workflow,
            auto_workflow_start_paused: self.auto_workflow_start_paused,
            auto_workflow_focus_main_window: self.auto_workflow_focus_main_window,
            auto_workflow_select_row: self.auto_workflow_select_row,
            auto_workflow_open_inspector: self.auto_workflow_open_inspector,
            progress_window_close_on_complete: self.progress_window_close_on_complete,
        };
        settings.validate().map_err(|e| e.to_string())?;
        Ok(settings)
    }
}

/// Interactive state for the comprehensive Settings modal.
pub(crate) struct SettingsModalState {
    pub active_tab: SettingsTab,
    pub dir_input: Entity<InputState>,
    pub workers_input: Entity<InputState>,
    pub concurrent_input: Entity<InputState>,
    pub proxy_url_input: Entity<InputState>,
    pub speed_limit_input: Entity<InputState>,
    pub auto_retry_input: Entity<InputState>,
    pub cmd_path_input: Entity<InputState>,
    pub cmd_args_input: Entity<InputState>,
    pub extension_id_input: Entity<InputState>,
    pub cat_name_input: Entity<InputState>,
    pub cat_extensions_input: Entity<InputState>,
    pub cat_patterns_input: Entity<InputState>,
    pub cat_dir_input: Entity<InputState>,
    pub cat_filter_input: Entity<InputState>,
    pub cat_rule_test_input: Entity<InputState>,
    pub proxy_mode_select: Entity<SelectState<ProxyMode>>,
    pub category_select: Entity<SelectState<String>>,
    pub categories: Vec<DownloadCategory>,
    pub selected_category_id: String,
    pub cat_picker_open: bool,
    pub browser_statuses: Vec<(&'static str, bool)>,
    pub integration_feedback: Option<Result<String, String>>,
    pub system_feedback: Option<Result<String, String>>,
    pub draft: SettingsDraft,
    pub error: Option<String>,
    pub scroll_handle: ScrollHandle,
}

impl SettingsModalState {
    pub fn from_settings(
        settings: &Settings,
        categories: Vec<DownloadCategory>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let draft = SettingsDraft::from_settings(settings);
        let categories = if categories.is_empty() {
            default_builtin_categories()
        } else {
            categories
        };
        let selected_category_id = categories
            .iter()
            .find(|c| c.id == GENERAL_CATEGORY_ID)
            .or_else(|| categories.first())
            .map(|c| c.id.clone())
            .unwrap_or_else(|| GENERAL_CATEGORY_ID.to_string());
        let initial_cat = categories
            .iter()
            .find(|c| c.id == selected_category_id)
            .cloned();
        let dir_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("Default save folder");
            st.set_value(draft.dir.clone(), window, cx);
            st
        });
        let workers_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("1–32");
            st.set_value(draft.workers.clone(), window, cx);
            st
        });
        let concurrent_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("1+");
            st.set_value(draft.concurrent.clone(), window, cx);
            st
        });
        let proxy_url_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx)
                .placeholder("http://127.0.0.1:8080 or socks5://127.0.0.1:1080");
            st.set_value(draft.proxy_url.clone(), window, cx);
            st
        });
        let speed_limit_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("0");
            st.set_value(draft.speed_limit.clone(), window, cx);
            st
        });
        let auto_retry_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("0–10");
            st.set_value(draft.auto_retry.clone(), window, cx);
            st
        });
        let cmd_path_input = cx.new(|cx| {
            let placeholder = if cfg!(windows) {
                "C:\\Path\\To\\Program.exe"
            } else {
                "/usr/bin/program"
            };
            let mut st = InputState::new(window, cx).placeholder(placeholder);
            st.set_value(draft.cmd_path.clone(), window, cx);
            st
        });
        let cmd_args_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("%path%");
            st.set_value(draft.cmd_args.clone(), window, cx);
            st
        });
        let extension_id_input = cx.new(|cx| {
            let mut st =
                InputState::new(window, cx).placeholder("32-char unpacked/store Extension ID");
            st.set_value(
                crate::browser_integration::DEFAULT_UNPACKED_EXTENSION_ID,
                window,
                cx,
            );
            st
        });
        let cat_name_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("Category name");
            if let Some(ref c) = initial_cat {
                st.set_value(c.name.clone(), window, cx);
            }
            st
        });
        let cat_extensions_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Add extension (Enter)...")
        });
        let cat_patterns_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Add host or URL (Enter)...")
        });
        let cat_dir_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("Default subfolder under save directory");
            if let Some(ref c) = initial_cat
                && let Some(ref dir) = c.output_dir
            {
                st.set_value(dir.to_string_lossy().to_string(), window, cx);
            }
            st
        });
        let cat_filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter categories")
        });
        let cat_rule_test_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Test filename or URL (e.g. ubuntu-24.04.iso)")
        });
        let proxy_mode_select = cx.new(|cx| {
            let mut st = SelectState::new(cx);
            st.set_selected(Some(draft.proxy_mode), cx);
            st
        });
        let category_select = cx.new(|cx| {
            let mut st = SelectState::new(cx);
            st.set_selected(Some(selected_category_id.clone()), cx);
            st
        });
        let browser_statuses = crate::browser_integration::query_browser_statuses();

        Self {
            active_tab: SettingsTab::General,
            dir_input,
            workers_input,
            concurrent_input,
            proxy_url_input,
            speed_limit_input,
            auto_retry_input,
            cmd_path_input,
            cmd_args_input,
            extension_id_input,
            cat_name_input,
            cat_extensions_input,
            cat_patterns_input,
            cat_dir_input,
            cat_filter_input,
            cat_rule_test_input,
            proxy_mode_select,
            category_select,
            categories,
            selected_category_id,
            cat_picker_open: false,
            browser_statuses,
            integration_feedback: None,
            system_feedback: None,
            draft,
            error: None,
            scroll_handle: ScrollHandle::new(),
        }
    }

    /// Commits typed tokens from `cat_extensions_input` as chips on the active category.
    pub fn commit_extension_input(&mut self, window: &mut Window, cx: &mut App) {
        let raw = self.cat_extensions_input.read(cx).value().to_string();
        let additions = normalize_extension_list(&raw);
        if !additions.is_empty()
            && self.selected_category_id != GENERAL_CATEGORY_ID
            && let Some(cat) = self
                .categories
                .iter_mut()
                .find(|c| c.id == self.selected_category_id)
        {
            merge_unique_tokens(&mut cat.extensions, additions);
        }
        if !raw.is_empty() {
            self.cat_extensions_input.update(cx, |st, cx| {
                st.set_value("", window, cx);
            });
        }
    }

    /// Commits typed tokens from `cat_patterns_input` as chips on the active category.
    pub fn commit_pattern_input(&mut self, window: &mut Window, cx: &mut App) {
        let raw = self.cat_patterns_input.read(cx).value().to_string();
        let additions = normalize_pattern_list(&raw);
        if !additions.is_empty()
            && self.selected_category_id != GENERAL_CATEGORY_ID
            && let Some(cat) = self
                .categories
                .iter_mut()
                .find(|c| c.id == self.selected_category_id)
        {
            merge_unique_tokens(&mut cat.url_patterns, additions);
        }
        if !raw.is_empty() {
            self.cat_patterns_input.update(cx, |st, cx| {
                st.set_value("", window, cx);
            });
        }
    }

    /// Flushes edits from the active category text inputs back into `self.categories`.
    pub fn sync_selected_category_from_inputs(&mut self, cx: &App) {
        let Some(cat) = self
            .categories
            .iter_mut()
            .find(|c| c.id == self.selected_category_id)
        else {
            return;
        };
        let is_general = cat.id == GENERAL_CATEGORY_ID;
        if !is_general {
            let name = self.cat_name_input.read(cx).value().trim().to_string();
            if !name.is_empty() {
                cat.name = name;
            }
            merge_unique_tokens(
                &mut cat.extensions,
                normalize_extension_list(&self.cat_extensions_input.read(cx).value()),
            );
            merge_unique_tokens(
                &mut cat.url_patterns,
                normalize_pattern_list(&self.cat_patterns_input.read(cx).value()),
            );
        }
        let raw_dir = self.cat_dir_input.read(cx).value().trim().to_string();
        cat.output_dir = (!raw_dir.is_empty()).then(|| PathBuf::from(raw_dir));
    }

    /// Loads `self.selected_category_id` fields into the category text inputs.
    pub fn load_selected_category_into_inputs(&self, window: &mut Window, cx: &mut App) {
        let Some(cat) = self
            .categories
            .iter()
            .find(|c| c.id == self.selected_category_id)
        else {
            return;
        };
        let name = cat.name.clone();
        let dir_str = cat
            .output_dir
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        self.cat_name_input.update(cx, |st, cx| {
            st.set_value(name, window, cx);
        });
        self.cat_extensions_input.update(cx, |st, cx| {
            st.set_value("", window, cx);
        });
        self.cat_patterns_input.update(cx, |st, cx| {
            st.set_value("", window, cx);
        });
        self.cat_dir_input.update(cx, |st, cx| {
            st.set_value(dir_str, window, cx);
        });
        self.category_select.update(cx, |st, cx| {
            st.set_selected(Some(self.selected_category_id.clone()), cx);
        });
    }

    /// Returns a live preview snapshot of `self.categories` incorporating unsaved input edits.
    pub fn live_categories_snapshot(&self, cx: &App) -> Vec<DownloadCategory> {
        let mut copy = self.categories.clone();
        if let Some(cat) = copy.iter_mut().find(|c| c.id == self.selected_category_id) {
            let is_general = cat.id == GENERAL_CATEGORY_ID;
            if !is_general {
                let name = self.cat_name_input.read(cx).value().trim().to_string();
                if !name.is_empty() {
                    cat.name = name;
                }
                merge_unique_tokens(
                    &mut cat.extensions,
                    normalize_extension_list(&self.cat_extensions_input.read(cx).value()),
                );
                merge_unique_tokens(
                    &mut cat.url_patterns,
                    normalize_pattern_list(&self.cat_patterns_input.read(cx).value()),
                );
            }
            let raw_dir = self.cat_dir_input.read(cx).value().trim().to_string();
            cat.output_dir = (!raw_dir.is_empty()).then(|| PathBuf::from(raw_dir));
        }
        copy
    }

    /// Validates and returns the category list for persistence.
    pub fn apply_categories(&mut self, cx: &App) -> Result<Vec<DownloadCategory>, String> {
        self.sync_selected_category_from_inputs(cx);
        for cat in &self.categories {
            if cat.name.trim().is_empty() {
                return Err("Category name cannot be empty.".to_string());
            }
        }
        if self.selected_category_id != GENERAL_CATEGORY_ID
            && self.cat_name_input.read(cx).value().trim().is_empty()
        {
            return Err("Category name cannot be empty.".to_string());
        }
        Ok(self.categories.clone())
    }

    pub fn handle_action(&mut self, action: SettingsAction, window: &mut Window, cx: &mut App) {
        match action {
            SettingsAction::SelectTab(tab) => {
                if self.active_tab != tab {
                    self.active_tab = tab;
                    self.scroll_handle.set_offset(point(px(0.0), px(0.0)));
                }
            }
            SettingsAction::SetProxyMode(mode) => {
                self.draft.proxy_mode = mode;
                self.proxy_mode_select.update(cx, |st, cx| {
                    st.set_selected(Some(mode), cx);
                });
            }
            SettingsAction::SetSpeedPreset(kib) => {
                self.speed_limit_input.update(cx, |st, cx| {
                    st.set_value(kib.to_string(), window, cx);
                });
            }
            SettingsAction::SetCollisionPolicy(policy) => self.draft.collision_policy = policy,
            SettingsAction::SetDeleteDefault(def) => self.draft.delete_action_default = def,
            SettingsAction::SetDefaultWorkflow(wf) => self.draft.default_workflow = wf,
            SettingsAction::SetBrowserCaptureWorkflow(wf) => {
                self.draft.browser_capture_workflow = wf;
            }
            SettingsAction::SetManualAddWorkflow(wf) => self.draft.manual_add_workflow = wf,
            SettingsAction::ToggleAutoWorkflowStartPaused => {
                self.draft.auto_workflow_start_paused = !self.draft.auto_workflow_start_paused;
            }
            SettingsAction::ToggleAutoWorkflowFocusMainWindow => {
                self.draft.auto_workflow_focus_main_window =
                    !self.draft.auto_workflow_focus_main_window;
            }
            SettingsAction::ToggleAutoWorkflowSelectRow => {
                self.draft.auto_workflow_select_row = !self.draft.auto_workflow_select_row;
            }
            SettingsAction::ToggleAutoWorkflowOpenInspector => {
                self.draft.auto_workflow_open_inspector = !self.draft.auto_workflow_open_inspector;
            }
            SettingsAction::ToggleProgressWindowCloseOnComplete => {
                self.draft.progress_window_close_on_complete =
                    !self.draft.progress_window_close_on_complete;
            }
            SettingsAction::SetZoom(zoom) => self.draft.ui_zoom_percent = zoom,
            SettingsAction::ToggleSyncOnComplete => {
                self.draft.sync_on_complete = !self.draft.sync_on_complete;
            }
            SettingsAction::ToggleAutoCategorize => {
                self.draft.auto_categorize_folders = !self.draft.auto_categorize_folders;
            }
            SettingsAction::ToggleCategoryUrlPrecedence => {
                self.draft.category_url_rule_precedence = !self.draft.category_url_rule_precedence;
            }
            SettingsAction::ToggleSetFileTimeFromServer => {
                self.draft.set_file_time_from_server = !self.draft.set_file_time_from_server;
            }
            SettingsAction::SelectCategory(id) => {
                self.sync_selected_category_from_inputs(cx);
                if self.categories.iter().any(|c| c.id == id) {
                    self.selected_category_id = id;
                    self.load_selected_category_into_inputs(window, cx);
                }
                self.cat_picker_open = false;
            }
            SettingsAction::NewCategory => {
                self.sync_selected_category_from_inputs(cx);
                let mut idx = self.categories.len();
                let (id, name) = loop {
                    idx += 1;
                    let cand_id = format!("custom-{idx}");
                    let cand_name = format!("Custom {idx}");
                    if !self
                        .categories
                        .iter()
                        .any(|c| c.id == cand_id || c.name.eq_ignore_ascii_case(&cand_name))
                    {
                        break (cand_id, cand_name);
                    }
                };
                let next_order = self
                    .categories
                    .iter()
                    .filter(|c| c.id != GENERAL_CATEGORY_ID)
                    .map(|c| c.sort_order)
                    .max()
                    .unwrap_or(0)
                    + 10;
                let new_cat = DownloadCategory {
                    id: id.clone(),
                    name,
                    extensions: Vec::new(),
                    url_patterns: Vec::new(),
                    output_dir: None,
                    remember_last_folder: false,
                    is_builtin: false,
                    sort_order: next_order.min(9990),
                };
                let insert_pos = self
                    .categories
                    .iter()
                    .position(|c| c.id == GENERAL_CATEGORY_ID)
                    .unwrap_or(self.categories.len());
                self.categories.insert(insert_pos, new_cat);
                self.selected_category_id = id;
                self.cat_picker_open = false;
                self.cat_filter_input.update(cx, |st, cx| {
                    st.set_value("", window, cx);
                });
                self.load_selected_category_into_inputs(window, cx);
            }
            SettingsAction::DeleteSelectedCategory => {
                if self.selected_category_id != GENERAL_CATEGORY_ID
                    && self
                        .categories
                        .iter()
                        .any(|c| c.id == self.selected_category_id && !c.is_builtin)
                {
                    self.categories.retain(|c| c.id != self.selected_category_id);
                    self.selected_category_id = GENERAL_CATEGORY_ID.to_string();
                    self.cat_picker_open = false;
                    self.load_selected_category_into_inputs(window, cx);
                }
            }
            SettingsAction::ResetDefaultCategories => {
                self.categories = default_builtin_categories();
                self.selected_category_id = GENERAL_CATEGORY_ID.to_string();
                self.cat_picker_open = false;
                self.cat_filter_input.update(cx, |st, cx| {
                    st.set_value("", window, cx);
                });
                self.load_selected_category_into_inputs(window, cx);
            }
            SettingsAction::ToggleCategoryRememberFolder => {
                self.sync_selected_category_from_inputs(cx);
                if let Some(cat) = self
                    .categories
                    .iter_mut()
                    .find(|c| c.id == self.selected_category_id)
                {
                    cat.remember_last_folder = !cat.remember_last_folder;
                }
            }
            SettingsAction::ClearCategoryFolder => {
                self.cat_dir_input.update(cx, |st, cx| {
                    st.set_value("", window, cx);
                });
                if let Some(cat) = self
                    .categories
                    .iter_mut()
                    .find(|c| c.id == self.selected_category_id)
                {
                    cat.output_dir = None;
                }
            }
            SettingsAction::AddCategoryExtension => {
                self.commit_extension_input(window, cx);
            }
            SettingsAction::RemoveCategoryExtension(ext) => {
                if self.selected_category_id != GENERAL_CATEGORY_ID
                    && let Some(cat) = self
                        .categories
                        .iter_mut()
                        .find(|c| c.id == self.selected_category_id)
                {
                    cat.extensions.retain(|e| e != &ext);
                }
            }
            SettingsAction::AddCategoryPattern => {
                self.commit_pattern_input(window, cx);
            }
            SettingsAction::RemoveCategoryPattern(pat) => {
                if self.selected_category_id != GENERAL_CATEGORY_ID
                    && let Some(cat) = self
                        .categories
                        .iter_mut()
                        .find(|c| c.id == self.selected_category_id)
                {
                    cat.url_patterns.retain(|p| p != &pat);
                }
            }
            SettingsAction::BrowseCategoryFolder => {}
            SettingsAction::ToggleCompletionCmd => {
                self.draft.completion_cmd_enabled = !self.draft.completion_cmd_enabled;
            }
            SettingsAction::ApplyDefenderPreset => {
                self.draft.completion_cmd_enabled = true;
                self.cmd_path_input.update(cx, |st, cx| {
                    st.set_value(
                        r"C:\Program Files\Windows Defender\MpCmdRun.exe".to_string(),
                        window,
                        cx,
                    );
                });
                self.cmd_args_input.update(cx, |st, cx| {
                    st.set_value("-Scan -ScanType 3 -File \"%path%\"".to_string(), window, cx);
                });
            }
            SettingsAction::ToggleNotifyAdded => {
                self.draft.notify_on_added = !self.draft.notify_on_added;
            }
            SettingsAction::ToggleNotifyStarted => {
                self.draft.notify_on_started = !self.draft.notify_on_started;
            }
            SettingsAction::ToggleNotifyCompleted => {
                self.draft.notify_on_completed = !self.draft.notify_on_completed;
            }
            SettingsAction::ToggleNotifyFailed => {
                self.draft.notify_on_failed = !self.draft.notify_on_failed;
            }
            SettingsAction::ToggleNotifyOnlyInactive => {
                self.draft.notify_only_inactive = !self.draft.notify_only_inactive;
            }
            SettingsAction::ToggleClickOpensInspector => {
                self.draft.ui_click_row_opens_inspector = !self.draft.ui_click_row_opens_inspector;
            }
            SettingsAction::ToggleShowAddPaused => {
                self.draft.ui_show_add_paused = !self.draft.ui_show_add_paused;
            }
            SettingsAction::ToggleLockFileExtension => {
                self.draft.ui_lock_file_extension = !self.draft.ui_lock_file_extension;
            }
            SettingsAction::ToggleCloseToTray => {
                self.draft.ui_close_to_tray = !self.draft.ui_close_to_tray;
            }
            SettingsAction::ToggleLaunchOnStartup => {
                self.draft.launch_on_startup = !self.draft.launch_on_startup;
            }
            SettingsAction::ToggleAutoCheckUpdates => {
                self.draft.auto_check_updates = !self.draft.auto_check_updates;
            }
            SettingsAction::CheckForUpdates
            | SettingsAction::InstallUpdate
            | SettingsAction::OpenReleaseNotes(_) => {}
            SettingsAction::SetTableDensity(density) => {
                self.draft.ui_table_density = density;
            }
            SettingsAction::SetVisibleColumns { speed, eta, segs } => {
                self.draft.ui_show_speed_col = speed;
                self.draft.ui_show_eta_col = eta;
                self.draft.ui_show_segs_col = segs;
            }
            SettingsAction::ToggleToolbarLabels => {
                self.draft.ui_show_toolbar_labels = !self.draft.ui_show_toolbar_labels;
            }
            SettingsAction::ToggleScrollbarMinimap => {
                self.draft.ui_show_scrollbar_minimap = !self.draft.ui_show_scrollbar_minimap;
            }
            SettingsAction::ToggleTitlebarTelemetry => {
                self.draft.ui_show_titlebar_telemetry = !self.draft.ui_show_titlebar_telemetry;
            }
            SettingsAction::ToggleStartSidebarCollapsed => {
                self.draft.ui_start_sidebar_collapsed = !self.draft.ui_start_sidebar_collapsed;
            }
            SettingsAction::BrowseSaveFolder => {}
            SettingsAction::SetTheme(theme_id) => {
                let catalog = ThemeCatalog::new();
                let preset = catalog.find_theme_preset(&theme_id);
                self.draft.ui_theme = preset.id.to_string();
                sync_theme_and_backdrops_in_window(&self.draft.ui_theme, None, window, cx);
            }
            SettingsAction::CopyConfigJson => {
                if let Ok(settings) = self.apply_to_settings(cx) {
                    let payload = serde_json::json!({
                        "default_output_dir": settings.default_output_dir,
                        "max_workers": settings.max_workers,
                        "max_concurrent_downloads": settings.max_concurrent_downloads,
                        "sync_on_complete": settings.sync_on_complete,
                        "proxy_mode": format!("{:?}", settings.proxy_mode),
                        "proxy_url": settings.proxy_url,
                        "download_speed_limit_kib": settings.download_speed_limit_kib,
                        "auto_categorize_folders": settings.auto_categorize_folders,
                        "category_url_rule_precedence": settings.category_url_rule_precedence,
                        "set_file_time_from_server": settings.set_file_time_from_server,
                        "collision_policy": format!("{:?}", settings.collision_policy),
                        "delete_action_default": format!("{:?}", settings.delete_action_default),
                        "auto_retry_count": settings.auto_retry_count,
                        "completion_cmd_enabled": settings.completion_cmd_enabled,
                        "completion_cmd_path": settings.completion_cmd_path,
                        "completion_cmd_args": settings.completion_cmd_args,
                        "ui_theme": settings.ui_theme,
                        "ui_accent_override": settings.ui_accent_override,
                        "ui_zoom_percent": settings.ui_zoom_percent,
                        "ui_table_density": settings.ui_table_density.as_str(),
                        "ui_show_speed_col": settings.ui_show_speed_col,
                        "ui_show_eta_col": settings.ui_show_eta_col,
                        "ui_show_segs_col": settings.ui_show_segs_col,
                        "ui_show_toolbar_labels": settings.ui_show_toolbar_labels,
                        "ui_show_scrollbar_minimap": settings.ui_show_scrollbar_minimap,
                        "ui_show_titlebar_telemetry": settings.ui_show_titlebar_telemetry,
                        "ui_start_sidebar_collapsed": settings.ui_start_sidebar_collapsed,
                        "ui_lock_file_extension": settings.ui_lock_file_extension,
                        "ui_close_to_tray": settings.ui_close_to_tray,
                        "launch_on_startup": settings.launch_on_startup,
                        "auto_check_updates": settings.auto_check_updates,
                    });
                    if let Ok(pretty) = serde_json::to_string_pretty(&payload) {
                        cx.write_to_clipboard(ClipboardItem::new_string(pretty));
                        self.system_feedback =
                            Some(Ok("Configuration JSON copied to clipboard.".to_string()));
                    }
                } else {
                    self.system_feedback = Some(Err(
                        "Fix invalid input fields before exporting configuration JSON.".to_string(),
                    ));
                }
            }
            SettingsAction::ResetToDefaults => {
                *self = Self::from_settings(
                    &Settings::default(),
                    default_builtin_categories(),
                    window,
                    cx,
                );
                self.active_tab = SettingsTab::System;
                self.system_feedback = Some(Ok(
                    "Restored factory defaults. Click Apply or Save Settings to keep.".to_string(),
                ));
                sync_theme_and_backdrops_in_window(&self.draft.ui_theme, None, window, cx);
            }
            SettingsAction::OpenLogsFolder => {}
            SettingsAction::ClearRecentFolders => {}
            SettingsAction::RegisterNativeHost => {}
            SettingsAction::RefreshBrowserStatus => {}
        }
    }

    pub fn apply_to_settings(&self, cx: &App) -> Result<Settings, String> {
        let mut draft = self.draft.clone();
        draft.dir = self.dir_input.read(cx).value().to_string();
        draft.workers = self.workers_input.read(cx).value().to_string();
        draft.concurrent = self.concurrent_input.read(cx).value().to_string();
        draft.proxy_url = self.proxy_url_input.read(cx).value().to_string();
        draft.speed_limit = self.speed_limit_input.read(cx).value().to_string();
        draft.auto_retry = self.auto_retry_input.read(cx).value().to_string();
        draft.cmd_path = self.cmd_path_input.read(cx).value().to_string();
        draft.cmd_args = self.cmd_args_input.read(cx).value().to_string();
        draft.into_settings()
    }
}

/// Actions emitted by the Settings modal back to `PosthazeApp`.
#[derive(Debug, Clone)]
pub(crate) enum SettingsAction {
    SelectTab(SettingsTab),
    SetProxyMode(ProxyMode),
    SetSpeedPreset(u64),
    SetCollisionPolicy(CollisionPolicy),
    SetDeleteDefault(DeleteDefaultAction),
    SetDefaultWorkflow(DownloadWorkflow),
    SetBrowserCaptureWorkflow(Option<DownloadWorkflow>),
    SetManualAddWorkflow(Option<DownloadWorkflow>),
    ToggleAutoWorkflowStartPaused,
    ToggleAutoWorkflowFocusMainWindow,
    ToggleAutoWorkflowSelectRow,
    ToggleAutoWorkflowOpenInspector,
    ToggleProgressWindowCloseOnComplete,
    SetZoom(u16),
    SetTheme(String),
    ToggleSyncOnComplete,
    ToggleAutoCategorize,
    ToggleCategoryUrlPrecedence,
    ToggleSetFileTimeFromServer,
    SelectCategory(String),
    NewCategory,
    DeleteSelectedCategory,
    ResetDefaultCategories,
    ToggleCategoryRememberFolder,
    BrowseCategoryFolder,
    ClearCategoryFolder,
    AddCategoryExtension,
    RemoveCategoryExtension(String),
    AddCategoryPattern,
    RemoveCategoryPattern(String),
    ToggleCompletionCmd,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    ApplyDefenderPreset,
    ToggleNotifyAdded,
    ToggleNotifyStarted,
    ToggleNotifyCompleted,
    ToggleNotifyFailed,
    ToggleNotifyOnlyInactive,
    ToggleClickOpensInspector,
    ToggleShowAddPaused,
    ToggleLockFileExtension,
    ToggleCloseToTray,
    ToggleLaunchOnStartup,
    ToggleAutoCheckUpdates,
    CheckForUpdates,
    InstallUpdate,
    OpenReleaseNotes(String),
    SetTableDensity(TableDensity),
    SetVisibleColumns { speed: bool, eta: bool, segs: bool },
    ToggleToolbarLabels,
    ToggleScrollbarMinimap,
    ToggleTitlebarTelemetry,
    ToggleStartSidebarCollapsed,
    BrowseSaveFolder,
    CopyConfigJson,
    OpenLogsFolder,
    ClearRecentFolders,
    RegisterNativeHost,
    RefreshBrowserStatus,
    ResetToDefaults,
}

/// Renders the two-pane Settings navigation, scrollable tab content, validation error bar,
/// and `CANCEL` / `APPLY` / `SAVE SETTINGS` footer for [`SettingsWindow`](crate::settings_window::SettingsWindow).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_settings_window_body<F1, F2, F3, F4>(
    state: &SettingsModalState,
    update_state: &UpdateState,
    is_portable: bool,
    cx: &App,
    on_action: F1,
    on_cancel: F2,
    on_apply: F3,
    on_save: F4,
) -> AnyElement
where
    F1: Fn(SettingsAction, &mut Window, &mut App) + Clone + 'static,
    F2: Fn(&mut Window, &mut App) + Clone + 'static,
    F3: Fn(&mut Window, &mut App) + 'static,
    F4: Fn(&mut Window, &mut App) + 'static,
{
    let palette = cx.chrono().palette;
    let chrome_bg = palette.chrome_bg.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let danger = palette.danger.hsla();
    let danger_surface = palette.danger_surface();
    let mono = Theme::global(cx).mono_font_family.clone();

    let body = match state.active_tab {
        SettingsTab::General => render_general_tab(state, cx, on_action.clone()),
        SettingsTab::Downloads => render_downloads_tab(state, cx, on_action.clone()),
        SettingsTab::Network => render_network_tab(state, cx, on_action.clone()),
        SettingsTab::Appearance => render_appearance_tab(state, cx, on_action.clone()),
        SettingsTab::Integrations => render_integrations_tab(state, cx, on_action.clone()),
        SettingsTab::System => {
            render_system_tab(state, update_state, is_portable, cx, on_action.clone())
        }
    };

    let tab_act = on_action.clone();

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            PaneBay::new("settings-bay")
                .axis(Axis::Horizontal)
                .tone(PaneBayTone::Chrome)
                .gutter(px(8.0))
                .px(px(8.0))
                .pt(px(0.0))
                .pb(px(8.0))
                .flex_1()
                .overflow_hidden()
                .child(
                    PanePlate::new("settings-sidebar-plate")
                        .tone(PanePlateTone::ChromeElevated)
                        .w(px(SETTINGS_SIDEBAR_WIDTH))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .child(GridSectionHeader::new("Sections").tone(GridTone::Chrome))
                        .children(SettingsTab::ALL.into_iter().map(|tab| {
                            let active = state.active_tab == tab;
                            let act = tab_act.clone();
                            GridNavRow::new(
                                SharedString::from(format!("settings-tab-{}", tab.label())),
                                tab.icon(),
                                tab.label(),
                            )
                            .selected(active)
                            .tone(NavRowTone::SurfaceSelection)
                            .on_click(move |_, window, cx| {
                                act(SettingsAction::SelectTab(tab), window, cx);
                            })
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .overflow_hidden()
                        .child(
                            PanePlate::new("settings-header-plate")
                                .tone(PanePlateTone::ChromeElevated)
                                .h_auto()
                                .flex_shrink_0()
                                .px_4()
                                .py_3()
                                .child({
                                    let tab_idx = state.active_tab as usize;
                                    let header = div()
                                        .id(("settings-tab-header", tab_idx))
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_size(TYPE_HEADING)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(chrome_text)
                                                .child(state.active_tab.label()),
                                        )
                                        .child(
                                            div()
                                                .text_size(TYPE_BODY)
                                                .text_color(chrome_muted)
                                                .child(state.active_tab.subtitle()),
                                        );
                                    if cx.reduce_motion() {
                                        header.into_any_element()
                                    } else {
                                        header
                                            .with_animation(
                                                ("settings-tab-header-enter", tab_idx),
                                                Animation::new(Duration::from_millis(140)),
                                                |el, delta| {
                                                    let ease = 1.0 - (1.0 - delta).powi(3);
                                                    el.opacity(0.7 + 0.3 * ease)
                                                },
                                            )
                                            .into_any_element()
                                    }
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .overflow_hidden()
                                .child(
                                    ScrollArea::new("settings-scroll-pane")
                                        .mode(ScrollbarMode::Always)
                                        .handle(&state.scroll_handle)
                                        .size_full()
                                        .child({
                                            let tab_idx = state.active_tab as usize;
                                            let has_scrollbar =
                                                state.scroll_handle.max_offset().y > px(0.5);
                                            let tab_body = div()
                                                .id(("settings-tab-body", tab_idx))
                                                .w_full()
                                                .pr(if has_scrollbar {
                                                    px(16.0)
                                                } else {
                                                    px(0.0)
                                                })
                                                .child(body);
                                            if cx.reduce_motion() {
                                                tab_body.into_any_element()
                                            } else {
                                                tab_body
                                                    .with_animation(
                                                        ("settings-tab-body-enter", tab_idx),
                                                        Animation::new(Duration::from_millis(160)),
                                                        |el, delta| {
                                                            let ease = 1.0 - (1.0 - delta).powi(3);
                                                            el.opacity(0.7 + 0.3 * ease)
                                                                .pt(px((1.0 - ease) * 5.0))
                                                        },
                                                    )
                                                    .into_any_element()
                                            }
                                        }),
                                ),
                        ),
                ),
        )
        .when_some(state.error.clone(), |el, err| {
            el.child(
                div()
                    .w_full()
                    .px_4()
                    .py_2()
                    .bg(danger_surface)
                    .border_t_1()
                    .border_color(danger)
                    .font_family(mono)
                    .text_size(TYPE_MICRO)
                    .text_color(danger)
                    .child(err),
            )
        })
        .child(
            div().bg(chrome_bg).child(
                GridModalFooter::new()
                    .tone(GridTone::Chrome)
                    .child(
                        GridCellButton::new("settings-cancel")
                            .icon(IconName::X)
                            .label("Cancel")
                            .tone(GridTone::Chrome)
                            .border(CellBorder::Start)
                            .on_click(move |_, window, cx| on_cancel(window, cx)),
                    )
                    .child(
                        GridCellButton::new("settings-apply")
                            .icon(IconName::Check)
                            .label("Apply")
                            .tooltip("Save settings and keep this window open")
                            .tone(GridTone::Chrome)
                            .border(CellBorder::Start)
                            .on_click(move |_, window, cx| on_apply(window, cx)),
                    )
                    .child(
                        GridCellButton::new("settings-save")
                            .icon(IconName::Check)
                            .label("Save settings")
                            .tone(GridTone::Primary)
                            .border(CellBorder::Start)
                            .on_click(move |_, window, cx| on_save(window, cx)),
                    ),
            ),
        )
        .into_any_element()
}

fn settings_section(title: &'static str, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let palette = cx.chrono().palette;
    let divider_border = if palette.backdrop != ThemeBackdrop::Opaque {
        palette.chrome_border.hsla()
    } else {
        palette.surface_border.hsla()
    };
    let chrome_muted = palette.chrome_muted.hsla();

    PanePlate::new(SharedString::from(format!("settings-group-{title}")))
        .tone(PanePlateTone::AdaptiveSurface)
        .h_auto()
        .w_full()
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(divider_border.opacity(0.65))
                .text_size(TYPE_HEADER)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(chrome_muted)
                .child(title),
        )
        .children(rows.into_iter().enumerate().map(|(idx, row)| {
            div()
                .w_full()
                .when(idx > 0, |el| {
                    el.border_t_1().border_color(divider_border.opacity(0.55))
                })
                .child(row)
        }))
        .into_any_element()
}

fn setting_text(title: &'static str, description: &'static str, cx: &App) -> impl IntoElement {
    let palette = cx.chrono().palette;
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .text_size(TYPE_BODY)
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.chrome_text.hsla())
                .child(title),
        )
        .when(!description.is_empty(), |el| {
            el.child(
                div()
                    .text_size(TYPE_BODY)
                    .line_height(px(16.0))
                    .text_color(palette.chrome_muted.hsla())
                    .child(description),
            )
        })
}

fn setting_row(
    title: &'static str,
    description: &'static str,
    control: impl IntoElement,
    cx: &App,
) -> AnyElement {
    div()
        .w_full()
        .px_4()
        .py_2p5()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(setting_text(title, description, cx))
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}

fn stacked_row(content: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .px_4()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(content)
        .into_any_element()
}

fn inline_feedback_banner(feedback: &Result<String, String>, cx: &App) -> AnyElement {
    let palette = cx.chrono().palette;
    let mono = Theme::global(cx).mono_font_family.clone();
    let (bg, border, text_col, msg) = match feedback {
        Ok(msg) => (
            palette.chrome_elevated.hsla(),
            palette.success.hsla(),
            palette.success.hsla(),
            msg.clone(),
        ),
        Err(err) => (
            palette.danger_surface(),
            palette.danger.hsla(),
            palette.danger.hsla(),
            err.clone(),
        ),
    };
    div()
        .w_full()
        .p_2p5()
        .bg(bg)
        .border_1()
        .border_color(border)
        .font_family(mono)
        .text_size(TYPE_MICRO)
        .text_color(text_col)
        .child(msg)
        .into_any_element()
}

fn segmented_track(cx: &App) -> Div {
    let palette = cx.chrono().palette;
    div()
        .self_start()
        .h(px(28.0))
        .bg(palette.chrome_elevated.hsla())
        .border_t_1()
        .border_b_1()
        .border_l_1()
        .border_color(palette.chrome_border.hsla())
        .flex()
        .items_center()
}

fn toggle_row<F>(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    checked: bool,
    action: SettingsAction,
    cx: &App,
    on_action: F,
) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + 'static,
{
    toggle_row_dyn(
        id,
        title.to_string(),
        description.to_string(),
        checked,
        false,
        action,
        cx,
        on_action,
    )
}

#[allow(clippy::too_many_arguments)]
fn toggle_row_dyn<F>(
    id: &'static str,
    title: String,
    description: String,
    checked: bool,
    disabled: bool,
    action: SettingsAction,
    cx: &App,
    on_action: F,
) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + 'static,
{
    let palette = cx.chrono().palette;
    let surface_hover = palette.surface_hover.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();

    div()
        .id(id)
        .w_full()
        .px_4()
        .py_2p5()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .when(disabled, |el| el.opacity(0.48))
        .when(!disabled, |el| el.hover(move |s| s.bg(surface_hover)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_size(TYPE_BODY)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(chrome_text)
                        .child(title.clone()),
                )
                .when(!description.is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(TYPE_BODY)
                            .line_height(px(16.0))
                            .text_color(chrome_muted)
                            .child(description),
                    )
                }),
        )
        .child(
            Switch::new(SharedString::from(format!("{id}-switch")))
                .checked(checked)
                .disabled(disabled)
                .accessibility_label(title)
                .on_change(move |_, window, cx| on_action(action.clone(), window, cx)),
        )
        .into_any_element()
}

fn preset_btn<F>(
    id: &'static str,
    label: &'static str,
    action: SettingsAction,
    on_action: F,
) -> impl IntoElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + 'static,
{
    GridBoxedButton::new(id)
        .md()
        .label(label)
        .tone(GridTone::Chrome)
        .on_click(move |_, window, cx| on_action(action.clone(), window, cx))
}

fn swatch_dot(hex: u32, border_col: Hsla) -> impl IntoElement {
    div()
        .w(px(8.0))
        .h(px(8.0))
        .rounded(px(2.0))
        .bg(rgb(hex))
        .border_1()
        .border_color(border_col)
}

fn render_general_tab<F>(state: &SettingsModalState, cx: &App, on_action: F) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + Clone + 'static,
{
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(settings_section(
            "Window & Startup",
            vec![
                toggle_row(
                    "settings-close-to-tray",
                    "Keep Running in System Tray",
                    "Use Ctrl+Q or Tray → Quit to exit.",
                    state.draft.ui_close_to_tray,
                    SettingsAction::ToggleCloseToTray,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "settings-launch-startup",
                    if cfg!(windows) {
                        "Launch at Windows Sign-In"
                    } else {
                        "Launch at Login"
                    },
                    "Starts minimized in the System Tray.",
                    state.draft.launch_on_startup,
                    SettingsAction::ToggleLaunchOnStartup,
                    cx,
                    on_action.clone(),
                ),
            ],
            cx,
        ))
        .child(settings_section(
            "Desktop Notifications",
            vec![
                toggle_row(
                    "notify-added",
                    "Download Added",
                    "",
                    state.draft.notify_on_added,
                    SettingsAction::ToggleNotifyAdded,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "notify-started",
                    "Download Started",
                    "",
                    state.draft.notify_on_started,
                    SettingsAction::ToggleNotifyStarted,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "notify-completed",
                    "Download Completed",
                    "",
                    state.draft.notify_on_completed,
                    SettingsAction::ToggleNotifyCompleted,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "notify-failed",
                    "Download Failed",
                    "",
                    state.draft.notify_on_failed,
                    SettingsAction::ToggleNotifyFailed,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "notify-inactive",
                    "Only When Posthaze Is in Background",
                    "",
                    state.draft.notify_only_inactive,
                    SettingsAction::ToggleNotifyOnlyInactive,
                    cx,
                    on_action,
                ),
            ],
            cx,
        ))
        .into_any_element()
}

fn render_workflows_section<F>(
    state: &SettingsModalState,
    cx: &App,
    on_action: F,
) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + Clone + 'static,
{
    let palette = cx.chrono().palette;
    let accent = palette.accent.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let chrome_elevated = palette.chrome_elevated.hsla();
    let surface_selected = palette.surface_selected.hsla();
    let surface_hover = palette.surface_hover.hsla();
    let divider_border = if palette.backdrop != ThemeBackdrop::Opaque {
        palette.chrome_border.hsla()
    } else {
        palette.surface_border.hsla()
    };

    let default_wf = state.draft.default_workflow;
    let show_auto_start = default_wf == DownloadWorkflow::AutoStart
        || state.draft.browser_capture_workflow == Some(DownloadWorkflow::AutoStart)
        || state.draft.manual_add_workflow == Some(DownloadWorkflow::AutoStart);
    let show_progress_window = default_wf == DownloadWorkflow::ProgressWindow
        || state.draft.browser_capture_workflow == Some(DownloadWorkflow::ProgressWindow)
        || state.draft.manual_add_workflow == Some(DownloadWorkflow::ProgressWindow);

    let cards_meta: [(DownloadWorkflow, &'static str, &'static str, IconName); 3] = [
        (
            DownloadWorkflow::Preflight,
            "Pre-Flight",
            "Review save folder, filename, and worker count in a dialog before starting.",
            IconName::Settings,
        ),
        (
            DownloadWorkflow::AutoStart,
            "Auto-Start",
            "Skip prompts and immediately queue or start in your default folder.",
            IconName::Play,
        ),
        (
            DownloadWorkflow::ProgressWindow,
            "Progress Window",
            "Start immediately and open a live speed graph & segment window.",
            IconName::ArrowUpRight,
        ),
    ];

    let mut cards_grid = div().w_full().grid().grid_cols(3).gap_2p5();
    for (wf, title, desc, icon) in cards_meta {
        let is_selected = default_wf == wf;
        let act = on_action.clone();
        cards_grid = cards_grid.child(
            div()
                .id(SharedString::from(format!("wf-card-{title}")))
                .relative()
                .border_1()
                .border_color(if is_selected {
                    accent
                } else {
                    divider_border.opacity(0.75)
                })
                .bg(if is_selected {
                    surface_selected
                } else {
                    chrome_elevated.opacity(0.4)
                })
                .p_3()
                .flex()
                .flex_col()
                .gap_1p5()
                .cursor_pointer()
                .when(!is_selected, |el| {
                    el.hover(move |s| s.bg(surface_hover).border_color(divider_border))
                })
                .on_click(move |_, window, cx| {
                    act(SettingsAction::SetDefaultWorkflow(wf), window, cx);
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::new(icon)
                                        .size(px(13.0))
                                        .text_color(if is_selected { accent } else { chrome_muted }),
                                )
                                .child(
                                    div()
                                        .text_size(TYPE_BODY)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(chrome_text)
                                        .child(title),
                                ),
                        )
                        .when(is_selected, |el| {
                            el.child(Icon::new(IconName::Check).size(px(12.0)).text_color(accent))
                        }),
                )
                .child(
                    div()
                        .text_size(TYPE_MICRO)
                        .line_height(px(15.0))
                        .text_color(chrome_muted)
                        .child(desc),
                ),
        );
    }

    let cards_block = div()
        .w_full()
        .px_4()
        .py_3()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(
            div()
                .text_size(TYPE_BODY)
                .font_weight(FontWeight::MEDIUM)
                .text_color(chrome_text)
                .child("Default Download Workflow"),
        )
        .child(cards_grid)
        .into_any_element();

    let mut rows: Vec<AnyElement> = vec![cards_block];

    if show_auto_start {
        rows.push(toggle_row(
            "wf-auto-start-paused",
            "Add in Paused State",
            "",
            state.draft.auto_workflow_start_paused,
            SettingsAction::ToggleAutoWorkflowStartPaused,
            cx,
            on_action.clone(),
        ));
        rows.push(toggle_row(
            "wf-auto-focus-window",
            "Bring Main Window to Front",
            "",
            state.draft.auto_workflow_focus_main_window,
            SettingsAction::ToggleAutoWorkflowFocusMainWindow,
            cx,
            on_action.clone(),
        ));
        rows.push(toggle_row(
            "wf-auto-select-row",
            "Select New Download",
            "",
            state.draft.auto_workflow_select_row,
            SettingsAction::ToggleAutoWorkflowSelectRow,
            cx,
            on_action.clone(),
        ));
        rows.push(toggle_row(
            "wf-auto-open-inspector",
            "Open Bottom Inspector",
            "",
            state.draft.auto_workflow_open_inspector,
            SettingsAction::ToggleAutoWorkflowOpenInspector,
            cx,
            on_action.clone(),
        ));
    }

    if show_progress_window {
        rows.push(toggle_row(
            "wf-pw-close-on-complete",
            "Close Progress Window When Done",
            "",
            state.draft.progress_window_close_on_complete,
            SettingsAction::ToggleProgressWindowCloseOnComplete,
            cx,
            on_action.clone(),
        ));
    }

    rows.push(setting_row(
        "Browser Extension Downloads",
        "",
        {
            let act = on_action.clone();
            SegmentedControl::new("settings-browser-workflow")
                .sm()
                .accessibility_label("Browser Extension Downloads")
                .items([
                    SegmentItem::new("bwf-default", "Follow Default"),
                    SegmentItem::new("bwf-preflight", "Pre-Flight"),
                    SegmentItem::new("bwf-auto", "Auto-Start"),
                    SegmentItem::new("bwf-progress", "Progress Window"),
                ])
                .selected_index(preset_to_index(
                    &WORKFLOW_OVERRIDES,
                    &state.draft.browser_capture_workflow,
                ))
                .on_select(move |idx, window, cx| {
                    if let Some(ov) = preset_from_index(&WORKFLOW_OVERRIDES, idx) {
                        act(SettingsAction::SetBrowserCaptureWorkflow(ov), window, cx);
                    }
                })
        },
        cx,
    ));

    rows.push(setting_row(
        "Manual & Pasted URLs",
        "",
        {
            let act = on_action;
            SegmentedControl::new("settings-manual-workflow")
                .sm()
                .accessibility_label("Manual & Pasted URLs")
                .items([
                    SegmentItem::new("mwf-default", "Follow Default"),
                    SegmentItem::new("mwf-preflight", "Pre-Flight"),
                    SegmentItem::new("mwf-auto", "Auto-Start"),
                    SegmentItem::new("mwf-progress", "Progress Window"),
                ])
                .selected_index(preset_to_index(
                    &WORKFLOW_OVERRIDES,
                    &state.draft.manual_add_workflow,
                ))
                .on_select(move |idx, window, cx| {
                    if let Some(ov) = preset_from_index(&WORKFLOW_OVERRIDES, idx) {
                        act(SettingsAction::SetManualAddWorkflow(ov), window, cx);
                    }
                })
        },
        cx,
    ));

    settings_section("Workflows", rows, cx)
}

fn render_downloads_tab<F>(state: &SettingsModalState, cx: &App, on_action: F) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + Clone + 'static,
{
    let browse_action = on_action.clone();
    let cat_browse_action = on_action.clone();
    let cat_clear_action = on_action.clone();
    let new_cat_action = on_action.clone();
    let del_cat_action = on_action.clone();
    let reset_cat_action = on_action.clone();

    let live_cats = state.live_categories_snapshot(cx);
    let selected_cat = live_cats
        .iter()
        .find(|c| c.id == state.selected_category_id)
        .or_else(|| live_cats.first())
        .cloned()
        .unwrap_or_else(|| default_builtin_categories().into_iter().last().unwrap());
    let is_general = selected_cat.id == GENERAL_CATEGORY_ID;
    let base_dir_str = state.dir_input.read(cx).value();
    let base_dir = PathBuf::from(base_dir_str.trim());
    let resolved_cat_dir = effective_category_dir(&selected_cat, &base_dir)
        .to_string_lossy()
        .to_string();

    let conflicts = find_extension_conflicts(&live_cats);
    let active_conflicts: Vec<String> = selected_cat
        .extensions
        .iter()
        .filter_map(|ext| {
            conflicts
                .get(ext)
                .map(|owners| format!(".{ext} ({})", owners.join(", ")))
        })
        .collect();

    let test_query = state.cat_rule_test_input.read(cx).value().trim().to_string();
    let (matched_cat_id, test_preview) = if test_query.is_empty() {
        (None, "Type a filename or URL to preview routing".to_string())
    } else {
        let is_url = test_query.contains("://");
        let fname = if is_url {
            test_query
                .split(['/', '?', '#'])
                .rfind(|s| !s.is_empty())
                .unwrap_or("file")
        } else {
            test_query.as_str()
        };
        let url_opt = is_url.then_some(test_query.as_str());
        if let Some(matched) = resolve_category(
            &live_cats,
            fname,
            url_opt,
            state.draft.category_url_rule_precedence,
        ) {
            let dest = effective_category_dir(matched, &base_dir);
            (
                Some(matched.id.clone()),
                format!("{} -> {}", matched.name, dest.display()),
            )
        } else {
            (None, "No category matched".to_string())
        }
    };

    let committed_cat = state
        .categories
        .iter()
        .find(|c| c.id == selected_cat.id)
        .unwrap_or(&selected_cat);
    let committed_exts = committed_cat.extensions.clone();
    let committed_pats = committed_cat.url_patterns.clone();
    let has_ext_draft = !state.cat_extensions_input.read(cx).value().trim().is_empty();
    let has_pat_draft = !state.cat_patterns_input.read(cx).value().trim().is_empty();

    let palette = cx.chrono().palette;
    let chrome_elevated = palette.chrome_elevated.hsla();
    let chrome_border = palette.chrome_border.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let surface_hover = palette.surface_hover.hsla();
    let input_bg = palette.input_bg.hsla();
    let accent = palette.accent.hsla();
    let success = palette.success.hsla();
    let danger = palette.danger.hsla();
    let surface_selected = palette.surface_selected.hsla();
    let mono = Theme::global(cx).mono_font_family.clone();

    let cat_disabled = !state.draft.auto_categorize_folders;

    let compact_cat_field = |label: &'static str, input: &Entity<InputState>| {
        div()
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .w(px(96.0))
                    .flex_shrink_0()
                    .text_size(TYPE_MICRO)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(chrome_muted)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(30.0))
                    .px_2p5()
                    .bg(input_bg)
                    .border_1()
                    .border_color(chrome_border)
                    .flex()
                    .items_center()
                    .child(GridInputBox::new(input).framed(false).disabled(cat_disabled)),
            )
    };

    let compact_chip_field = {
        let conflicts_ref = &conflicts;
        let on_action_chip = on_action.clone();
        let mono = mono.clone();
        move |row_id: &'static str,
              label: &'static str,
              items: Vec<String>,
              is_ext_field: bool,
              input: &Entity<InputState>,
              has_draft: bool| {
            let add_act = on_action_chip.clone();
            div()
                .w_full()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .w(px(96.0))
                        .flex_shrink_0()
                        .pt_1p5()
                        .text_size(TYPE_MICRO)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(chrome_muted)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .bg(input_bg)
                        .border_1()
                        .border_color(chrome_border)
                        .px_2p5()
                        .py_1p5()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .children(items.into_iter().enumerate().map(|(idx, token)| {
                            let is_conflicted = is_ext_field && conflicts_ref.contains_key(&token);
                            let remove_act = on_action_chip.clone();
                            let token_for_remove = token.clone();
                            div()
                                .h(px(22.0))
                                .px_1p5()
                                .bg(chrome_elevated)
                                .border_1()
                                .border_color(if is_conflicted { accent } else { chrome_border })
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(TYPE_MICRO)
                                        .text_color(if is_conflicted {
                                            accent
                                        } else {
                                            chrome_text
                                        })
                                        .child(token),
                                )
                                .child(
                                    div()
                                        .id((row_id, idx))
                                        .text_color(chrome_muted)
                                        .when(!cat_disabled, |el| {
                                            el.cursor_pointer()
                                                .hover(move |s| s.text_color(danger))
                                                .on_click(move |_, window, cx| {
                                                    let action = if is_ext_field {
                                                        SettingsAction::RemoveCategoryExtension(
                                                            token_for_remove.clone(),
                                                        )
                                                    } else {
                                                        SettingsAction::RemoveCategoryPattern(
                                                            token_for_remove.clone(),
                                                        )
                                                    };
                                                    remove_act(action, window, cx);
                                                })
                                        })
                                        .child(Icon::new(IconName::X).size(px(10.0))),
                                )
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(180.0))
                                .h(px(22.0))
                                .flex()
                                .items_center()
                                .text_size(TYPE_MICRO)
                                .child(GridInputBox::new(input).framed(false).disabled(cat_disabled)),
                        )
                        .when(has_draft && !cat_disabled, |el| {
                            el.child(
                                div()
                                    .id((row_id, 9999usize))
                                    .h(px(22.0))
                                    .px_2()
                                    .bg(chrome_elevated)
                                    .border_1()
                                    .border_color(accent)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(surface_hover))
                                    .flex()
                                    .items_center()
                                    .font_family(mono.clone())
                                    .text_size(px(10.0))
                                    .text_color(accent)
                                    .on_click(move |_, window, cx| {
                                        let action = if is_ext_field {
                                            SettingsAction::AddCategoryExtension
                                        } else {
                                            SettingsAction::AddCategoryPattern
                                        };
                                        add_act(action, window, cx);
                                    })
                                    .child("+ Add"),
                            )
                        }),
                )
        }
    };

    let remember_title = format!(
        "Remember Last Folder for \"{}\"",
        selected_cat.name
    );

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(render_workflows_section(state, cx, on_action.clone()))
        .child(settings_section(
            "Storage & Pre-Flight",
            vec![
                div()
                    .w_full()
                    .h(px(32.0))
                    .flex()
                    .items_stretch()
                    .child(
                        div()
                            .w(px(160.0))
                            .flex_shrink_0()
                            .px_3()
                            .py_1()
                            .bg(chrome_elevated)
                            .border_r_1()
                            .border_color(chrome_border)
                            .flex()
                            .items_center()
                            .text_size(TYPE_MICRO)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(chrome_muted)
                            .child("Default Save Folder"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_3()
                            .py_1()
                            .bg(input_bg)
                            .flex()
                            .items_center()
                            .child(GridInputBox::new(&state.dir_input).framed(false)),
                    )
                    .child(
                        GridCellButton::new("settings-browse-dir")
                            .icon(IconName::FolderOpen)
                            .label("Browse")
                            .tooltip("Choose default download folder")
                            .tone(GridTone::Chrome)
                            .border(CellBorder::Start)
                            .on_click(move |_, window, cx| {
                                browse_action(
                                    SettingsAction::BrowseSaveFolder,
                                    window,
                                    cx,
                                )
                            }),
                    )
                    .into_any_element(),
                toggle_row(
                    "ui-lock-ext",
                    "Lock File Extension in Pre-Flight",
                    "Keep the detected file extension separate so renaming cannot accidentally remove it.",
                    state.draft.ui_lock_file_extension,
                    SettingsAction::ToggleLockFileExtension,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "ui-add-paused",
                    "Show \"Add Paused\" in Pre-Flight",
                    "",
                    state.draft.ui_show_add_paused,
                    SettingsAction::ToggleShowAddPaused,
                    cx,
                    on_action.clone(),
                ),
            ],
            cx,
        ))
        .child(settings_section(
            "Categories, File Types & Folders",
            {
                let mut cat_rows = vec![toggle_row(
                    "settings-auto-categorize",
                    "Categorize Downloads",
                    "",
                    state.draft.auto_categorize_folders,
                    SettingsAction::ToggleAutoCategorize,
                    cx,
                    on_action.clone(),
                )];
                if state.draft.auto_categorize_folders {
                    cat_rows.push(toggle_row(
                        "settings-url-rule-precedence",
                        "Prioritize Host & URL Rules Over File Types",
                        "",
                        state.draft.category_url_rule_precedence,
                        SettingsAction::ToggleCategoryUrlPrecedence,
                        cx,
                        on_action.clone(),
                    ));

                    let pill_strip = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .children(live_cats.iter().map(|cat| {
                            let is_selected = cat.id == selected_cat.id;
                            let is_matched = matched_cat_id.as_deref() == Some(cat.id.as_str());
                            let has_conflict =
                                cat.extensions.iter().any(|e| conflicts.contains_key(e));
                            let rule_count = cat.extensions.len() + cat.url_patterns.len();
                            let count_label = if cat.id == GENERAL_CATEGORY_ID {
                                "fallback".to_string()
                            } else {
                                rule_count.to_string()
                            };
                            let cat_id = cat.id.clone();
                            let cat_act = on_action.clone();

                            div()
                                .id(SharedString::from(format!("settings-cat-pill-{}", cat.id)))
                                .h(px(26.0))
                                .px_2p5()
                                .bg(if is_selected {
                                    surface_selected
                                } else {
                                    chrome_elevated.opacity(0.6)
                                })
                                .border_1()
                                .border_color(if is_selected {
                                    accent
                                } else if is_matched {
                                    success
                                } else if has_conflict {
                                    accent.opacity(0.65)
                                } else {
                                    chrome_border.opacity(0.65)
                                })
                                .cursor_pointer()
                                .when(!is_selected, |el| {
                                    el.hover(move |s| s.bg(surface_hover))
                                })
                                .on_click(move |_, window, cx| {
                                    cat_act(
                                        SettingsAction::SelectCategory(cat_id.clone()),
                                        window,
                                        cx,
                                    );
                                })
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .when(is_matched || has_conflict, |el| {
                                    el.child(
                                        div()
                                            .size(px(5.0))
                                            .bg(if is_matched { success } else { accent }),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(TYPE_MICRO)
                                        .font_weight(if is_selected {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(if is_selected {
                                            chrome_text
                                        } else {
                                            chrome_muted
                                        })
                                        .child(cat.name.clone()),
                                )
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(px(10.0))
                                        .text_color(chrome_muted.opacity(0.8))
                                        .child(count_label),
                                )
                        }));

                    cat_rows.push(
                        div()
                            .w_full()
                            .px_4()
                            .py_2p5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(pill_strip)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .border_1()
                                    .border_color(chrome_border)
                                    .child(
                                        GridCellButton::new("settings-cat-new")
                                            .icon(IconName::Plus)
                                            .label("New")
                                            .tooltip("Create a new custom category")
                                            .tone(GridTone::Chrome)
                                            .border(CellBorder::None)
                                            .compact(true)
                                            .on_click(move |_, window, cx| {
                                                new_cat_action(
                                                    SettingsAction::NewCategory,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                    )
                                    .when(!selected_cat.is_builtin, |el| {
                                        el.child(
                                            GridCellButton::new("settings-cat-del")
                                                .icon(IconName::Trash)
                                                .label("Delete")
                                                .tooltip("Delete selected custom category")
                                                .tone(GridTone::Danger)
                                                .border(CellBorder::Start)
                                                .compact(true)
                                                .on_click(move |_, window, cx| {
                                                    del_cat_action(
                                                        SettingsAction::DeleteSelectedCategory,
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                        )
                                    })
                                    .child(
                                        GridCellButton::new("settings-cat-reset")
                                            .icon(IconName::RotateCcw)
                                            .tooltip("Restore default built-in categories")
                                            .tone(GridTone::Chrome)
                                            .border(CellBorder::Start)
                                            .compact(true)
                                            .on_click(move |_, window, cx| {
                                                reset_cat_action(
                                                    SettingsAction::ResetDefaultCategories,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                    ),
                            )
                            .into_any_element(),
                    );

                    let detail_row = div()
                        .id("settings-cat-detail")
                        .w_full()
                        .px_4()
                        .py_3()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .when(!is_general, |el| {
                            el.child(compact_cat_field("Name", &state.cat_name_input))
                                .child(compact_chip_field(
                                    "settings-cat-ext-chip",
                                    "File types",
                                    committed_exts,
                                    true,
                                    &state.cat_extensions_input,
                                    has_ext_draft,
                                ))
                                .child(compact_chip_field(
                                    "settings-cat-pat-chip",
                                    "Host / URL",
                                    committed_pats,
                                    false,
                                    &state.cat_patterns_input,
                                    has_pat_draft,
                                ))
                        })
                        .when(is_general, |el| {
                            el.child(
                                div()
                                    .text_size(TYPE_MICRO)
                                    .text_color(chrome_muted)
                                    .child("Fallback for downloads that do not match another category."),
                            )
                        })
                        .when(!active_conflicts.is_empty(), |el| {
                            el.child(
                                div()
                                    .w_full()
                                    .px_2p5()
                                    .py_1p5()
                                    .bg(chrome_elevated)
                                    .border_1()
                                    .border_color(accent)
                                    .font_family(mono.clone())
                                    .text_size(TYPE_MICRO)
                                    .text_color(accent)
                                    .child(format!(
                                        "Shared extension(s): {}",
                                        active_conflicts.join(", ")
                                    )),
                            )
                        })
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .child(
                                            div()
                                                .w(px(96.0))
                                                .flex_shrink_0()
                                                .text_size(TYPE_MICRO)
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(chrome_muted)
                                                .child("Folder"),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(30.0))
                                                .bg(input_bg)
                                                .border_1()
                                                .border_color(chrome_border)
                                                .flex()
                                                .items_stretch()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .px_2p5()
                                                        .flex()
                                                        .items_center()
                                                        .child(
                                                            GridInputBox::new(&state.cat_dir_input)
                                                                .framed(false),
                                                        ),
                                                )
                                                .when(selected_cat.output_dir.is_some(), |el| {
                                                    el.child(
                                                        GridCellButton::new("settings-cat-clear-dir")
                                                            .icon(IconName::X)
                                                            .tooltip("Reset to dynamic subfolder")
                                                            .tone(GridTone::Chrome)
                                                            .border(CellBorder::Start)
                                                            .compact(true)
                                                            .on_click(move |_, window, cx| {
                                                                cat_clear_action(
                                                                    SettingsAction::ClearCategoryFolder,
                                                                    window,
                                                                    cx,
                                                                );
                                                            }),
                                                    )
                                                })
                                                .child(
                                                    GridCellButton::new("settings-cat-browse-dir")
                                                        .icon(IconName::FolderOpen)
                                                        .label("Browse")
                                                        .tooltip("Choose directory for this category")
                                                        .tone(GridTone::Chrome)
                                                        .border(CellBorder::Start)
                                                        .compact(true)
                                                        .on_click(move |_, window, cx| {
                                                            cat_browse_action(
                                                                SettingsAction::BrowseCategoryFolder,
                                                                window,
                                                                cx,
                                                            );
                                                        }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .pl(px(108.0))
                                        .font_family(mono.clone())
                                        .text_size(TYPE_MICRO)
                                        .text_color(chrome_muted)
                                        .truncate()
                                        .child(format!("Resolved: {resolved_cat_dir}")),
                                ),
                        );

                    cat_rows.push(if cx.reduce_motion() {
                        detail_row.into_any_element()
                    } else {
                        detail_row
                            .with_animation(
                                SharedString::from(format!(
                                    "settings-cat-detail-enter-{}",
                                    selected_cat.id
                                )),
                                Animation::new(Duration::from_millis(140)),
                                |el, delta| {
                                    let ease = 1.0 - (1.0 - delta).powi(3);
                                    el.opacity(0.7 + 0.3 * ease)
                                },
                            )
                            .into_any_element()
                    });

                    cat_rows.push(toggle_row_dyn(
                        "settings-cat-remember-dir",
                        remember_title,
                        "Update this category's folder when changed in Pre-Flight.".to_string(),
                        selected_cat.remember_last_folder,
                        false,
                        SettingsAction::ToggleCategoryRememberFolder,
                        cx,
                        on_action.clone(),
                    ));

                    cat_rows.push(
                        div()
                            .w_full()
                            .px_4()
                            .py_2p5()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(96.0))
                                            .flex_shrink_0()
                                            .text_size(TYPE_MICRO)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(chrome_muted)
                                            .child("Rule Tester"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(30.0))
                                            .px_2p5()
                                            .bg(input_bg)
                                            .border_1()
                                            .border_color(chrome_border)
                                            .flex()
                                            .items_center()
                                            .child(
                                                GridInputBox::new(&state.cat_rule_test_input)
                                                    .framed(false),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .pl(px(108.0))
                                    .font_family(mono)
                                    .text_size(TYPE_MICRO)
                                    .text_color(if matched_cat_id.is_some() {
                                        success
                                    } else if test_query.is_empty() {
                                        chrome_muted
                                    } else {
                                        chrome_text
                                    })
                                    .child(test_preview),
                            )
                            .into_any_element(),
                    );
                }
                cat_rows
            },
            cx,
        ))
        .child(settings_section(
            "Queue & File Handling",
            vec![
                setting_row(
                    "If Destination File Exists",
                    "",
                    {
                        let act = on_action.clone();
                        SegmentedControl::new("settings-collision-policy")
                            .sm()
                            .accessibility_label("If Destination File Exists")
                            .items([
                                SegmentItem::new("coll-rename", "Rename Copy"),
                                SegmentItem::new("coll-overwrite", "Overwrite"),
                                SegmentItem::new("coll-ask", "Ask Each Time"),
                            ])
                            .selected_index(preset_to_index(
                                &COLLISION_POLICIES,
                                &state.draft.collision_policy,
                            ))
                            .on_select(move |idx, window, cx| {
                                if let Some(policy) = preset_from_index(&COLLISION_POLICIES, idx) {
                                    act(SettingsAction::SetCollisionPolicy(policy), window, cx);
                                }
                            })
                    },
                    cx,
                ),
                setting_row(
                    "Default Remove Action",
                    "Shift+Delete deletes permanently.",
                    {
                        let act = on_action.clone();
                        SegmentedControl::new("settings-delete-default")
                            .sm()
                            .accessibility_label("Default Remove Action")
                            .items([
                                SegmentItem::new("del-ask", "Ask Each Time"),
                                SegmentItem::new("del-remove", "Remove Entry"),
                                SegmentItem::new("del-file", "Recycle Bin"),
                            ])
                            .selected_index(preset_to_index(
                                &DELETE_DEFAULT_ACTIONS,
                                &state.draft.delete_action_default,
                            ))
                            .on_select(move |idx, window, cx| {
                                if let Some(def) = preset_from_index(&DELETE_DEFAULT_ACTIONS, idx) {
                                    act(SettingsAction::SetDeleteDefault(def), window, cx);
                                }
                            })
                    },
                    cx,
                ),
                setting_row(
                    "Auto-Retry on Error",
                    "",
                    NumberInput::new(&state.auto_retry_input)
                        .id("settings-auto-retry")
                        .min(AUTO_RETRY_MIN)
                        .max(AUTO_RETRY_MAX)
                        .step(1.0)
                        .unit("retries")
                        .md()
                        .w(px(SETTINGS_COUNTER_WIDTH)),
                    cx,
                ),
                toggle_row(
                    "settings-server-file-time",
                    "Use Server File Timestamp",
                    "Set each completed file's modified date from the server's Last-Modified header.",
                    state.draft.set_file_time_from_server,
                    SettingsAction::ToggleSetFileTimeFromServer,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "settings-sync",
                    "Flush File to Disk on Finish",
                    "Force buffered data to disk before marking a download complete to protect against power loss.",
                    state.draft.sync_on_complete,
                    SettingsAction::ToggleSyncOnComplete,
                    cx,
                    on_action,
                ),
            ],
            cx,
        ))
        .into_any_element()
}

fn render_network_tab<F>(state: &SettingsModalState, cx: &App, on_action: F) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + Clone + 'static,
{
    let proxy_act = on_action.clone();
    let mut proxy_rows = vec![setting_row(
        "Proxy Mode",
        "",
        Select::new(&state.proxy_mode_select)
            .id("settings-proxy-mode")
            .md()
            .w(px(180.0))
            .accessibility_label("Proxy Mode")
            .options([
                SelectOption::new(ProxyMode::System, proxy_mode_label(ProxyMode::System))
                    .description("Use operating system proxy settings"),
                SelectOption::new(ProxyMode::None, proxy_mode_label(ProxyMode::None))
                    .description("Connect directly without a proxy"),
                SelectOption::new(ProxyMode::Manual, proxy_mode_label(ProxyMode::Manual))
                    .description("Use a custom HTTP/SOCKS5 proxy URL"),
            ])
            .on_change(move |selected, window, cx| {
                if let Some(mode) = selected {
                    proxy_act(SettingsAction::SetProxyMode(mode), window, cx);
                }
            }),
        cx,
    )];
    if state.draft.proxy_mode == ProxyMode::Manual {
        proxy_rows.push(stacked_row(labeled_input("Proxy URL", &state.proxy_url_input, cx)));
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(settings_section("Proxy Routing", proxy_rows, cx))
        .child(settings_section(
            "Bandwidth & Concurrency",
            vec![
                stacked_row(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_4()
                                .child(setting_text(
                                    "Speed Limit",
                                    "Global cap across all downloads (0 = unlimited).",
                                    cx,
                                ))
                                .child(
                                    NumberInput::new(&state.speed_limit_input)
                                        .id("settings-speed-limit")
                                        .min(SPEED_LIMIT_MIN)
                                        .step(SPEED_LIMIT_STEP)
                                        .unit("KiB/s")
                                        .md()
                                        .w(px(SETTINGS_COUNTER_WIDTH)),
                                ),
                        )
                        .child(
                            segmented_track(cx)
                                .child(preset_btn(
                                    "spd-unlim",
                                    "Unlimited",
                                    SettingsAction::SetSpeedPreset(0),
                                    on_action.clone(),
                                ))
                                .child(preset_btn(
                                    "spd-low",
                                    "Low · 256 KiB/s",
                                    SettingsAction::SetSpeedPreset(256),
                                    on_action.clone(),
                                ))
                                .child(preset_btn(
                                    "spd-med",
                                    "Medium · 2 MiB/s",
                                    SettingsAction::SetSpeedPreset(2048),
                                    on_action.clone(),
                                ))
                                .child(preset_btn(
                                    "spd-high",
                                    "High · 8 MiB/s",
                                    SettingsAction::SetSpeedPreset(8192),
                                    on_action,
                                )),
                        ),
                ),
                setting_row(
                    "Workers per Download",
                    "Maximum concurrent connections per file (1–32).",
                    NumberInput::new(&state.workers_input)
                        .id("settings-workers")
                        .min(WORKERS_MIN)
                        .max(WORKERS_MAX)
                        .step(1.0)
                        .unit("workers")
                        .md()
                        .w(px(SETTINGS_COUNTER_WIDTH)),
                    cx,
                ),
                setting_row(
                    "Concurrent Downloads",
                    "",
                    NumberInput::new(&state.concurrent_input)
                        .id("settings-concurrent")
                        .min(CONCURRENT_MIN)
                        .step(1.0)
                        .unit("slots")
                        .md()
                        .w(px(SETTINGS_COUNTER_WIDTH)),
                    cx,
                ),
            ],
            cx,
        ))
        .into_any_element()
}

fn render_appearance_tab<F>(state: &SettingsModalState, cx: &App, on_action: F) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + Clone + 'static,
{
    let palette = cx.chrono().palette;
    let chrome_border = palette.chrome_border.hsla();
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let surface_selected = palette.surface_selected.hsla();
    let surface_hover = palette.surface_hover.hsla();
    let accent = palette.accent.hsla();
    let catalog = ThemeCatalog::new();
    let active_preset = catalog.find_theme_preset(&state.draft.ui_theme);
    let active_tone_label = match active_preset.badge {
        ThemeBadge::Dark => "Dark",
        ThemeBadge::Light => "Light",
        ThemeBadge::Auto => "Auto",
    };

    let render_theme_card = |preset: &ThemePreset| {
        let is_selected = active_preset.id == preset.id;
        let theme_id = preset.id.to_string();
        let act = on_action.clone();
        div()
            .id(SharedString::from(format!("theme-{}", preset.id)))
            .flex_1()
            .min_w_0()
            .h(px(30.0))
            .px_2p5()
            .cursor_pointer()
            .bg(if is_selected {
                surface_selected
            } else {
                Hsla::transparent_black()
            })
            .border_1()
            .border_color(if is_selected {
                accent.opacity(0.6)
            } else {
                chrome_border.opacity(0.45)
            })
            .hover(move |s| s.bg(surface_hover))
            .on_click(move |_, window, cx| {
                act(SettingsAction::SetTheme(theme_id.clone()), window, cx);
            })
            .flex()
            .items_center()
            .justify_between()
            .gap_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(swatch_dot(preset.swatches[0], chrome_border.opacity(0.6)))
                            .child(swatch_dot(preset.swatches[1], chrome_border.opacity(0.6)))
                            .child(swatch_dot(preset.swatches[2], chrome_border.opacity(0.6))),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(TYPE_MICRO)
                            .font_weight(if is_selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if is_selected {
                                chrome_text
                            } else {
                                chrome_text.opacity(0.88)
                            })
                            .child(preset.name),
                    ),
            )
            .when(is_selected, |el| {
                el.child(
                    Icon::new(IconName::Check)
                        .size(px(12.0))
                        .text_color(accent),
                )
            })
    };

    let theme_grid_rows = BUILTIN_THEME_PRESETS.chunks(3).map(|chunk| {
        let missing = 3usize.saturating_sub(chunk.len());
        div()
            .w_full()
            .flex()
            .gap_1p5()
            .children(chunk.iter().map(render_theme_card))
            .children((0..missing).map(|_| div().flex_1().min_w_0()))
    });

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(settings_section(
            "Theme",
            vec![stacked_row(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(TYPE_MICRO)
                            .text_color(chrome_muted)
                            .child("Preview themes live across open windows. Cancel reverts unsaved changes."),
                    )
                    .child(div().flex().flex_col().gap_1p5().children(theme_grid_rows))
                    .child(
                        div()
                            .text_size(TYPE_MICRO)
                            .text_color(chrome_muted)
                            .truncate()
                            .child(format!(
                                "{} · {} — {}",
                                active_preset.name, active_tone_label, active_preset.description
                            )),
                    )
                    .when_some(
                        mica_fallback_status_note(
                            &state.draft.ui_theme,
                            mica_availability(),
                        ),
                        |el, note| {
                            el.child(
                                div()
                                    .id("mica-fallback-status-note")
                                    .pt_1()
                                    .text_size(TYPE_MICRO)
                                    .line_height(px(16.0))
                                    .text_color(chrome_muted)
                                    .child(note),
                            )
                        },
                    ),
            )],
            cx,
        ))
        .child(settings_section(
            "Table & Scale",
            vec![
                setting_row(
                    "Table Row Density",
                    "",
                    {
                        let act = on_action.clone();
                        SegmentedControl::new("settings-table-density")
                            .sm()
                            .accessibility_label("Table Row Density")
                            .items([
                                SegmentItem::new("density-compact", "Compact"),
                                SegmentItem::new("density-standard", "Standard"),
                                SegmentItem::new("density-comfortable", "Comfortable"),
                            ])
                            .selected_index(preset_to_index(
                                &TABLE_DENSITIES,
                                &state.draft.ui_table_density,
                            ))
                            .on_select(move |idx, window, cx| {
                                if let Some(density) = preset_from_index(&TABLE_DENSITIES, idx) {
                                    act(SettingsAction::SetTableDensity(density), window, cx);
                                }
                            })
                    },
                    cx,
                ),
                setting_row(
                    "Visible Columns",
                    "Auto-hidden on narrow windows.",
                    {
                        let act = on_action.clone();
                        SegmentedControl::new("settings-visible-cols")
                            .sm()
                            .selection_mode(SegmentedSelectionMode::Multiple)
                            .accessibility_label("Visible Columns")
                            .items([
                                SegmentItem::new("col-speed", "Speed"),
                                SegmentItem::new("col-eta", "ETA"),
                                SegmentItem::new("col-segs", "Segments"),
                            ])
                            .selected_indices(visible_columns_to_indices(
                                state.draft.ui_show_speed_col,
                                state.draft.ui_show_eta_col,
                                state.draft.ui_show_segs_col,
                            ))
                            .on_change(move |indices, window, cx| {
                                let (speed, eta, segs) = visible_columns_from_indices(indices);
                                act(
                                    SettingsAction::SetVisibleColumns { speed, eta, segs },
                                    window,
                                    cx,
                                );
                            })
                    },
                    cx,
                ),
                setting_row(
                    "Interface Scale",
                    "",
                    {
                        let act = on_action.clone();
                        SegmentedControl::new("settings-zoom-scale")
                            .sm()
                            .accessibility_label("Interface Scale")
                            .items([
                                SegmentItem::new("zoom-90", "90%"),
                                SegmentItem::new("zoom-100", "100%"),
                                SegmentItem::new("zoom-110", "110%"),
                                SegmentItem::new("zoom-125", "125%"),
                            ])
                            .selected_index(zoom_percent_to_index(state.draft.ui_zoom_percent))
                            .on_select(move |idx, window, cx| {
                                if let Some(zoom) = zoom_percent_from_index(idx) {
                                    act(SettingsAction::SetZoom(zoom), window, cx);
                                }
                            })
                    },
                    cx,
                ),
            ],
            cx,
        ))
        .child(settings_section(
            "Workspace Chrome",
            vec![
                toggle_row(
                    "ui-click-insp",
                    "Open Inspector on Row Click",
                    "",
                    state.draft.ui_click_row_opens_inspector,
                    SettingsAction::ToggleClickOpensInspector,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "ui-start-rail",
                    "Start with Sidebar Collapsed",
                    "",
                    state.draft.ui_start_sidebar_collapsed,
                    SettingsAction::ToggleStartSidebarCollapsed,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "ui-titlebar-tel",
                    "Show Live Stats in Titlebar",
                    "",
                    state.draft.ui_show_titlebar_telemetry,
                    SettingsAction::ToggleTitlebarTelemetry,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "ui-toolbar-labels",
                    "Show Toolbar Button Labels",
                    "",
                    state.draft.ui_show_toolbar_labels,
                    SettingsAction::ToggleToolbarLabels,
                    cx,
                    on_action.clone(),
                ),
                toggle_row(
                    "ui-minimap",
                    "Show Scrollbar Minimap",
                    "Highlight active and failed downloads along the table scrollbar.",
                    state.draft.ui_show_scrollbar_minimap,
                    SettingsAction::ToggleScrollbarMinimap,
                    cx,
                    on_action,
                ),
            ],
            cx,
        ))
        .into_any_element()
}

fn render_integrations_tab<F>(state: &SettingsModalState, cx: &App, on_action: F) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + Clone + 'static,
{
    let palette = cx.chrono().palette;
    let chrome_text = palette.chrome_text.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let success = palette.success.hsla();
    let mono = Theme::global(cx).mono_font_family.clone();

    let reg_act = on_action.clone();
    let refresh_act = on_action.clone();
    #[cfg(target_os = "windows")]
    let defender_act = on_action.clone();

    let mut browser_rows = vec![
        stacked_row(
            div()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    div()
                        .text_size(TYPE_BODY)
                        .line_height(px(18.0))
                        .text_color(chrome_muted)
                        .child("Load the bundled extension in chrome://extensions (or edge://extensions), then click Register Native Host. The default Extension ID is pre-filled for unpacked installs."),
                )
                .child(labeled_input("Extension ID", &state.extension_id_input, cx))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            GridBoxedButton::new("settings-register-host")
                                .h(px(30.0))
                                .icon(IconName::Check)
                                .label("Register Native Host")
                                .tooltip("Register native messaging host for Chrome, Edge, and Brave")
                                .tone(GridTone::Primary)
                                .on_click(move |_, window, cx| {
                                    reg_act(SettingsAction::RegisterNativeHost, window, cx)
                                }),
                        )
                        .child(
                            GridBoxedButton::new("settings-refresh-host")
                                .h(px(30.0))
                                .icon(IconName::RefreshCw)
                                .label("Refresh Status")
                                .tooltip("Re-check browser native messaging registration")
                                .tone(GridTone::Chrome)
                                .on_click(move |_, window, cx| {
                                    refresh_act(SettingsAction::RefreshBrowserStatus, window, cx)
                                }),
                        ),
                )
                .when_some(state.integration_feedback.as_ref(), |el, feedback| {
                    el.child(inline_feedback_banner(feedback, cx))
                }),
        ),
    ];

    for (name, ok) in &state.browser_statuses {
        browser_rows.push(
            div()
                .w_full()
                .px_3p5()
                .h(px(36.0))
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_size(TYPE_BODY).text_color(chrome_text).child(*name))
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(TYPE_MICRO)
                        .text_color(if *ok { success } else { chrome_muted })
                        .child(if *ok { "Registered" } else { "Not registered" }),
                )
                .into_any_element(),
        );
    }

    let mut hook_rows = vec![toggle_row(
        "cmd-enabled",
        "Run Program on Finish",
        "",
        state.draft.completion_cmd_enabled,
        SettingsAction::ToggleCompletionCmd,
        cx,
        on_action,
    )];
    #[cfg(target_os = "windows")]
    hook_rows.push(setting_row(
        "Antivirus Preset",
        "",
        GridBoxedButton::new("settings-defender-preset")
            .md()
            .icon(IconName::ShieldCheck)
            .label("Use Windows Defender")
            .tone(GridTone::Chrome)
            .on_click(move |_, window, cx| {
                defender_act(SettingsAction::ApplyDefenderPreset, window, cx);
            }),
        cx,
    ));
    if state.draft.completion_cmd_enabled {
        hook_rows.push(stacked_row(
            div()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(labeled_input("Program Path", &state.cmd_path_input, cx))
                .child(labeled_input(
                    "Arguments (%path% = completed file)",
                    &state.cmd_args_input,
                    cx,
                )),
        ));
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(settings_section("Browser Capture", browser_rows, cx))
        .child(settings_section("Post-Download Command", hook_rows, cx))
        .into_any_element()
}

fn render_system_tab<F>(
    state: &SettingsModalState,
    update_state: &UpdateState,
    is_portable: bool,
    cx: &App,
    on_action: F,
) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut App) + Clone + 'static,
{
    let palette = cx.chrono().palette;
    let chrome_border = palette.chrome_border.hsla();
    let chrome_muted = palette.chrome_muted.hsla();
    let accent = palette.accent.hsla();
    let success = palette.success.hsla();
    let danger = palette.danger.hsla();
    let mono = Theme::global(cx).mono_font_family.clone();

    let install_mode = if is_portable { "Portable" } else { "Installed" };
    let (status_color, status_text, progress_pct) = match update_state {
        UpdateState::Idle => (
            chrome_muted,
            "Check GitHub Releases for a newer version.".to_string(),
            None,
        ),
        UpdateState::Checking => (
            accent,
            "Checking GitHub Releases for updates...".to_string(),
            None,
        ),
        UpdateState::UpToDate => (
            success,
            format!("Posthaze v{} is up to date.", env!("CARGO_PKG_VERSION")),
            None,
        ),
        UpdateState::Available(info) => (
            accent,
            if is_portable || !cfg!(target_os = "windows") {
                format!(
                    "Posthaze v{} is available. Download the latest release from GitHub Releases.",
                    info.version
                )
            } else {
                format!(
                    "Posthaze v{} is available (SHA-256 + Ed25519 verified).",
                    info.version
                )
            },
            None,
        ),
        UpdateState::Downloading { info, pct } => (
            accent,
            format!("Downloading & verifying Posthaze v{} ({pct}%)...", info.version),
            Some(*pct),
        ),
        UpdateState::Installing => (
            success,
            "Verified! Launching silent installer and restarting...".to_string(),
            Some(100),
        ),
        UpdateState::Failed(err) => (danger, format!("Update error: {err}"), None),
    };

    let available = update_state.available_release().cloned();
    let is_busy = matches!(
        update_state,
        UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Installing
    );

    let act_copy = on_action.clone();
    let act_logs = on_action.clone();
    let act_folders = on_action.clone();
    let act_reset = on_action.clone();
    let act_github = on_action.clone();

    let mut maintenance_rows = vec![stacked_row(
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                GridBoxedButton::new("settings-copy-json")
                    .h(px(30.0))
                    .icon(IconName::Copy)
                    .label("Copy Config JSON")
                    .tooltip("Copy active settings as formatted JSON")
                    .tone(GridTone::Chrome)
                    .on_click(move |_, window, cx| {
                        act_copy(SettingsAction::CopyConfigJson, window, cx)
                    }),
            )
            .child(
                GridBoxedButton::new("settings-open-logs")
                    .h(px(30.0))
                    .icon(IconName::FolderOpen)
                    .label("Open Logs Folder")
                    .tooltip(if cfg!(windows) {
                        "Open the diagnostic logs directory in Windows Explorer"
                    } else {
                        "Open the diagnostic logs directory in the file manager"
                    })
                    .tone(GridTone::Chrome)
                    .on_click(move |_, window, cx| {
                        act_logs(SettingsAction::OpenLogsFolder, window, cx)
                    }),
            )
            .child(
                GridBoxedButton::new("settings-clear-folders")
                    .h(px(30.0))
                    .icon(IconName::Trash)
                    .label("Clear Recent Folders")
                    .tooltip("Clear saved destination folder history used by Pre-Flight and Move To")
                    .tone(GridTone::Chrome)
                    .on_click(move |_, window, cx| {
                        act_folders(SettingsAction::ClearRecentFolders, window, cx)
                    }),
            ),
    )];
    if let Some(feedback) = state.system_feedback.as_ref() {
        maintenance_rows.push(stacked_row(inline_feedback_banner(feedback, cx)));
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(settings_section(
            "Software Updates",
            vec![
                setting_row(
                    concat!("Posthaze v", env!("CARGO_PKG_VERSION")),
                    "GitHub Releases update channel",
                    GridBadge::new(install_mode).tone(BadgeTone::Muted),
                    cx,
                ),
                toggle_row(
                    "settings-auto-check-updates",
                    "Check for Updates Automatically",
                    "Check GitHub Releases at startup and every 24 hours.",
                    state.draft.auto_check_updates,
                    SettingsAction::ToggleAutoCheckUpdates,
                    cx,
                    on_action.clone(),
                ),
                stacked_row(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(
                            div()
                                .font_family(mono)
                                .text_size(TYPE_MICRO)
                                .text_color(status_color)
                                .child(status_text),
                        )
                        .when_some(progress_pct, |el, pct| {
                            el.child(
                                GridProgressTrack::new("updater-progress-track")
                                    .height(px(6.0))
                                    .border_color(chrome_border)
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(f32::from(pct) / 100.0))
                                            .bg(accent),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .when(!is_busy, |el| {
                                    let act = on_action.clone();
                                    el.child(
                                        GridBoxedButton::new("settings-check-updates")
                                            .h(px(30.0))
                                            .icon(IconName::RefreshCw)
                                            .label("Check Now")
                                            .tooltip("Check GitHub Releases for a newer version")
                                            .tone(GridTone::Chrome)
                                            .on_click(move |_, window, cx| {
                                                act(SettingsAction::CheckForUpdates, window, cx)
                                            }),
                                    )
                                })
                                .when_some(
                                    available.as_ref().filter(|_| {
                                        !is_portable
                                            && cfg!(target_os = "windows")
                                            && matches!(update_state, UpdateState::Available(_))
                                    }),
                                    |el, info| {
                                        let act = on_action.clone();
                                        let lbl =
                                            SharedString::from(format!("Install v{}", info.version));
                                        el.child(
                                            GridBoxedButton::new("settings-install-update")
                                                .h(px(30.0))
                                                .icon(IconName::Download)
                                                .label(lbl)
                                                .tooltip(
                                                    "Download, verify signature, and install silently",
                                                )
                                                .tone(GridTone::Primary)
                                                .on_click(move |_, window, cx| {
                                                    act(
                                                        SettingsAction::InstallUpdate,
                                                        window,
                                                        cx,
                                                    )
                                                }),
                                        )
                                    },
                                )
                                .when_some(available.as_ref(), |el, info| {
                                    let act = on_action.clone();
                                    let url = info.notes_url.clone();
                                    let label = if is_portable || !cfg!(target_os = "windows") {
                                        "Download from GitHub"
                                    } else {
                                        "Release Notes"
                                    };
                                    el.child(
                                        GridBoxedButton::new("settings-release-notes")
                                            .h(px(30.0))
                                            .icon(IconName::Globe)
                                            .label(label)
                                            .tooltip("Open release page in default browser")
                                            .tone(GridTone::Chrome)
                                            .on_click(move |_, window, cx| {
                                                act(
                                                    SettingsAction::OpenReleaseNotes(url.clone()),
                                                    window,
                                                    cx,
                                                )
                                            }),
                                    )
                                }),
                        ),
                ),
            ],
            cx,
        ))
        .child(settings_section(
            "Diagnostics & Storage",
            maintenance_rows,
            cx,
        ))
        .child(settings_section(
            "Factory Reset",
            vec![setting_row(
                "Restore Default Settings",
                "Your download queue and files will not be affected.",
                GridBoxedButton::new("settings-reset-defaults")
                    .h(px(30.0))
                    .icon(IconName::RotateCcw)
                    .label("Restore Defaults")
                    .tone(GridTone::Danger)
                    .on_click(move |_, window, cx| {
                        act_reset(
                            SettingsAction::ResetToDefaults,
                            window,
                            cx,
                        );
                    }),
                cx,
            )],
            cx,
        ))
        .child(settings_section(
            "About",
            vec![
                stacked_row({
                    let palette = cx.chrono().palette;
                    let chrome_text = palette.chrome_text.hsla();
                    let chrome_muted = palette.chrome_muted.hsla();
                    let socials = [
                        ("settings-social-github", "GitHub", "https://github.com/prag-matic"),
                        (
                            "settings-social-linkedin",
                            "LinkedIn",
                            "https://www.linkedin.com/in/prageeth-perera/",
                        ),
                        (
                            "settings-social-instagram",
                            "Instagram",
                            "https://www.instagram.com/pr4g_m4t1c/",
                        ),
                    ];
                    div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_size(TYPE_BODY)
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(chrome_text)
                                                .child("Maintainer"),
                                        )
                                        .child(
                                            div()
                                                .text_size(TYPE_BODY)
                                                .line_height(px(16.0))
                                                .text_color(chrome_muted)
                                                .child("Prageeth Navodya"),
                                        ),
                                )
                                .child(GridBadge::new("prag-matic").tone(BadgeTone::Muted)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .children(socials.into_iter().map(|(id, label, url)| {
                                    let act = on_action.clone();
                                    GridBoxedButton::new(id)
                                        .h(px(28.0))
                                        .icon(IconName::ArrowUpRight)
                                        .label(label)
                                        .tooltip(url)
                                        .tone(GridTone::Chrome)
                                        .on_click(move |_, window, cx| {
                                            act(
                                                SettingsAction::OpenReleaseNotes(url.to_string()),
                                                window,
                                                cx,
                                            );
                                        })
                                })),
                        )
                }),
                setting_row(
                    "Source & License",
                    concat!("Open source under the ", env!("CARGO_PKG_LICENSE"), " License."),
                    GridBoxedButton::new("settings-about-github")
                        .h(px(30.0))
                        .icon(IconName::ArrowUpRight)
                        .label("Star on GitHub")
                        .tooltip("Open prag-matic/posthaze-download-manager on GitHub")
                        .tone(GridTone::Primary)
                        .on_click(move |_, window, cx| {
                            act_github(
                                SettingsAction::OpenReleaseNotes(
                                    "https://github.com/prag-matic/posthaze-download-manager"
                                        .to_string(),
                                ),
                                window,
                                cx,
                            );
                        }),
                    cx,
                ),
            ],
            cx,
        ))
        .into_any_element()
}

fn merge_unique_tokens(existing: &mut Vec<String>, additions: Vec<String>) {
    for token in additions {
        if !existing.iter().any(|cur| cur == &token) {
            existing.push(token);
        }
    }
}

const WORKERS_MIN: f64 = 1.0;
const WORKERS_MAX: f64 = 32.0;
const CONCURRENT_MIN: f64 = 1.0;
const SPEED_LIMIT_MIN: f64 = 0.0;
const SPEED_LIMIT_STEP: f64 = 64.0;
const AUTO_RETRY_MIN: f64 = 0.0;
const AUTO_RETRY_MAX: f64 = 10.0;
const COLLISION_POLICIES: [CollisionPolicy; 3] = [
    CollisionPolicy::Rename,
    CollisionPolicy::Overwrite,
    CollisionPolicy::Ask,
];
#[cfg(test)]
const DOWNLOAD_WORKFLOWS: [DownloadWorkflow; 3] = [
    DownloadWorkflow::Preflight,
    DownloadWorkflow::AutoStart,
    DownloadWorkflow::ProgressWindow,
];
const WORKFLOW_OVERRIDES: [Option<DownloadWorkflow>; 4] = [
    None,
    Some(DownloadWorkflow::Preflight),
    Some(DownloadWorkflow::AutoStart),
    Some(DownloadWorkflow::ProgressWindow),
];
const DELETE_DEFAULT_ACTIONS: [DeleteDefaultAction; 3] = [
    DeleteDefaultAction::Ask,
    DeleteDefaultAction::Remove,
    DeleteDefaultAction::DeleteFile,
];
const TABLE_DENSITIES: [TableDensity; 3] = [
    TableDensity::Compact,
    TableDensity::Standard,
    TableDensity::Comfortable,
];
const ZOOM_PRESETS: [u16; 4] = [90, 100, 110, 125];

fn preset_to_index<T: PartialEq>(presets: &[T], value: &T) -> Option<usize> {
    presets.iter().position(|item| item == value)
}

fn preset_from_index<T: Copy>(presets: &[T], idx: usize) -> Option<T> {
    presets.get(idx).copied()
}

fn zoom_percent_to_index(zoom: u16) -> Option<usize> {
    preset_to_index(&ZOOM_PRESETS, &zoom)
}

fn zoom_percent_from_index(idx: usize) -> Option<u16> {
    preset_from_index(&ZOOM_PRESETS, idx)
}

fn visible_columns_to_indices(speed: bool, eta: bool, segs: bool) -> Vec<usize> {
    let mut indices = Vec::with_capacity(3);
    if speed {
        indices.push(0);
    }
    if eta {
        indices.push(1);
    }
    if segs {
        indices.push(2);
    }
    indices
}

fn visible_columns_from_indices(indices: &[usize]) -> (bool, bool, bool) {
    (
        indices.contains(&0),
        indices.contains(&1),
        indices.contains(&2),
    )
}

fn proxy_mode_label(mode: ProxyMode) -> &'static str {
    match mode {
        ProxyMode::System => "System",
        ProxyMode::None => "Direct",
        ProxyMode::Manual => "Manual",
    }
}

fn mica_fallback_status_note(
    theme_id: &str,
    availability: Result<(), MicaFallbackReason>,
) -> Option<&'static str> {
    if !ThemeCatalog::new().find_theme_preset(theme_id).is_mica {
        return None;
    }
    availability.err().map(MicaFallbackReason::status_note)
}

#[cfg(test)]
mod tests {
    use super::{
        AUTO_RETRY_MAX, AUTO_RETRY_MIN, COLLISION_POLICIES, CONCURRENT_MIN,
        DELETE_DEFAULT_ACTIONS, DOWNLOAD_WORKFLOWS, SPEED_LIMIT_MIN, SettingsDraft, SettingsTab,
        TABLE_DENSITIES, WORKFLOW_OVERRIDES, WORKERS_MAX, WORKERS_MIN, mica_fallback_status_note,
        preset_from_index, preset_to_index, proxy_mode_label, visible_columns_from_indices,
        visible_columns_to_indices, zoom_percent_from_index, zoom_percent_to_index,
    };
    use chronophoto_ui::platform::MicaFallbackReason;
    use posthaze_engine::{DownloadWorkflow, ProxyMode, Settings};

    #[test]
    fn mica_fallback_status_note_only_shows_for_mica_presets_when_unavailable() {
        assert_eq!(
            mica_fallback_status_note("chronophotographic", Err(MicaFallbackReason::UnsupportedOs)),
            None
        );
        assert_eq!(
            mica_fallback_status_note("archival", Err(MicaFallbackReason::TransparencyDisabled)),
            None
        );
        assert_eq!(mica_fallback_status_note("mica-system", Ok(())), None);
        assert_eq!(mica_fallback_status_note("mica-dark", Ok(())), None);
        assert_eq!(mica_fallback_status_note("mica-light", Ok(())), None);

        let all_reasons = [
            MicaFallbackReason::UnsupportedOs,
            MicaFallbackReason::DirectCompositionDisabled,
            MicaFallbackReason::HighContrastActive,
            MicaFallbackReason::TransparencyDisabled,
            MicaFallbackReason::DwmRejected,
        ];
        for reason in all_reasons {
            for mica_id in ["mica-system", "mica-dark", "mica-light"] {
                assert_eq!(
                    mica_fallback_status_note(mica_id, Err(reason)),
                    Some(reason.status_note()),
                    "expected status note for {mica_id} with {reason:?}"
                );
            }
        }
    }

    #[test]
    fn settings_draft_round_trips_workflow_fields_and_presets() {
        let defaults = Settings::default();
        let mut draft = SettingsDraft::from_settings(&defaults);
        assert_eq!(draft.default_workflow, DownloadWorkflow::Preflight);
        assert_eq!(draft.browser_capture_workflow, None);
        assert_eq!(draft.manual_add_workflow, None);
        assert!(!draft.auto_workflow_start_paused);
        assert!(!draft.auto_workflow_focus_main_window);
        assert!(draft.auto_workflow_select_row);
        assert!(!draft.auto_workflow_open_inspector);
        assert!(!draft.progress_window_close_on_complete);

        draft.default_workflow = DownloadWorkflow::AutoStart;
        draft.browser_capture_workflow = Some(DownloadWorkflow::ProgressWindow);
        draft.manual_add_workflow = Some(DownloadWorkflow::Preflight);
        draft.auto_workflow_start_paused = true;
        draft.auto_workflow_focus_main_window = true;
        draft.auto_workflow_select_row = false;
        draft.auto_workflow_open_inspector = true;
        draft.progress_window_close_on_complete = true;
        let parsed = draft.into_settings().expect("valid workflow draft");
        assert_eq!(parsed.default_workflow, DownloadWorkflow::AutoStart);
        assert_eq!(
            parsed.browser_capture_workflow,
            Some(DownloadWorkflow::ProgressWindow)
        );
        assert_eq!(
            parsed.manual_add_workflow,
            Some(DownloadWorkflow::Preflight)
        );
        assert!(parsed.auto_workflow_start_paused);
        assert!(parsed.auto_workflow_focus_main_window);
        assert!(!parsed.auto_workflow_select_row);
        assert!(parsed.auto_workflow_open_inspector);
        assert!(parsed.progress_window_close_on_complete);

        for wf in DOWNLOAD_WORKFLOWS {
            let idx = preset_to_index(&DOWNLOAD_WORKFLOWS, &wf).expect("workflow preset index");
            assert_eq!(preset_from_index(&DOWNLOAD_WORKFLOWS, idx), Some(wf));
        }
        for ov in WORKFLOW_OVERRIDES {
            let idx = preset_to_index(&WORKFLOW_OVERRIDES, &ov).expect("override preset index");
            assert_eq!(preset_from_index(&WORKFLOW_OVERRIDES, idx), Some(ov));
        }
    }

    #[test]
    fn settings_draft_round_trips_and_delegates_validation() {
        let defaults = Settings::default();
        let mut draft = SettingsDraft::from_settings(&defaults);
        draft.workers = "16".to_string();
        draft.concurrent = "4".to_string();
        draft.cmd_args = "   ".to_string();
        draft.ui_close_to_tray = false;
        draft.launch_on_startup = true;
        draft.category_url_rule_precedence = false;
        draft.set_file_time_from_server = true;
        let parsed = draft.into_settings().expect("valid draft");
        assert_eq!(parsed.max_workers, 16);
        assert_eq!(parsed.max_concurrent_downloads, 4);
        assert_eq!(parsed.completion_cmd_args, "%path%");
        assert!(!parsed.ui_close_to_tray);
        assert!(parsed.launch_on_startup);
        assert!(!parsed.category_url_rule_precedence);
        assert!(parsed.set_file_time_from_server);

        let mut bad_workers = SettingsDraft::from_settings(&defaults);
        bad_workers.workers = "33".to_string();
        assert!(bad_workers.into_settings().is_err());

        let mut bad_concurrent = SettingsDraft::from_settings(&defaults);
        bad_concurrent.concurrent = "0".to_string();
        assert!(bad_concurrent.into_settings().is_err());

        let mut bad_proxy = SettingsDraft::from_settings(&defaults);
        bad_proxy.proxy_mode = ProxyMode::Manual;
        bad_proxy.proxy_url = "   ".to_string();
        assert!(bad_proxy.into_settings().is_err());

        let mut bad_cmd = SettingsDraft::from_settings(&defaults);
        bad_cmd.completion_cmd_enabled = true;
        bad_cmd.cmd_path = "".to_string();
        assert!(bad_cmd.into_settings().is_err());

        let mut bad_dir = SettingsDraft::from_settings(&defaults);
        bad_dir.dir = "   ".to_string();
        assert!(bad_dir.into_settings().is_err());

        let mut bad_retry = SettingsDraft::from_settings(&defaults);
        bad_retry.auto_retry = "11".to_string();
        assert!(bad_retry.into_settings().is_err());

        let mut bad_speed = SettingsDraft::from_settings(&defaults);
        bad_speed.speed_limit = "abc".to_string();
        assert!(bad_speed.into_settings().is_err());
    }

    #[test]
    fn settings_controls_mapping_and_bounds() {
        assert_eq!(
            SettingsTab::ALL.map(SettingsTab::label),
            ["General", "Downloads", "Network", "Appearance", "Integrations", "System"]
        );

        for policy in COLLISION_POLICIES {
            let idx = preset_to_index(&COLLISION_POLICIES, &policy).expect("policy preset index");
            assert_eq!(preset_from_index(&COLLISION_POLICIES, idx), Some(policy));
        }
        assert_eq!(preset_from_index(&COLLISION_POLICIES, 99), None);

        for del in DELETE_DEFAULT_ACTIONS {
            let idx = preset_to_index(&DELETE_DEFAULT_ACTIONS, &del)
                .expect("delete default preset index");
            assert_eq!(preset_from_index(&DELETE_DEFAULT_ACTIONS, idx), Some(del));
        }
        assert_eq!(preset_from_index(&DELETE_DEFAULT_ACTIONS, 99), None);

        for density in TABLE_DENSITIES {
            let idx = preset_to_index(&TABLE_DENSITIES, &density).expect("density preset index");
            assert_eq!(preset_from_index(&TABLE_DENSITIES, idx), Some(density));
        }
        assert_eq!(preset_from_index(&TABLE_DENSITIES, 99), None);

        assert_eq!(zoom_percent_to_index(90), Some(0));
        assert_eq!(zoom_percent_to_index(100), Some(1));
        assert_eq!(zoom_percent_to_index(110), Some(2));
        assert_eq!(zoom_percent_to_index(125), Some(3));
        assert_eq!(zoom_percent_to_index(150), None);
        assert_eq!(zoom_percent_from_index(0), Some(90));
        assert_eq!(zoom_percent_from_index(3), Some(125));
        assert_eq!(zoom_percent_from_index(4), None);

        assert_eq!(visible_columns_to_indices(true, false, true), vec![0, 2]);
        assert_eq!(visible_columns_from_indices(&[0, 2]), (true, false, true));
        assert_eq!(visible_columns_from_indices(&[]), (false, false, false));

        assert_eq!(proxy_mode_label(ProxyMode::System), "System");
        assert_eq!(proxy_mode_label(ProxyMode::None), "Direct");
        assert_eq!(proxy_mode_label(ProxyMode::Manual), "Manual");

        assert_eq!(WORKERS_MIN, 1.0);
        assert_eq!(WORKERS_MAX, 32.0);
        assert_eq!(CONCURRENT_MIN, 1.0);
        assert_eq!(SPEED_LIMIT_MIN, 0.0);
        assert_eq!(AUTO_RETRY_MIN, 0.0);
        assert_eq!(AUTO_RETRY_MAX, 10.0);
    }
}
