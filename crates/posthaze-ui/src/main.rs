//! Posthaze Download Manager desktop UI powered by GPUI and GPUI Kit.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod add_url_window;
mod assets;
mod bridge;
mod browser_integration;
mod context_menu;
mod curl_parser;
mod diagnostics;
mod drag_drop;
mod errors;
mod inspector;
mod ipc;
mod modals;
mod motion;
mod notifications;
mod platform_hooks;
mod preflight_window;
mod progress_window;
mod settings_modal;
mod settings_window;
mod sidebar;
mod table;
mod tray;
mod updater;
mod view_model;
mod workflow;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chronophoto_ui::ChronoToastExt as _;
use chronophoto_ui::components::actions::GridCellButton;
use chronophoto_ui::components::indicators::{AlertBanner, GridStatusDot};
use chronophoto_ui::components::layout::{
    BrandPlate, PaneBay, PaneBayTone, PanePlate, PanePlateTone, SashAxis, SplitSash, StatusBar,
    WindowTitleBar,
};
use chronophoto_ui::components::shared::{AlertTone, CellBorder, GridTone};
use chronophoto_ui::palette::ThemeBackdrop;
use chronophoto_ui::platform::{
    observe_window_backdrop_sync, spawn_mica_preference_listener, sync_theme_and_backdrops,
};
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::TYPE_MICRO;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, Theme, TitleBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use posthaze_engine::{
    DeleteDefaultAction, DeleteFileMode, DownloadId, DownloadRequest, DownloadState, EngineEvent,
    SegmentProgress, WorkflowSource, default_db_path, default_logs_dir,
};

use crate::assets::{BRAND_LOGO_SVG, PosthazeAssets};
use crate::bridge::{EngineBridge, EngineCommand, EngineSnapshot};
use crate::context_menu::ContextMenuAction;
use crate::curl_parser::parse_url_or_curl;
use crate::inspector::{InspectorCallbacks, render_inspector};
use crate::modals::{
    ConfirmAction, FileOpModalState, render_confirm_modal, render_file_op_modal,
};
use crate::motion::DownloadMotion;
use crate::notifications::{
    InAppToastSpec, ToastActivation, ToastDispatcher, ToastRequest, browser_capture_toast,
    checksum_copied_toast, clipboard_empty_toast, init_toast_notifications, integrity_result_toast,
    settings_saved_toast, update_available_toast, update_up_to_date_toast,
};
use crate::platform_hooks::{
    TaskbarProgressState, hide_window_to_tray, is_window_visible, open_file_in_shell,
    open_folder_in_shell, set_keep_system_awake, set_process_eco_qos, show_window_from_tray,
    spawn_completion_hook, sync_taskbar_progress, sync_windows_startup_registry,
};
use crate::add_url_window::{AddUrlWindow, AddUrlWindowHandle};
use crate::preflight_window::PreflightWindow;
use crate::progress_window::{
    DownloadProgressWindow, ProgressWindowHandle, ProgressWindowRegistry, RegistryLookup,
};
use crate::settings_modal::SettingsTab;
use crate::settings_window::{SettingsWindow, SettingsWindowHandle};
use crate::updater::UpdateState;
use crate::view_model::{
    COLLAPSED_INSPECTOR_HEIGHT, DEFAULT_INSPECTOR_HEIGHT,
    DEFAULT_SIDEBAR_WIDTH, FilterTab, INSPECTOR_MAGNETIC_SNAP_RADIUS, InspectorTab, KeyboardAction,
    KeyboardContext, PrimaryDownloadAction, QueueController, RAIL_SIDEBAR_WIDTH, SortColumn,
    SortDirection, ToastEvent, UiEffect, apply_magnetic_detent, compute_layout_profile, compute_status_bar_telemetry,
    derive_display_filename, resolve_inspector_drag, resolve_keyboard_action, resolve_sidebar_drag,
};
use crate::workflow::{
    WorkflowRoute, build_skip_probe_preflight_info, resolve_auto_start_plan, resolve_workflow_route,
};

fn push_toast_to_window(
    window_handle: AnyWindowHandle,
    cx: &mut App,
    item: chronophoto_ui::components::feedback::ToastItem,
) {
    let _ = cx.update_window(window_handle, |_, window, cx| {
        cx.push_toast(window, item);
    });
}

/// Resolves the active `(theme_id, accent_override)` pair, preferring an open
/// Settings live-preview draft over persisted `Settings`.
fn resolve_active_theme_selection(
    draft: Option<(&str, Option<&str>)>,
    saved_theme: &str,
    saved_accent: Option<&str>,
) -> (String, Option<String>) {
    if let Some((draft_theme, draft_accent)) = draft {
        (draft_theme.to_string(), draft_accent.map(str::to_string))
    } else {
        (saved_theme.to_string(), saved_accent.map(str::to_string))
    }
}

fn main() {
    diagnostics::init_diagnostics(default_logs_dir());
    let start_minimized = std::env::args().any(|arg| arg == "--minimized");
    if ipc::try_connect_existing_instance(!start_minimized) {
        return;
    }
    let bridge = EngineBridge::open(default_db_path()).expect("failed to initialize engine");
    let initial_settings = bridge.load_settings_sync().unwrap_or_default();

    gpui_kit::application()
        .with_assets(PosthazeAssets)
        .run(move |cx| {
            chronophoto_ui::init(cx);
            let initial_palette = sync_theme_and_backdrops(
                &initial_settings.ui_theme,
                initial_settings.ui_accent_override.as_deref(),
                cx,
            );

            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1020.0), px(640.0)),
                    cx,
                ))),
                window_background: initial_palette.backdrop.to_window_background(),
                show: !start_minimized,
                focus: !start_minimized,
                window_min_size: Some(size(px(1020.0), px(640.0))),
                ..WindowTitleBar::window_options()
            };

            let bridge_for_win = bridge.clone();
            let startup_settings = initial_settings.clone();
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                let view = cx.new(|cx| {
                    PosthazeApp::new(
                        bridge_for_win,
                        startup_settings,
                        start_minimized,
                        window,
                        cx,
                    )
                });
                cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
            })
            .expect("failed to open Posthaze window");

            // Now that the main window exists, apply Win32 DWM attributes and
            // reconcile against the real OS WindowAppearance before frame 1 paints.
            sync_theme_and_backdrops(
                &initial_settings.ui_theme,
                initial_settings.ui_accent_override.as_deref(),
                cx,
            );
        });
}

#[derive(Clone, Copy)]
enum ActiveResize {
    Sidebar { start_x: Pixels, start_width: f32 },
    Inspector { start_y: Pixels, start_height: f32 },
}

pub(crate) struct PendingFileDrag {
    pub(crate) start_pos: Point<Pixels>,
    pub(crate) paths: Vec<PathBuf>,
}

pub(crate) struct PosthazeApp {
    bridge: EngineBridge,
    window_handle: AnyWindowHandle,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) url_input: Entity<InputState>,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) queue: QueueController,
    pub(crate) filter: FilterTab,
    pub(crate) category_filter: Option<String>,
    pub(crate) category_filter_dropdown_open: bool,
    pub(crate) sort_col: SortColumn,
    pub(crate) sort_dir: SortDirection,
    status_banner: Option<String>,
    add_url_window: Option<AddUrlWindowHandle>,
    settings_window: Option<SettingsWindowHandle>,
    progress_windows: ProgressWindowRegistry<ProgressWindowHandle>,
    settings_theme_preview: Option<(String, Option<String>)>,
    confirm_modal: Option<ConfirmAction>,
    file_op_modal: Option<FileOpModalState>,
    next_probe_cascade: usize,
    pub(crate) sidebar_width: f32,
    pub(crate) sidebar_collapsed: bool,
    pub(crate) inspector_height: f32,
    pub(crate) inspector_collapsed: bool,
    pub(crate) inspector_tab: InspectorTab,
    active_resize: Option<ActiveResize>,
    last_resize_notify: Option<Instant>,
    resize_notify_pending: bool,
    pub(crate) pending_file_drag: Option<PendingFileDrag>,
    pub(crate) motion: DownloadMotion,
    motion_loop_running: bool,
    startup_layout_applied: bool,
    pub(crate) table_scroll_handle: UniformListScrollHandle,
    refresh_in_flight: bool,
    refresh_pending: bool,
    last_progress_notify: Instant,
    quitting: bool,
    window_hidden: bool,
    eco_qos_active: bool,
    keep_awake_active: bool,
    last_taskbar_state: Option<TaskbarProgressState>,
    last_taskbar_sync: Instant,
    last_applied_theme: Option<(String, Option<String>)>,
    last_zoom_percent: Option<u16>,
    _tray_handle: Option<tray::TrayHandle>,
    toast_dispatcher: ToastDispatcher,
    _appearance_subscription: Subscription,
    update_state: UpdateState,
    is_portable: bool,
    update_timer_started: bool,
}

impl PosthazeApp {
    fn new(
        bridge: EngineBridge,
        initial_settings: posthaze_engine::Settings,
        start_minimized: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Paste or enter URL")
        });
        url_input.update(cx, |state, cx| {
            state.focus(window, cx);
        });

        cx.subscribe_in(&url_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit_url_from_input(window, cx);
            }
        })
        .detach();

        let search_input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&search_input, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(
                ev,
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur
            ) {
                cx.notify();
            }
        })
        .detach();

        let appearance_entity = cx.entity().downgrade();
        let _appearance_subscription = observe_window_backdrop_sync(window, move |cx| {
            appearance_entity
                .update(cx, |app, _| app.active_theme_selection())
                .ok()
        });

        let initial_theme_key = (
            initial_settings.ui_theme.clone(),
            initial_settings.ui_accent_override.clone(),
        );
        let queue = QueueController::with_settings(initial_settings);
        let (toast_dispatcher, toast_rx) = init_toast_notifications();

        let mut app = Self {
            bridge,
            window_handle: window.window_handle(),
            focus_handle: cx.focus_handle(),
            url_input,
            search_input,
            queue,
            filter: FilterTab::All,
            category_filter: None,
            category_filter_dropdown_open: false,
            sort_col: SortColumn::CreatedAt,
            sort_dir: SortDirection::Descending,
            status_banner: None,
            add_url_window: None,
            settings_window: None,
            progress_windows: ProgressWindowRegistry::default(),
            settings_theme_preview: None,
            confirm_modal: None,
            file_op_modal: None,
            next_probe_cascade: 0,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            sidebar_collapsed: true,
            inspector_height: DEFAULT_INSPECTOR_HEIGHT,
            inspector_collapsed: true,
            inspector_tab: InspectorTab::Telemetry,
            active_resize: None,
            last_resize_notify: None,
            resize_notify_pending: false,
            pending_file_drag: None,
            motion: DownloadMotion::default(),
            motion_loop_running: false,
            startup_layout_applied: false,
            table_scroll_handle: UniformListScrollHandle::new(),
            refresh_in_flight: false,
            refresh_pending: false,
            last_progress_notify: Instant::now(),
            quitting: false,
            window_hidden: start_minimized,
            eco_qos_active: false,
            keep_awake_active: false,
            last_taskbar_state: None,
            last_taskbar_sync: Instant::now(),
            last_applied_theme: Some(initial_theme_key),
            last_zoom_percent: None,
            _tray_handle: None,
            toast_dispatcher,
            _appearance_subscription,
            update_state: UpdateState::Idle,
            is_portable: updater::is_current_install_portable(),
            update_timer_started: false,
        };
        if let Some((tray_handle, tray_rx)) = tray::init_tray() {
            app._tray_handle = Some(tray_handle);
            app.start_tray_listener(tray_rx, cx);
        }
        app.start_toast_listener(toast_rx, cx);
        let close_entity = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let hide_to_tray = close_entity
                .update(cx, |app, cx| {
                    let should_hide = !app.quitting && app.queue.settings.ui_close_to_tray;
                    if should_hide {
                        app.set_window_hidden(true, cx);
                    }
                    should_hide
                })
                .unwrap_or(false);
            if hide_to_tray {
                hide_window_to_tray(window);
                return false;
            }
            true
        });

        drag_drop::install_drag_subclass(window);
        app.refresh_from_engine(cx);
        app.start_event_listener(cx);
        app.start_ipc_listener(cx);
        app.start_mica_preference_listener(cx);
        app
    }

    pub(crate) fn active_theme_selection(&self) -> (String, Option<String>) {
        let draft = self
            .settings_theme_preview
            .as_ref()
            .map(|(theme, accent)| (theme.as_str(), accent.as_deref()));
        resolve_active_theme_selection(
            draft,
            &self.queue.settings.ui_theme,
            self.queue.settings.ui_accent_override.as_deref(),
        )
    }

    pub(crate) fn set_settings_theme_preview(&mut self, preview: Option<(String, Option<String>)>) {
        self.settings_theme_preview = preview;
    }

    pub(crate) fn clear_settings_window(&mut self) {
        self.settings_window = None;
    }

    fn start_mica_preference_listener(&self, cx: &mut Context<Self>) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        spawn_mica_preference_listener(move || {
            let _ = tx.send(());
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while rx.recv().await.is_some() {
                while rx.try_recv().is_ok() {}
                let _ = this.update(cx, |app, cx| {
                    let (theme_id, accent_override) = app.active_theme_selection();
                    sync_theme_and_backdrops(&theme_id, accent_override.as_deref(), cx);
                    if let Some(tray) = app._tray_handle.as_mut() {
                        tray.sync_system_theme();
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn sync_eco_qos(&mut self) {
        let has_active_transfers = self.queue.records.iter().any(|r| {
            let state = self
                .queue
                .live_map
                .get(&r.id)
                .map_or(r.state, |s| s.state);
            matches!(state, DownloadState::Active | DownloadState::Probing)
        }) || self
            .queue
            .live_map
            .values()
            .any(|s| matches!(s.state, DownloadState::Active | DownloadState::Probing));
        if self.keep_awake_active != has_active_transfers {
            self.keep_awake_active = has_active_transfers;
            set_keep_system_awake(has_active_transfers);
        }
        let want_eco = self.window_hidden && !has_active_transfers;
        if self.eco_qos_active != want_eco {
            self.eco_qos_active = want_eco;
            set_process_eco_qos(want_eco);
        }
    }

    fn sync_taskbar_if_needed(&mut self, window: &Window) {
        let desired = self.queue.taskbar_progress_state();
        let kind_changed = match (self.last_taskbar_state, desired) {
            (None, _) => true,
            (Some(TaskbarProgressState::None), TaskbarProgressState::None) => false,
            (Some(TaskbarProgressState::Indeterminate), TaskbarProgressState::Indeterminate) => {
                false
            }
            (
                Some(TaskbarProgressState::Normal { .. }),
                TaskbarProgressState::Normal { .. },
            ) => false,
            _ => true,
        };
        let now = Instant::now();
        if kind_changed
            || (self.last_taskbar_state != Some(desired)
                && now.duration_since(self.last_taskbar_sync) >= Duration::from_millis(100))
        {
            self.last_taskbar_state = Some(desired);
            self.last_taskbar_sync = now;
            sync_taskbar_progress(window, desired);
        }
    }

    fn set_window_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if self.window_hidden == hidden {
            return;
        }
        self.window_hidden = hidden;
        self.sync_eco_qos();
        if !hidden {
            self.motion.snap_to_live(&self.queue.live_map);
            cx.notify();
        }
    }

    fn apply_snapshot(&mut self, snapshot: EngineSnapshot, cx: &mut Context<Self>) {
        let effect = self.queue.apply_snapshot(snapshot);
        self.sync_eco_qos();
        let existing: std::collections::HashSet<&DownloadId> =
            self.queue.records.iter().map(|r| &r.id).collect();
        self.motion.prune_missing(&existing);
        if !self.startup_layout_applied {
            self.startup_layout_applied = true;
            if self.queue.settings.ui_start_sidebar_collapsed {
                self.sidebar_collapsed = true;
            }
            if self.queue.settings.auto_check_updates {
                self.check_for_updates(true, cx);
            }
            if !self.update_timer_started {
                self.update_timer_started = true;
                self.start_update_timer(cx);
            }
        }
        let selection = self.active_theme_selection();
        if self.last_applied_theme.as_ref() != Some(&selection) {
            self.last_applied_theme = Some(selection.clone());
            sync_theme_and_backdrops(&selection.0, selection.1.as_deref(), cx);
        }
        if let Some(effect) = effect {
            self.execute_ui_effects(vec![effect], cx);
        }
        if !self.window_hidden {
            cx.notify();
        }
    }

    pub(crate) fn notify_toast(&self, req: ToastRequest) {
        self.toast_dispatcher.show(req);
    }

    pub(crate) fn push_in_app_toast(&self, spec: InAppToastSpec, cx: &mut App) {
        push_toast_to_window(self.window_handle, cx, spec.into_toast_item());
    }

    fn dispatch_hydrated_download_toast(
        &self,
        is_completed: bool,
        id: DownloadId,
        filename: String,
        output_path: Option<PathBuf>,
        total_bytes: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let make_request = move |id: DownloadId,
                                 filename: String,
                                 output_path: Option<PathBuf>,
                                 total_bytes: Option<u64>| {
            if is_completed {
                ToastRequest::Completed {
                    id,
                    filename,
                    output_path,
                    total_bytes,
                }
            } else {
                ToastRequest::Started {
                    id,
                    filename,
                    output_path,
                    total_bytes,
                }
            }
        };

        if output_path.is_some() && filename != "Download" {
            self.toast_dispatcher
                .show(make_request(id, filename, output_path, total_bytes));
            return;
        }

        let rx = self.bridge.load_download(id.clone());
        cx.spawn(async move |this, cx| {
            let fetched = rx.await.ok().and_then(Result::ok).flatten();
            let _ = this.update(cx, |app, _| {
                let (resolved_name, resolved_path, resolved_bytes) = if let Some(rec) = fetched {
                    (
                        derive_display_filename(&rec),
                        rec.output_path.or(output_path),
                        rec.content_length.filter(|b| *b > 0).or(total_bytes),
                    )
                } else {
                    (filename, output_path, total_bytes)
                };
                app.toast_dispatcher.show(make_request(
                    id,
                    resolved_name,
                    resolved_path,
                    resolved_bytes,
                ));
            });
        })
        .detach();
    }

    fn execute_ui_effects(&mut self, effects: Vec<UiEffect>, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                UiEffect::RefreshFromEngine => self.refresh_from_engine(cx),
                UiEffect::ResumeDownload(id) => self.resume_download(id, cx),
                UiEffect::ShowToast(event) => match event {
                    ToastEvent::Started {
                        id,
                        filename,
                        output_path,
                        total_bytes,
                    } => {
                        self.dispatch_hydrated_download_toast(
                            false,
                            id,
                            filename,
                            output_path,
                            total_bytes,
                            cx,
                        );
                    }
                    ToastEvent::Completed {
                        id,
                        filename,
                        output_path,
                        total_bytes,
                    } => {
                        self.dispatch_hydrated_download_toast(
                            true,
                            id,
                            filename,
                            output_path,
                            total_bytes,
                            cx,
                        );
                    }
                    ToastEvent::Failed {
                        id,
                        filename,
                        error,
                        failure_kind,
                        resumable,
                    } => {
                        let reason = error
                            .as_deref()
                            .map(|msg| {
                                crate::errors::describe_error(
                                    msg,
                                    failure_kind
                                        == Some(posthaze_engine::FailureKind::ResourceChanged),
                                )
                                .headline
                                .to_string()
                            })
                            .unwrap_or_else(|| "Transfer stopped with an error.".to_string());
                        self.toast_dispatcher.show(ToastRequest::Failed {
                            id,
                            filename,
                            reason,
                            resumable,
                        });
                    }
                },
                UiEffect::RunCompletionHook { path } => spawn_completion_hook(
                    &self.queue.settings.completion_cmd_path,
                    &self.queue.settings.completion_cmd_args,
                    &path,
                ),
                UiEffect::LoadSegments(id) => self.load_segments_for(id, cx),
            }
        }
    }

    fn refresh_from_engine(&mut self, cx: &mut Context<Self>) {
        if self.refresh_in_flight {
            self.refresh_pending = true;
            return;
        }
        self.refresh_in_flight = true;
        self.refresh_pending = false;
        let rx = self.bridge.load_snapshot();
        cx.spawn(async move |this, cx| {
            let res = rx.await;
            let _ = this.update(cx, |app, cx| {
                app.refresh_in_flight = false;
                if let Ok(Ok(snapshot)) = res {
                    app.apply_snapshot(snapshot, cx);
                }
                if app.refresh_pending {
                    app.refresh_from_engine(cx);
                }
            });
        })
        .detach();
    }

    fn load_segments_for(&self, id: DownloadId, cx: &mut Context<Self>) {
        let rx = self.bridge.load_segments(id);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok((id, segs))) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    app.queue.insert_persisted_segments(id.clone(), segs);
                    app.notify_progress_window(&id, cx);
                    if !app.window_hidden {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn start_toast_listener(
        &self,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<ToastActivation>,
        cx: &mut Context<Self>,
    ) {
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            while let Some(act) = rx.recv().await {
                let restore_main = matches!(
                    act,
                    ToastActivation::OpenApp
                        | ToastActivation::OpenDownload(_)
                        | ToastActivation::RetryDownload(_)
                        | ToastActivation::OpenUpdates
                );
                if restore_main {
                    let _ = cx.update_window(window_handle, |_, window, cx| {
                        let palette = cx.chrono().palette;
                        show_window_from_tray(window, palette.backdrop, palette.tone);
                    });
                }
                let _ = this.update(cx, |app, cx| match act {
                    ToastActivation::OpenApp => {
                        app.set_window_hidden(false, cx);
                    }
                    ToastActivation::OpenDownload(id) => {
                        app.set_window_hidden(false, cx);
                        app.select_and_reveal_download(id, cx);
                        cx.notify();
                    }
                    ToastActivation::OpenFile(path) => {
                        app.run_shell_open(move || open_file_in_shell(&path), cx);
                    }
                    ToastActivation::ShowInFolder(path) => {
                        app.run_shell_open(move || open_folder_in_shell(&path), cx);
                    }
                    ToastActivation::RetryDownload(id) => {
                        app.set_window_hidden(false, cx);
                        app.select_and_reveal_download(id.clone(), cx);
                        app.resume_download(id, cx);
                        cx.notify();
                    }
                    ToastActivation::OpenUpdates => {
                        app.set_window_hidden(false, cx);
                        app.open_settings_window(SettingsTab::System, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn start_tray_listener(
        &self,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<tray::TrayAction>,
        cx: &mut Context<Self>,
    ) {
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            while let Some(action) = rx.recv().await {
                match action {
                    tray::TrayAction::ToggleShowHide => {
                        let hid = cx
                            .update_window(window_handle, |_, window, cx| {
                                if is_window_visible(window) && window.is_window_active() {
                                    hide_window_to_tray(window);
                                    true
                                } else {
                                    let palette = cx.chrono().palette;
                                    show_window_from_tray(window, palette.backdrop, palette.tone);
                                    false
                                }
                            })
                            .unwrap_or(false);
                        let _ = this.update(cx, |app, cx| {
                            app.set_window_hidden(hid, cx);
                        });
                    }
                    tray::TrayAction::OpenSettings => {
                        let _ = this.update(cx, |app, cx| {
                            app.open_settings_window(SettingsTab::General, cx);
                        });
                    }
                    tray::TrayAction::PauseAll => {
                        let _ = this.update(cx, |app, cx| {
                            app.pause_all(cx);
                        });
                    }
                    tray::TrayAction::Quit => {
                        let _ = this.update(cx, |app, cx| {
                            app.quitting = true;
                            cx.quit();
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn start_ipc_listener(&self, cx: &mut Context<Self>) {
        let mut rx = ipc::start_named_pipe_server(self.bridge.runtime());
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            while let Some(cmd) = rx.recv().await {
                match cmd {
                    ipc::PipeCommand::ShowMainWindow => {
                        let _ = cx.update_window(window_handle, |_, window, cx| {
                            let palette = cx.chrono().palette;
                            show_window_from_tray(window, palette.backdrop, palette.tone);
                        });
                        let _ = this.update(cx, |app, cx| {
                            app.set_window_hidden(false, cx);
                        });
                    }
                    ipc::PipeCommand::Enqueue(req) => {
                        let main_app = this.clone();
                        cx.update(|cx| {
                            let target_label = req
                                .filename
                                .clone()
                                .unwrap_or_else(|| req.url.clone());
                            push_toast_to_window(
                                window_handle,
                                cx,
                                browser_capture_toast(&target_label).into_toast_item(),
                            );
                            let hints = preflight_window::PreflightHints {
                                filename: req.filename,
                                total_bytes: req.total_bytes.filter(|b| *b > 0),
                                single_stream: req.single_stream,
                                skip_probe: req.skip_probe,
                                original_url: req.original_url,
                                source_page_url: req.source_page_url,
                            };
                            let _ = main_app.update(cx, |app, cx| {
                                app.dispatch_url_with_workflow(
                                    WorkflowSource::BrowserCapture,
                                    req.url,
                                    req.headers,
                                    hints,
                                    window_handle,
                                    cx,
                                );
                            });
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn start_event_listener(&self, cx: &mut Context<Self>) {
        let mut events = self.bridge.subscribe_events();
        cx.spawn(async move |this, cx| {
            loop {
                match events.recv().await {
                    Ok(EngineEvent::ProgressUpdated { id, snapshot }) => {
                        let _ = this.update(cx, |app, cx| {
                            if app.window_hidden {
                                app.queue.on_progress_updated(id.clone(), snapshot);
                                app.notify_progress_window(&id, cx);
                                return;
                            }
                            let now = Instant::now();
                            if app.motion.on_progress(&id, &snapshot, now) {
                                app.ensure_motion_loop(cx);
                            }
                            app.queue.on_progress_updated(id.clone(), snapshot);
                            app.notify_progress_window(&id, cx);
                            if !app.motion_loop_running
                                && now.duration_since(app.last_progress_notify)
                                    >= Duration::from_millis(33)
                            {
                                app.last_progress_notify = now;
                                cx.notify();
                            }
                        });
                    }
                    Ok(EngineEvent::StateChanged {
                        id,
                        state,
                        error,
                        failure_kind,
                    }) => {
                        let _ = this.update(cx, |app, cx| {
                            let total_bytes = app
                                .queue
                                .records
                                .iter()
                                .find(|r| r.id == id)
                                .and_then(|r| r.content_length);
                            if !app.window_hidden
                                && app
                                    .motion
                                    .on_state_changed(&id, state, total_bytes, Instant::now())
                            {
                                app.ensure_motion_loop(cx);
                            } else if app.window_hidden
                                && matches!(
                                    state,
                                    DownloadState::Cancelled
                                        | DownloadState::Paused
                                        | DownloadState::Failed
                                )
                            {
                                app.motion
                                    .on_state_changed(&id, state, total_bytes, Instant::now());
                            }
                            let win_active = if app.window_hidden {
                                false
                            } else {
                                cx.update_window(app.window_handle, |_, w, _| w.is_window_active())
                                    .unwrap_or(false)
                            };
                            let effects = app.queue.on_engine_event(
                                EngineEvent::StateChanged {
                                    id: id.clone(),
                                    state,
                                    error,
                                    failure_kind,
                                },
                                win_active,
                            );
                            app.notify_progress_window(&id, cx);
                            app.sync_eco_qos();
                            app.execute_ui_effects(effects, cx);
                        });
                    }
                    Ok(
                        event @ (EngineEvent::QueueUpdated
                        | EngineEvent::SettingsUpdated(_)
                        | EngineEvent::CategoriesUpdated(_)),
                    ) => {
                        let _ = this.update(cx, |app, cx| {
                            if let EngineEvent::CategoriesUpdated(ref cats) = event
                                && let Some(win_ref) = &app.settings_window
                            {
                                let updated = cats.clone();
                                let _ = win_ref.entity.update(cx, |win, cx| {
                                    win.sync_categories(updated, cx);
                                });
                            }
                            let effects = app.queue.on_engine_event(event, false);
                            app.notify_all_progress_windows(cx);
                            app.execute_ui_effects(effects, cx);
                            if !app.window_hidden {
                                cx.notify();
                            }
                        });
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let _ = this.update(cx, |app, cx| {
                            app.refresh_from_engine(cx);
                        });
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        })
        .detach();
    }

    fn ensure_motion_loop(&mut self, cx: &mut Context<Self>) {
        if self.motion_loop_running || self.window_hidden {
            return;
        }
        self.motion_loop_running = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.window_hidden {
                            app.motion_loop_running = false;
                            return false;
                        }
                        if let Some(expected_y) = app.motion.current_table_scroll() {
                            let actual_y = {
                                let inner = app.table_scroll_handle.0.borrow();
                                -f32::from(inner.base_handle.offset().y)
                            };
                            if (actual_y - expected_y).abs() > 2.5 {
                                app.motion.clear_table_scroll();
                            }
                        }
                        let active = app.motion.step(Instant::now());
                        let next_y = app.motion.take_table_scroll_y();
                        if let Some(y) = next_y {
                            let inner = app.table_scroll_handle.0.borrow_mut();
                            let cur = inner.base_handle.offset();
                            inner.base_handle.set_offset(point(cur.x, px(-y)));
                        }
                        if active || next_y.is_some() {
                            cx.notify();
                        }
                        if !active {
                            app.motion_loop_running = false;
                        }
                        active
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn notify_resize_frame(&mut self, force_immediate: bool, cx: &mut Context<Self>) {
        const FRAME_INTERVAL: Duration = Duration::from_millis(16);
        let now = Instant::now();
        let elapsed = self
            .last_resize_notify
            .map(|prev| now.saturating_duration_since(prev));

        if force_immediate || elapsed.is_none_or(|dt| dt >= FRAME_INTERVAL) {
            self.last_resize_notify = Some(now);
            self.resize_notify_pending = false;
            cx.notify();
            return;
        }

        if self.resize_notify_pending {
            return;
        }
        self.resize_notify_pending = true;
        let wait = FRAME_INTERVAL.saturating_sub(elapsed.unwrap_or(Duration::ZERO));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |app, cx| {
                if !app.resize_notify_pending {
                    return;
                }
                app.resize_notify_pending = false;
                app.last_resize_notify = Some(Instant::now());
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_url_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.url_input.read(cx).value().to_string();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let parsed = parse_url_or_curl(trimmed);
        if !parsed.headers.is_empty() {
            let clean_url = parsed.url.clone();
            self.url_input.update(cx, |state, cx| {
                state.set_value(clean_url, window, cx);
            });
        }
        self.begin_probe(parsed.url, parsed.headers, window, cx);
    }

    fn paste_and_probe_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(text) = item.text()
        {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let parsed = parse_url_or_curl(trimmed);
                let clean_url = parsed.url.clone();
                self.url_input.update(cx, |state, cx| {
                    state.set_value(clean_url, window, cx);
                });
                self.begin_probe(parsed.url, parsed.headers, window, cx);
                return;
            }
        }
        cx.push_toast(window, clipboard_empty_toast().into_toast_item());
        cx.notify();
    }

    fn begin_probe(
        &mut self,
        url: String,
        headers: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status_banner = None;
        let main_window = window.window_handle();
        self.dispatch_url_with_workflow(
            WorkflowSource::ManualAdd,
            url,
            headers,
            preflight_window::PreflightHints::default(),
            main_window,
            cx,
        );
        self.url_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
        cx.notify();
    }

    fn dispatch_url_with_workflow(
        &mut self,
        source: WorkflowSource,
        url: String,
        headers: Vec<(String, String)>,
        hints: preflight_window::PreflightHints,
        main_window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let route = resolve_workflow_route(&self.queue.settings, source);
        let cascade_idx = self.next_probe_cascade;
        self.next_probe_cascade = self.next_probe_cascade.wrapping_add(1);
        let bridge = self.bridge.clone();
        let settings = self.queue.settings.clone();
        let categories = self.queue.categories.clone();
        let main_app = cx.entity().downgrade();

        match route {
            WorkflowRoute::Preflight {
                open_progress_window_on_start,
            } => {
                PreflightWindow::open(
                    bridge,
                    settings,
                    categories,
                    url,
                    headers,
                    hints,
                    open_progress_window_on_start,
                    main_window,
                    main_app,
                    cascade_idx,
                    cx,
                );
            }
            WorkflowRoute::AutoStart => {
                self.dispatch_auto_start_workflow(url, headers, hints, main_window, cx);
            }
        }
    }

    pub(crate) fn open_progress_window(&mut self, id: DownloadId, cx: &mut Context<Self>) {
        if let RegistryLookup::Existing(handle) = self.progress_windows.begin_open(&id) {
            let activated = handle
                .window
                .update(cx, |_, window, _| {
                    window.activate_window();
                })
                .is_ok();
            if activated {
                return;
            }
            self.progress_windows.remove(&id);
        }

        let RegistryLookup::New { cascade_idx } = self.progress_windows.begin_open(&id) else {
            return;
        };
        self.load_segments_for(id.clone(), cx);
        if let Some(handle) =
            DownloadProgressWindow::open(id.clone(), cascade_idx, cx.entity().downgrade(), cx)
        {
            self.progress_windows.insert(id, handle);
        }
    }

    pub(crate) fn remove_progress_window(&mut self, id: &DownloadId) {
        self.progress_windows.remove(id);
    }

    fn notify_progress_window(&self, id: &DownloadId, cx: &mut App) {
        if let Some(handle) = self.progress_windows.get(id) {
            let completed_path = self
                .queue
                .row_by_id(id)
                .filter(|r| r.state == DownloadState::Completed)
                .map(|r| r.output_path.clone());
            if let Some(output_path) = completed_path {
                let entity = handle.entity.clone();
                let _ = handle.window.update(cx, |_, window, cx| {
                    let _ = entity.update(cx, |win, cx| {
                        win.apply_completion_check(
                            DownloadState::Completed,
                            output_path,
                            window,
                            cx,
                        );
                        cx.notify();
                    });
                });
            } else {
                let _ = handle.entity.update(cx, |_, cx| {
                    cx.notify();
                });
            }
        }
    }

    fn notify_all_progress_windows(&self, cx: &mut App) {
        for (_, handle) in self.progress_windows.iter() {
            let _ = handle.entity.update(cx, |_, cx| {
                cx.notify();
            });
        }
    }

    fn dispatch_auto_start_workflow(
        &mut self,
        url: String,
        headers: Vec<(String, String)>,
        hints: preflight_window::PreflightHints,
        main_window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let bridge = self.bridge.clone();
        let settings = self.queue.settings.clone();
        let categories = self.queue.categories.clone();

        cx.spawn(async move |this, cx| {
            let info = if hints.skip_probe {
                build_skip_probe_preflight_info(
                    &url,
                    &hints,
                    &settings.default_output_dir,
                    settings.collision_policy,
                )
            } else {
                let probe_res = bridge
                    .probe(
                        url.clone(),
                        settings.default_output_dir.clone(),
                        headers.clone(),
                    )
                    .await;
                match probe_res {
                    Ok(Ok(info)) => info,
                    Ok(Err(err)) => {
                        let _ = this.update(cx, |app, cx| {
                            app.status_banner = Some(format!("Auto-Start probe failed: {err}"));
                            cx.notify();
                        });
                        return;
                    }
                    Err(_) => {
                        let _ = this.update(cx, |app, cx| {
                            app.status_banner =
                                Some("Auto-Start probe worker channel closed.".to_string());
                            cx.notify();
                        });
                        return;
                    }
                }
            };

            let conflict_urls = vec![info.final_url.clone(), info.original_url.clone()];
            let conflict = bridge
                .check_confirm_conflicts(
                    conflict_urls,
                    Some(info.suggested_filename.clone()),
                    info.content_length,
                    None,
                )
                .await
                .ok()
                .and_then(Result::ok);
            let reserved = conflict
                .as_ref()
                .map(|c| c.reserved_paths.as_slice())
                .unwrap_or(&[]);

            let plan = resolve_auto_start_plan(
                info,
                headers,
                &hints,
                &settings,
                &categories,
                reserved,
            );
            let cmd = if plan.start_immediately {
                EngineCommand::Start {
                    request: plan.request,
                }
            } else {
                EngineCommand::EnqueuePaused {
                    request: plan.request,
                }
            };

            let outcome = match bridge.execute(cmd).await {
                Ok(Ok(outcome)) => outcome,
                Ok(Err(err)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.status_banner = Some(err.to_string());
                        cx.notify();
                    });
                    return;
                }
                Err(_) => {
                    let _ = this.update(cx, |app, cx| {
                        app.status_banner = Some("Engine bridge channel closed".to_string());
                        cx.notify();
                    });
                    return;
                }
            };

            if settings.auto_workflow_focus_main_window {
                let _ = cx.update_window(main_window, |_, window, cx| {
                    let palette = cx.chrono().palette;
                    show_window_from_tray(window, palette.backdrop, palette.tone);
                });
            }

            let _ = this.update(cx, |app, cx| {
                if app.queue.settings.auto_workflow_focus_main_window {
                    app.set_window_hidden(false, cx);
                }
                if let Some(id) = outcome.created_id.clone() {
                    let ui_outcome = app
                        .queue
                        .apply_auto_start_ui_options(id.clone(), &mut app.inspector_collapsed);
                    if ui_outcome.selected {
                        app.load_segments_for(id, cx);
                    }
                    if ui_outcome.expanded_inspector {
                        app.motion
                            .animate_inspector(COLLAPSED_INSPECTOR_HEIGHT, app.inspector_height);
                        app.ensure_motion_loop(cx);
                    }
                }
                app.status_banner = None;
                app.apply_snapshot(outcome.snapshot, cx);
            });
        })
        .detach();
    }

    fn dispatch_download_request(
        &mut self,
        req: DownloadRequest,
        start_immediately: bool,
        cx: &mut Context<Self>,
    ) {
        let cmd = if start_immediately {
            EngineCommand::Start { request: req }
        } else {
            EngineCommand::EnqueuePaused { request: req }
        };
        self.run_command_with(cmd, cx, move |app, created_id| {
            if let Some(id) = created_id
                && (start_immediately || app.queue.selected_id.is_none())
            {
                app.queue.select_single(id);
            }
            app.status_banner = None;
        });
    }

    fn restart_fresh_download(&mut self, id: DownloadId, cx: &mut Context<Self>) {
        self.queue.clear_started_notification(&id);
        self.run_command(EngineCommand::RestartFresh(id), cx);
    }

    pub(crate) fn clear_add_url_window(&mut self) {
        self.add_url_window = None;
    }

    pub(crate) fn open_add_url_window(&mut self, cx: &mut Context<Self>) {
        self.open_add_url_window_with(None, cx);
    }

    pub(crate) fn open_add_url_window_with(
        &mut self,
        initial_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(win_ref) = &self.add_url_window
            && win_ref
                .window
                .update(cx, |_, window, cx| {
                    win_ref.entity.update(cx, |win, cx| {
                        if let Some(url) = initial_url.clone() {
                            win.set_url(url, window, cx);
                        } else {
                            win.focus_input(window, cx);
                        }
                    });
                    window.activate_window();
                })
                .is_ok()
        {
            return;
        }
        let handle = AddUrlWindow::open(
            self.queue.settings.ui_theme.clone(),
            self.window_handle,
            cx.entity().downgrade(),
            cx,
        );
        if let (Some(win_ref), Some(url)) = (&handle, initial_url) {
            let _ = win_ref.window.update(cx, |_, window, cx| {
                win_ref.entity.update(cx, |win, cx| {
                    win.set_url(url, window, cx);
                });
            });
        }
        self.add_url_window = handle;
    }

    pub(crate) fn open_settings_window(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        if let Some(win_ref) = &self.settings_window
            && win_ref
                .entity
                .update(cx, |win, cx| {
                    win.select_tab(tab, cx);
                })
                .is_ok()
            && win_ref
                .window
                .update(cx, |_, window, _| {
                    window.activate_window();
                })
                .is_ok()
        {
            return;
        }
        self.settings_window = SettingsWindow::open(
            self.bridge.clone(),
            self.queue.settings.clone(),
            self.queue.categories.clone(),
            self.update_state.clone(),
            self.is_portable,
            tab,
            cx.entity().downgrade(),
            cx,
        );
    }

    fn set_update_state(&mut self, next: UpdateState, cx: &mut Context<Self>) {
        self.update_state = next.clone();
        if let Some(win_ref) = &self.settings_window {
            let entity = win_ref.entity.clone();
            cx.defer(move |cx| {
                let _ = entity.update(cx, |win, cx| {
                    win.set_update_state(next, cx);
                });
            });
        }
        cx.notify();
    }

    pub(crate) fn check_for_updates(&mut self, background: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Installing
        ) {
            return;
        }
        if !background {
            self.set_update_state(UpdateState::Checking, cx);
        }
        let runtime = self.bridge.runtime().clone();
        let client = self.bridge.http_client();
        let (tx, rx) = tokio::sync::oneshot::channel();
        runtime.spawn(async move {
            let res = updater::check_latest_release(&client, env!("CARGO_PKG_VERSION")).await;
            let _ = tx.send(res);
        });
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let is_active = cx
                .update_window(window_handle, |_, window, _| window.is_window_active())
                .unwrap_or(true);
            let _ = this.update(cx, |app, cx| match res {
                Ok(Some(info)) => {
                    let ver = info.version.clone();
                    let was_same = app
                        .update_state
                        .available_release()
                        .is_some_and(|prev| prev.version == ver);
                    app.set_update_state(UpdateState::Available(info), cx);
                    if !was_same {
                        let ver_str = ver.to_string();
                        app.push_in_app_toast(update_available_toast(&ver_str), cx);
                        if !is_active {
                            app.notify_toast(ToastRequest::UpdateAvailable {
                                version: ver_str,
                            });
                        }
                    }
                }
                Ok(None) => {
                    if !background {
                        app.set_update_state(UpdateState::UpToDate, cx);
                        app.push_in_app_toast(update_up_to_date_toast(), cx);
                    }
                }
                Err(err) => {
                    if !background {
                        app.set_update_state(UpdateState::Failed(err), cx);
                    } else {
                        tracing::debug!("background update check skipped/failed: {err}");
                    }
                }
            });
        })
        .detach();
    }

    fn start_update_timer(&mut self, cx: &mut Context<Self>) {
        let runtime = self.bridge.runtime().clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        runtime.spawn(async move {
            loop {
                tokio::time::sleep(updater::AUTO_CHECK_INTERVAL).await;
                if tx.send(()).is_err() {
                    break;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while rx.recv().await.is_some() {
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.queue.settings.auto_check_updates {
                            app.check_for_updates(true, cx);
                        }
                    })
                    .is_ok();
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn install_available_update(&mut self, cx: &mut Context<Self>) {
        if self.is_portable {
            return;
        }
        let Some(info) = self.update_state.available_release().cloned() else {
            return;
        };
        let keys = match updater::embedded_verifying_keys() {
            Ok(keys) => keys,
            Err(err) => {
                self.set_update_state(UpdateState::Failed(err), cx);
                return;
            }
        };
        self.set_update_state(
            UpdateState::Downloading {
                info: info.clone(),
                pct: 0,
            },
            cx,
        );

        let runtime = self.bridge.runtime().clone();
        let client = self.bridge.http_client();
        let (pct_tx, mut pct_rx) = tokio::sync::mpsc::unbounded_channel::<u8>();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        let dl_info = info.clone();
        runtime.spawn(async move {
            let res =
                updater::download_and_verify_update(&client, &dl_info, &keys, move |pct| {
                    let _ = pct_tx.send(pct);
                })
                .await;
            let _ = done_tx.send(res);
        });

        let info_for_pct = info.clone();
        cx.spawn(async move |this, cx| {
            while let Some(pct) = pct_rx.recv().await {
                let ok = this
                    .update(cx, |app, cx| {
                        if matches!(app.update_state, UpdateState::Downloading { .. }) {
                            app.set_update_state(
                                UpdateState::Downloading {
                                    info: info_for_pct.clone(),
                                    pct,
                                },
                                cx,
                            );
                        }
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let Ok(res) = done_rx.await else {
                return;
            };
            let _ = this.update(cx, |app, cx| match res {
                Ok(setup_path) => {
                    app.set_update_state(UpdateState::Installing, cx);
                    match updater::launch_silent_installer(&setup_path) {
                        Ok(()) => {
                            app.quitting = true;
                            cx.quit();
                        }
                        Err(err) => {
                            app.set_update_state(UpdateState::Failed(err), cx);
                        }
                    }
                }
                Err(err) => {
                    app.set_update_state(UpdateState::Failed(err), cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn commit_saved_settings(
        &mut self,
        new_settings: posthaze_engine::Settings,
        new_categories: Vec<posthaze_engine::DownloadCategory>,
        cx: &mut Context<Self>,
    ) {
        let startup_enabled = new_settings.launch_on_startup;
        let saved_theme = new_settings.ui_theme.clone();
        let saved_accent = new_settings.ui_accent_override.clone();
        self.settings_theme_preview = None;
        sync_theme_and_backdrops(&saved_theme, saved_accent.as_deref(), cx);
        if let Err(err) = sync_windows_startup_registry(startup_enabled) {
            self.status_banner = Some(err);
        }
        self.run_command(EngineCommand::SaveCategories(new_categories), cx);
        self.run_command(EngineCommand::UpdateSettings(new_settings), cx);
        self.push_in_app_toast(settings_saved_toast(), cx);
    }

    pub(crate) fn pause_download(&mut self, id: DownloadId, cx: &mut Context<Self>) {
        self.run_command(EngineCommand::Pause(id), cx);
    }

    pub(crate) fn resume_download(&mut self, id: DownloadId, cx: &mut Context<Self>) {
        self.run_command(EngineCommand::Resume(id), cx);
    }

    pub(crate) fn cancel_download(&mut self, id: DownloadId, cx: &mut Context<Self>) {
        self.run_command(EngineCommand::Cancel(id), cx);
    }

    pub(crate) fn set_download_speed_limit(
        &mut self,
        id: DownloadId,
        limit_kib: u64,
        cx: &mut Context<Self>,
    ) {
        self.run_command(EngineCommand::SetDownloadSpeedLimit { id, limit_kib }, cx);
    }

    fn has_completed_disk_file(&self, id: &DownloadId) -> bool {
        self.queue.records.iter().any(|r| {
            &r.id == id && r.state == DownloadState::Completed && r.output_path.is_some()
        })
    }

    fn request_delete_download(&mut self, id: DownloadId, filename: String, cx: &mut Context<Self>) {
        self.request_delete_download_with_shift(id, filename, false, cx);
    }

    pub(crate) fn request_delete_download_with_shift(
        &mut self,
        id: DownloadId,
        filename: String,
        permanent: bool,
        cx: &mut Context<Self>,
    ) {
        let has_disk_file = self.has_completed_disk_file(&id);
        if permanent {
            self.request_delete_download_with_mode(
                id,
                filename,
                Some(DeleteFileMode::Permanent),
                has_disk_file,
                false,
                cx,
            );
            return;
        }
        match self.queue.settings.delete_action_default {
            DeleteDefaultAction::Ask => {
                self.request_delete_download_with_mode(
                    id,
                    filename,
                    None,
                    has_disk_file,
                    has_disk_file,
                    cx,
                );
            }
            DeleteDefaultAction::Remove => self.delete_download(id, None, cx),
            DeleteDefaultAction::DeleteFile => {
                self.delete_download(id, Some(DeleteFileMode::RecycleBin), cx);
            }
        }
    }

    fn request_delete_download_with_mode(
        &mut self,
        id: DownloadId,
        filename: String,
        file_mode: Option<DeleteFileMode>,
        has_disk_file: bool,
        allow_mode_switch: bool,
        cx: &mut Context<Self>,
    ) {
        self.confirm_modal = Some(ConfirmAction::DeleteDownload {
            id,
            filename,
            file_mode,
            has_disk_file,
            allow_mode_switch,
        });
        cx.notify();
    }

    pub(crate) fn collapse_inspector_if_open(&mut self, cx: &mut Context<Self>) {
        if !self.inspector_collapsed {
            self.inspector_collapsed = true;
            self.motion
                .animate_inspector(self.inspector_height, COLLAPSED_INSPECTOR_HEIGHT);
            self.ensure_motion_loop(cx);
        }
    }

    pub(crate) fn request_delete_selected_with_mode(
        &mut self,
        permanent: bool,
        cx: &mut Context<Self>,
    ) {
        let selected = self.queue.selected_list();
        if selected.is_empty() {
            return;
        }
        if permanent {
            if selected.len() == 1
                && let Some(id) = selected.into_iter().next()
                && let Some(rec) = self.queue.records.iter().find(|r| r.id == id)
            {
                let filename = derive_display_filename(rec);
                self.request_delete_download_with_shift(id, filename, true, cx);
            } else {
                let ids = self.queue.selected_list();
                let has_disk_file = ids.iter().any(|id| self.has_completed_disk_file(id));
                self.confirm_modal = Some(ConfirmAction::DeleteMultiple {
                    ids,
                    file_mode: Some(DeleteFileMode::Permanent),
                    has_disk_file,
                    allow_mode_switch: false,
                });
                cx.notify();
            }
            return;
        }
        if selected.len() <= 1 {
            if let Some(id) = selected.into_iter().next()
                && let Some(rec) = self.queue.records.iter().find(|r| r.id == id)
            {
                let filename = derive_display_filename(rec);
                self.request_delete_download(id, filename, cx);
            }
            return;
        }
        match self.queue.settings.delete_action_default {
            DeleteDefaultAction::Ask => {
                let has_disk_file = selected.iter().any(|id| self.has_completed_disk_file(id));
                self.confirm_modal = Some(ConfirmAction::DeleteMultiple {
                    ids: selected,
                    file_mode: None,
                    has_disk_file,
                    allow_mode_switch: has_disk_file,
                });
                cx.notify();
            }
            DeleteDefaultAction::Remove => {
                for id in selected {
                    self.delete_download(id, None, cx);
                }
            }
            DeleteDefaultAction::DeleteFile => {
                for id in selected {
                    self.delete_download(id, Some(DeleteFileMode::RecycleBin), cx);
                }
            }
        }
    }

    pub(crate) fn select_and_reveal_download(&mut self, id: DownloadId, cx: &mut Context<Self>) {
        self.queue.select_single(id.clone());
        self.load_segments_for(id, cx);
        if self.queue.settings.ui_click_row_opens_inspector && self.inspector_collapsed {
            self.inspector_collapsed = false;
            self.motion
                .animate_inspector(COLLAPSED_INSPECTOR_HEIGHT, self.inspector_height);
            self.ensure_motion_loop(cx);
        }
    }

    fn delete_download(
        &mut self,
        id: DownloadId,
        file_mode: Option<DeleteFileMode>,
        cx: &mut Context<Self>,
    ) {
        self.run_command(EngineCommand::Delete { id, file_mode }, cx);
    }

    fn request_clear_completed(&mut self, cx: &mut Context<Self>) {
        let count = self.queue.clear_completed_ids().len();
        if count == 0 {
            return;
        }
        self.confirm_modal = Some(ConfirmAction::ClearCompleted { count });
        cx.notify();
    }

    fn execute_confirmed_action(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.confirm_modal.take() else {
            return;
        };
        match action {
            ConfirmAction::DeleteDownload { id, file_mode, .. } => {
                self.delete_download(id, file_mode, cx);
            }
            ConfirmAction::DeleteMultiple { ids, file_mode, .. } => {
                for id in ids {
                    self.delete_download(id, file_mode, cx);
                }
            }
            ConfirmAction::ClearCompleted { .. } => self.clear_completed(cx),
            ConfirmAction::OverwriteCollision {
                request,
                start_immediately,
                ..
            } => self.dispatch_download_request(*request, start_immediately, cx),
            ConfirmAction::DuplicateOngoing {
                existing_id,
                existing_state,
                ..
            } => {
                self.select_and_reveal_download(existing_id.clone(), cx);
                if existing_state == DownloadState::Paused {
                    self.resume_download(existing_id, cx);
                }
            }
        }
    }

    /// Runs an OS shell-open operation off the GPUI UI thread so Win32 `ShellExecuteW`
    /// never pumps nested window messages while `App` is mutably borrowed.
    pub(crate) fn run_shell_open(
        &self,
        op: impl FnOnce() -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let handle = self.bridge.runtime().spawn_blocking(op);
        cx.spawn(async move |this, cx| {
            if let Ok(Err(err)) = handle.await {
                let _ = this.update(cx, |app, cx| {
                    app.status_banner = Some(err);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn collect_drag_paths(&self, row_id: &DownloadId) -> Vec<PathBuf> {
        let selected = self.queue.selected_list();
        let target_ids: Vec<&DownloadId> =
            if self.queue.is_selected(row_id) && selected.len() > 1 {
                selected.iter().collect()
            } else {
                vec![row_id]
            };

        target_ids
            .into_iter()
            .filter_map(|id| self.queue.records.iter().find(|r| &r.id == id))
            .filter(|r| r.state == DownloadState::Completed)
            .filter_map(|r| r.output_path.as_ref())
            .filter(|path| path.is_file())
            .cloned()
            .collect()
    }

    pub(crate) fn open_downloaded_file(&mut self, output_path: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(path) = output_path else {
            self.status_banner = Some("No output path recorded for this download.".to_string());
            cx.notify();
            return;
        };
        self.run_shell_open(move || open_file_in_shell(&path), cx);
    }

    fn execute_context_menu_action(
        &mut self,
        id: DownloadId,
        action: ContextMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let record = self.queue.records.iter().find(|r| r.id == id).cloned();

        match action {
            ContextMenuAction::Pause => self.pause_download(id, cx),
            ContextMenuAction::Resume => self.resume_download(id, cx),
            ContextMenuAction::RestartFresh => self.restart_fresh_download(id, cx),
            ContextMenuAction::Cancel => self.cancel_download(id, cx),
            ContextMenuAction::OpenFile => {
                self.open_downloaded_file(record.and_then(|r| r.output_path), cx);
            }
            ContextMenuAction::ShowInFolder => {
                self.open_download_folder(record.and_then(|r| r.output_path), cx);
            }
            ContextMenuAction::CopyUrl => {
                if let Some(rec) = record {
                    let url = rec.final_url.unwrap_or(rec.url);
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                }
                cx.notify();
            }
            ContextMenuAction::OpenDownloadWindow => {
                self.open_progress_window(id, cx);
            }
            ContextMenuAction::InspectByteMap => {
                self.queue.selected_id = Some(id.clone());
                self.load_segments_for(id, cx);
                if self.inspector_collapsed {
                    self.inspector_collapsed = false;
                    self.motion
                        .animate_inspector(COLLAPSED_INSPECTOR_HEIGHT, self.inspector_height);
                    self.ensure_motion_loop(cx);
                }
                cx.notify();
            }
            ContextMenuAction::FileIntegrity => {
                let filename = record
                    .as_ref()
                    .map(derive_display_filename)
                    .unwrap_or_else(|| "download".to_string());
                let expected_input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("Paste expected hash (hex, base64, or algo:hash)...")
                });
                cx.subscribe_in(&expected_input, window, |_, _, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Change) {
                        cx.notify();
                    }
                })
                .detach();
                self.file_op_modal = Some(FileOpModalState::Integrity {
                    filename,
                    expected_input,
                    checksums: None,
                    server_digest: None,
                    error: None,
                });
                cx.notify();
                let rx = self.bridge.compute_checksums(id);
                cx.spawn(async move |this, cx| {
                    let res = rx.await;
                    let _ = this.update(cx, |app, cx| {
                        if let Some(FileOpModalState::Integrity {
                            filename,
                            expected_input,
                            checksums,
                            server_digest,
                            error,
                        }) = &mut app.file_op_modal
                        {
                            let toast_spec = match res {
                                Ok(Ok(hashes)) => {
                                    let expected_raw = expected_input.read(cx).value();
                                    let parsed = posthaze_engine::parse_expected_checksum(
                                        &expected_raw,
                                    )
                                    .or_else(|| {
                                        server_digest.as_ref().map(|(a, h)| (Some(*a), h.clone()))
                                    });
                                    let toast = parsed.map(|(algo, hex)| {
                                        match hashes.match_expected(algo, &hex) {
                                            Some(matched) => {
                                                integrity_result_toast(filename, true, matched.label())
                                            }
                                            None => integrity_result_toast(
                                                filename,
                                                false,
                                                algo.map_or("SHA-256 / BLAKE3", |a| a.label()),
                                            ),
                                        }
                                    });
                                    *checksums = Some(hashes);
                                    toast
                                }
                                Ok(Err(err)) => {
                                    *error = Some(err.to_string());
                                    None
                                }
                                Err(_) => {
                                    *error = Some("Engine bridge closed".to_string());
                                    None
                                }
                            };
                            if let Some(spec) = toast_spec {
                                app.push_in_app_toast(spec, cx);
                            }
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            ContextMenuAction::RenameFile => {
                let current_name = record
                    .as_ref()
                    .map(derive_display_filename)
                    .unwrap_or_default();
                let input = cx.new(|cx| {
                    let mut st = InputState::new(window, cx).placeholder("New filename");
                    st.set_value(current_name, window, cx);
                    st
                });
                self.file_op_modal = Some(FileOpModalState::Rename {
                    id,
                    input,
                    error: None,
                });
                cx.notify();
            }
            ContextMenuAction::MoveTo => {
                let current_dir = record
                    .as_ref()
                    .and_then(|r| r.output_path.as_ref())
                    .and_then(|p| p.parent())
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| {
                        self.queue.settings.default_output_dir.to_string_lossy().to_string()
                    });
                let input = cx.new(|cx| {
                    let mut st = InputState::new(window, cx).placeholder("Target directory");
                    st.set_value(current_dir, window, cx);
                    st
                });
                self.file_op_modal = Some(FileOpModalState::Move {
                    id,
                    input,
                    default_dir: self.queue.settings.default_output_dir.clone(),
                    recent_folders: Vec::new(),
                    dropdown_open: false,
                    error: None,
                });
                cx.notify();
                let rx = self.bridge.recent_folders(6);
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(folders)) = rx.await {
                        let _ = this.update(cx, |app, cx| {
                            if let Some(FileOpModalState::Move { recent_folders, .. }) =
                                &mut app.file_op_modal
                            {
                                *recent_folders = folders;
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            }
            ContextMenuAction::RemoveFromList => {
                let filename = record
                    .as_ref()
                    .map(derive_display_filename)
                    .unwrap_or_else(|| "download".to_string());
                self.request_delete_download_with_mode(id, filename, None, false, false, cx);
            }
            ContextMenuAction::DeleteFileAndEntry => {
                let filename = record
                    .as_ref()
                    .map(derive_display_filename)
                    .unwrap_or_else(|| "download".to_string());
                self.request_delete_download_with_mode(
                    id,
                    filename,
                    Some(DeleteFileMode::RecycleBin),
                    true,
                    false,
                    cx,
                );
            }
            ContextMenuAction::DeleteFilePermanently => {
                let filename = record
                    .as_ref()
                    .map(derive_display_filename)
                    .unwrap_or_else(|| "download".to_string());
                self.request_delete_download_with_mode(
                    id,
                    filename,
                    Some(DeleteFileMode::Permanent),
                    true,
                    false,
                    cx,
                );
            }
        }
    }

    fn execute_file_op_confirm(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = &mut self.file_op_modal else {
            return;
        };
        match modal {
            FileOpModalState::Rename { id, input, error } => {
                let new_name = input.read(cx).value().trim().to_string();
                if new_name.is_empty() {
                    *error = Some("Filename cannot be empty.".to_string());
                    cx.notify();
                    return;
                }
                let id = id.clone();
                self.file_op_modal = None;
                self.run_command(EngineCommand::RenameFile { id, new_name }, cx);
            }
            FileOpModalState::Move { id, input, error, .. } => {
                let dir_str = input.read(cx).value().trim().to_string();
                if dir_str.is_empty() {
                    *error = Some("Destination directory cannot be empty.".to_string());
                    cx.notify();
                    return;
                }
                let id = id.clone();
                let target_dir = PathBuf::from(dir_str);
                self.file_op_modal = None;
                self.run_command(EngineCommand::MoveFile { id, target_dir }, cx);
            }
            FileOpModalState::Integrity { .. } => {
                self.file_op_modal = None;
                cx.notify();
            }
        }
    }

    pub(crate) fn open_download_folder(&mut self, output_path: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(path) = output_path else {
            self.status_banner = Some("No output path recorded for this download.".to_string());
            cx.notify();
            return;
        };
        self.run_shell_open(move || open_folder_in_shell(&path), cx);
    }

    #[allow(dead_code)]
    fn resume_all(&mut self, cx: &mut Context<Self>) {
        let ids = self.queue.resume_all_ids();
        self.run_command(EngineCommand::ResumeMany(ids), cx);
    }

    fn pause_all(&mut self, cx: &mut Context<Self>) {
        let ids = self.queue.pause_all_ids();
        self.run_command(EngineCommand::PauseMany(ids), cx);
    }

    fn clear_completed(&mut self, cx: &mut Context<Self>) {
        let ids = self.queue.clear_completed_ids();
        self.run_command(
            EngineCommand::DeleteMany {
                ids,
                file_mode: None,
            },
            cx,
        );
    }

    fn run_command(&self, command: EngineCommand, cx: &mut Context<Self>) {
        self.run_command_with(command, cx, |_, _| {});
    }

    fn run_command_with<F>(
        &self,
        command: EngineCommand,
        cx: &mut Context<Self>,
        on_success: F,
    ) where
        F: FnOnce(&mut Self, Option<DownloadId>) + 'static,
    {
        let rx = self.bridge.execute(command);
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(Ok(outcome)) => {
                    on_success(app, outcome.created_id);
                    app.apply_snapshot(outcome.snapshot, cx);
                }
                Ok(Err(err)) => {
                    app.status_banner = Some(err.to_string());
                    cx.notify();
                }
                Err(_) => {
                    app.status_banner = Some("Engine bridge channel closed".to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn toggle_sort(&mut self, col: SortColumn, cx: &mut Context<Self>) {
        if self.sort_col == col {
            self.sort_dir = self.sort_dir.toggle();
        } else {
            self.sort_col = col;
            self.sort_dir = SortDirection::Ascending;
        }
        cx.notify();
    }
}

impl Render for PosthazeApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom_percent = self.queue.settings.ui_zoom_percent.clamp(80, 150);
        if self.last_zoom_percent != Some(zoom_percent) {
            self.last_zoom_percent = Some(zoom_percent);
            let zoom_rem = 16.0 * (zoom_percent as f32) / 100.0;
            window.set_rem_size(px(zoom_rem));
        }
        self.sync_taskbar_if_needed(window);
        let viewport = window.viewport_size();
        let target_left_width = if self.sidebar_collapsed {
            RAIL_SIDEBAR_WIDTH
        } else {
            self.sidebar_width
        };
        let left_width = self.motion.current_sidebar_width(target_left_width);
        let right_width = (f32::from(viewport.width) - left_width - 7.0).max(0.0);
        let profile = compute_layout_profile(
            right_width,
            f32::from(viewport.height),
            self.inspector_height,
        )
        .with_settings(&self.queue.settings);
        let target_inspector_height = if self.inspector_collapsed {
            COLLAPSED_INSPECTOR_HEIGHT
        } else {
            profile.effective_inspector_height
        };
        let animated_inspector_height = self
            .motion
            .current_inspector_height(target_inspector_height);
        let render_inspector_collapsed = self.inspector_collapsed
            && (animated_inspector_height - COLLAPSED_INSPECTOR_HEIGHT).abs() <= 1.0;

        let search_query = self.search_input.read(cx).value();
        self.queue.ensure_projection(
            self.filter,
            self.category_filter.as_deref(),
            &search_query,
            self.sort_col,
            self.sort_dir,
        );
        let total_speed: u64 = self
            .queue
            .all_rows()
            .iter()
            .filter(|r| r.state == DownloadState::Active)
            .map(|r| r.bytes_per_sec)
            .sum();
        let active_slots = self
            .queue
            .all_rows()
            .iter()
            .filter(|r| matches!(r.state, DownloadState::Active | DownloadState::Probing))
            .count();
        let is_empty_queue = self.queue.all_rows().is_empty();

        let selected_row = self
            .queue
            .selected_id
            .as_ref()
            .and_then(|id| self.queue.row_by_id(id));
        let selected_segments: Vec<SegmentProgress> = self
            .queue
            .selected_id
            .as_ref()
            .and_then(|id| {
                self.queue.live_map
                    .get(id)
                    .filter(|s| !s.segments.is_empty())
                    .map(|s| s.segments.clone())
                    .or_else(|| self.queue.persisted_segments.get(id).cloned())
            })
            .unwrap_or_default();

        let selected_speed_history = self
            .queue
            .selected_id
            .as_ref()
            .and_then(|id| self.queue.speed_history.get(id));

        let inspector_motion = selected_row
            .map(|r| self.motion.sample(&r.id, r.total_bytes, Instant::now()))
            .unwrap_or_default();
        let entity_restart = cx.entity().clone();
        let entity_delete = cx.entity().clone();
        let entity_inspector_toggle = cx.entity().clone();
        let entity_inspector_tab = cx.entity().clone();
        let inspector = render_inspector(
            selected_row,
            &selected_segments,
            selected_speed_history,
            self.inspector_tab,
            render_inspector_collapsed,
            inspector_motion,
            cx,
            InspectorCallbacks {
                on_restart_fresh: move |id: DownloadId, _: &mut Window, cx: &mut App| {
                    entity_restart.update(cx, |app, cx| app.restart_fresh_download(id, cx));
                },
                on_delete: move |id: DownloadId, permanent: bool, _: &mut Window, cx: &mut App| {
                    entity_delete.update(cx, |app, cx| {
                        let filename = app
                            .queue
                            .records
                            .iter()
                            .find(|r| r.id == id)
                            .map(derive_display_filename)
                            .unwrap_or_else(|| "download".to_string());
                        app.request_delete_download_with_shift(id, filename, permanent, cx);
                    });
                },
                on_toggle_collapse: move |_: &mut Window, cx: &mut App| {
                    entity_inspector_toggle.update(cx, |app, cx| {
                        let from = if app.inspector_collapsed {
                            COLLAPSED_INSPECTOR_HEIGHT
                        } else {
                            app.inspector_height
                        };
                        app.inspector_collapsed = !app.inspector_collapsed;
                        let to = if app.inspector_collapsed {
                            COLLAPSED_INSPECTOR_HEIGHT
                        } else {
                            app.inspector_height
                        };
                        app.motion.animate_inspector(from, to);
                        app.ensure_motion_loop(cx);
                        cx.notify();
                    });
                },
                on_select_tab: move |tab: InspectorTab, _: &mut Window, cx: &mut App| {
                    entity_inspector_tab.update(cx, |app, cx| {
                        if app.inspector_tab != tab {
                            app.inspector_tab = tab;
                            cx.notify();
                        }
                    });
                },
            },
        );

        let file_op_overlay = self.file_op_modal.as_ref().map(|modal| {
            let e_cancel = cx.entity().clone();
            let e_confirm = cx.entity().clone();
            let e_copy = cx.entity().clone();
            let e_paste = cx.entity().clone();
            let e_move_drop = cx.entity().clone();
            let e_move_pick = cx.entity().clone();
            let e_move_browse = cx.entity().clone();
            render_file_op_modal(
                modal,
                cx,
                move |_, cx| {
                    e_cancel.update(cx, |app, cx| {
                        app.file_op_modal = None;
                        cx.notify();
                    });
                },
                move |_, cx| {
                    e_confirm.update(cx, |app, cx| app.execute_file_op_confirm(cx));
                },
                move |algo, hash, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(hash));
                    cx.push_toast(window, checksum_copied_toast(algo).into_toast_item());
                    e_copy.update(cx, |_, cx| {
                        cx.notify();
                    });
                },
                move |window, cx| {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let trimmed = text.trim().to_string();
                        e_paste.update(cx, |app, cx| {
                            if let Some(FileOpModalState::Integrity { expected_input, .. }) =
                                &app.file_op_modal
                            {
                                expected_input.update(cx, |st, cx| {
                                    st.set_value(trimmed, window, cx);
                                });
                                cx.notify();
                            }
                        });
                    }
                },
                move |_, cx| {
                    e_move_drop.update(cx, |app, cx| {
                        if let Some(FileOpModalState::Move { dropdown_open, .. }) =
                            &mut app.file_op_modal
                        {
                            *dropdown_open = !*dropdown_open;
                            cx.notify();
                        }
                    });
                },
                move |folder, window, cx| {
                    e_move_pick.update(cx, |app, cx| {
                        if let Some(FileOpModalState::Move {
                            input,
                            dropdown_open,
                            ..
                        }) = &mut app.file_op_modal
                        {
                            *dropdown_open = false;
                            let val = folder.to_string_lossy().to_string();
                            input.update(cx, |st, cx| {
                                st.set_value(val, window, cx);
                            });
                            cx.notify();
                        }
                    });
                },
                move |window, cx| {
                    let rx = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some("Select Destination Folder".into()),
                    });
                    let entity = e_move_browse.clone();
                    let window_handle = window.window_handle();
                    cx.spawn(async move |cx| {
                        let res = rx.await;
                        let _ = cx.update_window(window_handle, |_, window, cx| {
                            if let Ok(Ok(Some(paths))) = res
                                && let Some(chosen) = paths.into_iter().next()
                            {
                                let chosen_str = chosen.to_string_lossy().to_string();
                                entity.update(cx, |app, cx| {
                                    if let Some(FileOpModalState::Move {
                                        input,
                                        dropdown_open,
                                        ..
                                    }) = &mut app.file_op_modal
                                    {
                                        *dropdown_open = false;
                                        input.update(cx, |st, cx| {
                                            st.set_value(chosen_str, window, cx);
                                        });
                                        cx.notify();
                                    }
                                });
                            }
                            window.activate_window();
                        });
                    })
                    .detach();
                },
            )
        });

        let confirm_overlay = self.confirm_modal.as_ref().map(|action| {
            let e_cancel = cx.entity().clone();
            let e_confirm = cx.entity().clone();
            let e_mode = cx.entity().clone();
            render_confirm_modal(
                action,
                cx,
                move |_, cx| {
                    e_cancel.update(cx, |app, cx| {
                        app.confirm_modal = None;
                        cx.notify();
                    });
                },
                move |_, cx| {
                    e_confirm.update(cx, |app, cx| app.execute_confirmed_action(cx));
                },
                move |next_mode, _, cx| {
                    e_mode.update(cx, |app, cx| {
                        match &mut app.confirm_modal {
                            Some(ConfirmAction::DeleteDownload { file_mode, .. })
                            | Some(ConfirmAction::DeleteMultiple { file_mode, .. }) => {
                                *file_mode = next_mode;
                                cx.notify();
                            }
                            _ => {}
                        }
                    });
                },
                |_, _| {},
            )
        });

        let active_resize = self.active_resize;
        let resizing_sidebar = matches!(active_resize, Some(ActiveResize::Sidebar { .. }));
        let resizing_inspector = matches!(active_resize, Some(ActiveResize::Inspector { .. }));

        let visible_ids = self.queue.visible_ids();
        let visible_ids_kbd = visible_ids.clone();
        let total_count = self.queue.all_rows().len();

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .text_color(cx.chrono().palette.surface_text.hsla())
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                let kb_ctx = KeyboardContext {
                    has_confirm_modal: app.confirm_modal.is_some(),
                    has_preflight_resolved: false,
                    has_any_preflight: false,
                    has_file_op_modal: app.file_op_modal.is_some(),
                    url_input_focused: app.url_input.read(cx).focus_handle(cx).is_focused(window)
                        || app.search_input.read(cx).focus_handle(cx).is_focused(window),
                };

                let ctrl_or_cmd =
                    event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
                let shift = event.keystroke.modifiers.shift;
                if ctrl_or_cmd && key == "q" {
                    app.quitting = true;
                    cx.quit();
                    return;
                }
                if ctrl_or_cmd && key == "," {
                    app.open_settings_window(SettingsTab::General, cx);
                    return;
                }
                if ctrl_or_cmd
                    && key == "f"
                    && !kb_ctx.has_confirm_modal
                    && !kb_ctx.has_any_preflight
                    && !kb_ctx.has_file_op_modal
                {
                    app.search_input.update(cx, |state, cx| {
                        state.focus(window, cx);
                    });
                    cx.notify();
                    return;
                }
                if key == "escape"
                    && app.search_input.read(cx).focus_handle(cx).is_focused(window)
                    && !kb_ctx.has_confirm_modal
                    && !kb_ctx.has_any_preflight
                    && !kb_ctx.has_file_op_modal
                {
                    app.search_input.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                    });
                    app.focus_handle.focus(window, cx);
                    cx.notify();
                    return;
                }
                if ctrl_or_cmd
                    && key == "a"
                    && !kb_ctx.has_confirm_modal
                    && !kb_ctx.has_any_preflight
                    && !kb_ctx.has_file_op_modal
                    && !kb_ctx.url_input_focused
                {
                    app.queue.select_all(&visible_ids_kbd);
                    if let Some(lead) = app.queue.selected_id.clone() {
                        app.load_segments_for(lead, cx);
                    }
                    cx.notify();
                    return;
                }

                match resolve_keyboard_action(key, kb_ctx) {
                    KeyboardAction::DismissOverlays => {
                        let mut changed = false;
                        if app.confirm_modal.take().is_some() {
                            changed = true;
                        }
                        if app.file_op_modal.take().is_some() {
                            changed = true;
                        }
                        if changed {
                            cx.notify();
                        }
                    }
                    KeyboardAction::ConfirmActiveModal => {
                        if app.confirm_modal.is_some() {
                            app.execute_confirmed_action(cx);
                        } else if app.file_op_modal.is_some() {
                            app.execute_file_op_confirm(cx);
                        }
                    }
                    KeyboardAction::StepSelection(delta) => {
                        if let Some(next_id) =
                            app.queue
                                .step_selection_extending(&visible_ids_kbd, delta, shift)
                        {
                            if let Some(idx) = visible_ids_kbd.iter().position(|id| id == &next_id) {
                                let row_height = app.queue.settings.ui_table_density.row_height_px();
                                let (scroll_top, viewport_h, max_scroll) = {
                                    let inner = app.table_scroll_handle.0.borrow();
                                    let top = -f32::from(inner.base_handle.offset().y);
                                    let vh = f32::from(inner.base_handle.bounds().size.height);
                                    let max_s = f32::from(inner.base_handle.max_offset().y);
                                    (top, vh, max_s)
                                };
                                if viewport_h > 1.0 && max_scroll > 0.5 {
                                    let row_top = idx as f32 * row_height;
                                    let row_bottom = row_top + row_height;
                                    let target_top = if row_top < scroll_top {
                                        Some(row_top.clamp(0.0, max_scroll))
                                    } else if row_bottom > scroll_top + viewport_h {
                                        Some((row_bottom - viewport_h).clamp(0.0, max_scroll))
                                    } else {
                                        None
                                    };
                                    if let Some(target) = target_top {
                                        app.motion.animate_table_scroll(scroll_top, target);
                                        app.ensure_motion_loop(cx);
                                    }
                                }
                            }
                            app.load_segments_for(next_id, cx);
                            cx.notify();
                        }
                    }
                    KeyboardAction::TriggerPrimaryAction => {
                        for id in app.queue.selected_list() {
                            if let Some(action) = app.queue.primary_action_for(&id) {
                                match action {
                                    PrimaryDownloadAction::Pause(id) => app.pause_download(id, cx),
                                    PrimaryDownloadAction::Resume(id) => app.resume_download(id, cx),
                                    PrimaryDownloadAction::RestartFresh(id) => {
                                        app.restart_fresh_download(id, cx)
                                    }
                                }
                            }
                        }
                    }
                    KeyboardAction::RequestDeleteSelected => {
                        app.request_delete_selected_with_mode(shift, cx);
                    }
                    KeyboardAction::None => {}
                }
            }))
            .when(resizing_sidebar, |el| el.cursor_col_resize())
            .when(resizing_inspector, |el| el.cursor_row_resize())
            .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, window, cx| {
                if let Some(resize) = app.active_resize {
                    if event.pressed_button != Some(MouseButton::Left) {
                        app.active_resize = None;
                        app.resize_notify_pending = false;
                        app.last_resize_notify = None;
                        cx.notify();
                        return;
                    }
                    let mut force_immediate = false;
                    match resize {
                        ActiveResize::Sidebar {
                            start_x,
                            start_width,
                        } => {
                            let delta = f32::from(event.position.x - start_x);
                            let (collapsed, expanded_width, did_snap) =
                                resolve_sidebar_drag(start_width + delta, app.sidebar_width);
                            let was_collapsed = app.sidebar_collapsed;
                            let width_changed = (expanded_width - app.sidebar_width).abs() > 0.5;
                            app.sidebar_collapsed = collapsed;
                            app.sidebar_width = expanded_width;
                            app.motion.set_sidebar_immediate();
                            if (did_snap && width_changed) || (collapsed != was_collapsed) {
                                app.motion.trigger_sash_detent(Instant::now());
                                app.ensure_motion_loop(cx);
                                force_immediate = true;
                            }
                        }
                        ActiveResize::Inspector {
                            start_y,
                            start_height,
                        } => {
                            let delta = f32::from(start_y - event.position.y);
                            let (detented, did_snap) = apply_magnetic_detent(
                                start_height + delta,
                                DEFAULT_INSPECTOR_HEIGHT,
                                INSPECTOR_MAGNETIC_SNAP_RADIUS,
                            );
                            let (collapsed, expanded_height) =
                                resolve_inspector_drag(detented, app.inspector_height);
                            let was_collapsed = app.inspector_collapsed;
                            let height_changed =
                                (expanded_height - app.inspector_height).abs() > 0.5;
                            app.inspector_collapsed = collapsed;
                            app.inspector_height = expanded_height;
                            app.motion.set_inspector_immediate();
                            if (did_snap && height_changed) || (collapsed != was_collapsed) {
                                app.motion.trigger_sash_detent(Instant::now());
                                app.ensure_motion_loop(cx);
                                force_immediate = true;
                            }
                        }
                    }
                    app.notify_resize_frame(force_immediate, cx);
                    return;
                }

                if let Some(pending) = app.pending_file_drag.as_ref() {
                    if event.pressed_button != Some(MouseButton::Left) {
                        app.pending_file_drag = None;
                        return;
                    }
                    if drag_drop::exceeds_drag_threshold(pending.start_pos, event.position)
                        && let Some(drag) = app.pending_file_drag.take()
                    {
                        drag_drop::request_file_drag(window, drag.paths);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.pending_file_drag = None;
                    if app.active_resize.take().is_some() {
                        app.resize_notify_pending = false;
                        app.last_resize_notify = None;
                        cx.notify();
                    }
                }),
            )
            .child(self.render_titlebar(active_slots, total_speed, total_count, cx))
            .child({
                let target_sidebar_w = if self.sidebar_collapsed {
                    RAIL_SIDEBAR_WIDTH
                } else {
                    self.sidebar_width
                };
                let sidebar_plate_w = self.motion.current_sidebar_width(target_sidebar_w);

                let table_plate_tone = if cx.chrono().palette.backdrop == ThemeBackdrop::Mica {
                    PanePlateTone::ChromeElevated
                } else {
                    PanePlateTone::Surface
                };

                PaneBay::new("workspace-bay")
                    .axis(Axis::Horizontal)
                    .tone(PaneBayTone::Chrome)
                    .gutter(px(0.0))
                    .px(px(8.0))
                    .pt(px(0.0))
                    .pb(px(8.0))
                    .flex_1()
                    .overflow_hidden()
                    // Left Navigation & Filter Rail (52px icon rail when snapped/collapsed, freeform up to 380px)
                    .child(
                        PanePlate::new("sidebar-plate")
                            .tone(PanePlateTone::ChromeElevated)
                            .w(px(sidebar_plate_w))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(self.render_sidebar(
                                self.queue.all_rows(),
                                total_speed,
                                active_slots,
                                cx,
                            )),
                    )
                    .child({
                        let detent_flash = self.motion.sash_detent_flash(Instant::now());
                        let is_rail_snapped = self.sidebar_collapsed
                            || (sidebar_plate_w - RAIL_SIDEBAR_WIDTH).abs() < 0.5;
                        let is_default_snapped = !is_rail_snapped
                            && (self.sidebar_width - DEFAULT_SIDEBAR_WIDTH).abs() < 0.5;
                        let is_snapped = is_rail_snapped || is_default_snapped;
                        let label = if is_rail_snapped {
                            format!("RAIL {:.0} px", RAIL_SIDEBAR_WIDTH)
                        } else if is_default_snapped {
                            format!("{:.0} px · DEFAULT", self.sidebar_width)
                        } else {
                            format!("{:.0} px", self.sidebar_width)
                        };
                        SplitSash::new("sidebar-resize", SashAxis::Vertical)
                            .recessed(true)
                            .w(px(8.0))
                            .active(resizing_sidebar)
                            .snapped(is_snapped)
                            .detent_flash(detent_flash)
                            .readout(label)
                            .on_mouse_down(cx.listener(|app, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let start_width = if app.sidebar_collapsed {
                                    RAIL_SIDEBAR_WIDTH
                                } else {
                                    app.sidebar_width
                                };
                                app.active_resize = Some(ActiveResize::Sidebar {
                                    start_x: ev.position.x,
                                    start_width,
                                });
                                cx.notify();
                            }))
                            .on_double_click(cx.listener(|app, _, _, cx| {
                                let from = if app.sidebar_collapsed {
                                    RAIL_SIDEBAR_WIDTH
                                } else {
                                    app.sidebar_width
                                };
                                app.sidebar_collapsed = false;
                                app.sidebar_width = DEFAULT_SIDEBAR_WIDTH;
                                app.motion.animate_sidebar(from, DEFAULT_SIDEBAR_WIDTH);
                                app.motion.trigger_sash_detent(Instant::now());
                                app.ensure_motion_loop(cx);
                                cx.notify();
                            }))
                    })
                    // Main Right Column: Top Toolbar + Center Table + Collapsible & Resizable Bottom Inspector
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(
                                PanePlate::new("toolbar-plate")
                                    .tone(PanePlateTone::ChromeElevated)
                                    .h(px(36.0))
                                    .flex_shrink_0()
                                    .mb(px(8.0))
                                    .overflow_hidden()
                                    .child(self.render_toolbar(profile, window, cx)),
                            )
                            .when_some(self.status_banner.clone(), |el, msg| {
                                el.child(
                                    AlertBanner::new("status-banner", msg)
                                        .tone(AlertTone::Danger)
                                        .action(
                                            GridCellButton::new("dismiss-status-banner")
                                                .icon(IconName::X)
                                                .tooltip("Dismiss")
                                                .tone(GridTone::Danger)
                                                .border(CellBorder::Start)
                                                .compact(true)
                                                .on_click(cx.listener(|app, _, _, cx| {
                                                    app.status_banner = None;
                                                    cx.notify();
                                                })),
                                        ),
                                )
                            })
                            .child(
                                PanePlate::new("table-plate")
                                    .tone(table_plate_tone)
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(self.render_table(
                                        visible_ids,
                                        is_empty_queue,
                                        profile,
                                        cx,
                                    ))
                                    .when(self.category_filter_dropdown_open, |el| {
                                        el.child(self.render_category_filter_overlay(cx))
                                    }),
                            )
                            .child({
                                let detent_flash = self.motion.sash_detent_flash(Instant::now());
                                let is_snapped = !self.inspector_collapsed
                                    && (self.inspector_height - DEFAULT_INSPECTOR_HEIGHT).abs()
                                        < 0.5;
                                let label = if self.inspector_collapsed {
                                    format!("COLLAPSED {:.0} px", COLLAPSED_INSPECTOR_HEIGHT)
                                } else if is_snapped {
                                    format!("{:.0} px · DEFAULT", self.inspector_height)
                                } else {
                                    format!("{:.0} px", self.inspector_height)
                                };
                                SplitSash::new("inspector-resize", SashAxis::Horizontal)
                                    .recessed(true)
                                    .h(px(8.0))
                                    .active(resizing_inspector)
                                    .snapped(is_snapped)
                                    .detent_flash(detent_flash)
                                    .readout(label)
                                    .on_mouse_down(cx.listener(
                                        |app, ev: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            let start_height = if app.inspector_collapsed {
                                                COLLAPSED_INSPECTOR_HEIGHT
                                            } else {
                                                app.inspector_height
                                            };
                                            app.active_resize = Some(ActiveResize::Inspector {
                                                start_y: ev.position.y,
                                                start_height,
                                            });
                                            cx.notify();
                                        },
                                    ))
                                    .on_double_click(cx.listener(|app, _, _, cx| {
                                        let from = if app.inspector_collapsed {
                                            COLLAPSED_INSPECTOR_HEIGHT
                                        } else {
                                            app.inspector_height
                                        };
                                        app.inspector_collapsed = false;
                                        app.inspector_height = DEFAULT_INSPECTOR_HEIGHT;
                                        app.motion
                                            .animate_inspector(from, DEFAULT_INSPECTOR_HEIGHT);
                                        app.motion.trigger_sash_detent(Instant::now());
                                        app.ensure_motion_loop(cx);
                                        cx.notify();
                                    }))
                            })
                            .child(
                                PanePlate::new("inspector-plate")
                                    .tone(PanePlateTone::ChromeElevated)
                                    .h(px(animated_inspector_height))
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .child(inspector),
                            ),
                    )
            })
            .child({
                let telemetry = compute_status_bar_telemetry(
                    self.queue.all_rows(),
                    self.queue.settings.max_concurrent_downloads,
                );
                let dot_color = if telemetry.active_count > 0 {
                    cx.chrono().palette.accent.hsla()
                } else {
                    cx.chrono().palette.chrome_border.hsla()
                };
                StatusBar::new("main-status-bar")
                    .start(telemetry.queue_summary())
                    .center(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(GridStatusDot::new(dot_color).size(6.0).round(false))
                            .child(telemetry.speed_summary()),
                    )
                    .end(telemetry.workers_summary())
            })
            .when_some(file_op_overlay, |el, overlay| el.child(overlay))
            .when_some(confirm_overlay, |el, overlay| el.child(overlay))
    }
}

impl PosthazeApp {
    fn render_titlebar(
        &self,
        active_slots: usize,
        total_speed: u64,
        total_count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let chrono = cx.chrono();
        let palette = chrono.palette;
        let control_radius = chrono.tokens.radii.control;
        let chrome_bg = palette.chrome_bg.hsla();
        let chrome_border = palette.chrome_border.hsla();
        let chrome_elevated = palette.chrome_elevated.hsla();
        let chrome_muted = palette.chrome_muted.hsla();
        let chrome_text = palette.chrome_text.hsla();
        let accent = palette.accent.hsla();
        let accent_fg = palette.accent_foreground.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();

        let update_chip = self.update_state.available_release().map(|info| {
            let label = format!("Update v{}", info.version);
            div()
                .id("titlebar-update-chip")
                .h(px(24.0))
                .px_2p5()
                .rounded(control_radius)
                .border_1()
                .border_color(chrome_border)
                .bg(chrome_elevated)
                .hover(move |s| s.bg(accent).text_color(accent_fg))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1()
                .font_family(mono.clone())
                .text_size(TYPE_MICRO)
                .font_weight(FontWeight::MEDIUM)
                .text_color(chrome_text)
                .on_click(cx.listener(|app, _, _, cx| {
                    app.open_settings_window(SettingsTab::System, cx);
                }))
                .child(Icon::new(IconName::ArrowDown).size(px(13.0)))
                .child(label)
        });

        let brand_pill = div()
            .h(px(24.0))
            .px_2p5()
            .rounded(control_radius)
            .border_1()
            .border_color(chrome_border)
            .bg(chrome_elevated)
            .flex()
            .items_center()
            .gap_2()
            .child(BrandPlate::new("POSTHAZE").logo_svg(BRAND_LOGO_SVG))
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(TYPE_MICRO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(chrome_muted)
                    .child(concat!("v", env!("CARGO_PKG_VERSION"), " beta")),
            );

        let telemetry_pill = self.queue.settings.ui_show_titlebar_telemetry.then(|| {
            div()
                .h(px(24.0))
                .px_2p5()
                .rounded(control_radius)
                .border_1()
                .border_color(chrome_border)
                .bg(chrome_elevated)
                .flex()
                .items_center()
                .gap_2()
                .font_family(mono)
                .text_size(TYPE_MICRO)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(chrome_muted)
                .child(
                    GridStatusDot::new(if active_slots > 0 {
                        accent
                    } else {
                        chrome_border
                    })
                    .size(6.0)
                    .round(false),
                )
                .child(if active_slots > 0 {
                    format!(
                        "Active {active_slots}/{} · {}",
                        self.queue.settings.max_concurrent_downloads,
                        view_model::format_speed(total_speed)
                    )
                } else {
                    format!("Idle · {total_count} queued")
                })
        });

        TitleBar::new()
            .h(px(40.0))
            .pl(px(8.0))
            .pr(px(6.0))
            .bg(chrome_bg)
            .border_b_0()
            .child(
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(brand_pill)
                            .when_some(update_chip, |el, chip| el.child(chip))
                            .when_some(telemetry_pill, |el, pill| el.child(pill)),
                    ),
            )
    }
}

impl Drop for PosthazeApp {
    fn drop(&mut self) {
        if self.keep_awake_active {
            set_keep_system_awake(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use chronophoto_ui::platform::is_forced_mica_polarity;

    use super::resolve_active_theme_selection;

    #[test]
    fn is_forced_mica_polarity_identifies_forced_presets_only() {
        assert!(is_forced_mica_polarity("mica-dark"));
        assert!(is_forced_mica_polarity("mica-light"));
        assert!(!is_forced_mica_polarity("mica-system"));
        assert!(!is_forced_mica_polarity("chronophotographic"));
        assert!(!is_forced_mica_polarity("archival"));
        assert!(!is_forced_mica_polarity("unknown-preset"));
    }

    #[test]
    fn resolve_active_theme_selection_prefers_settings_live_preview_draft() {
        let preview = resolve_active_theme_selection(
            Some(("mica-light", Some("emerald"))),
            "chronophotographic",
            None,
        );
        assert_eq!(preview, ("mica-light".to_string(), Some("emerald".to_string())));

        let saved = resolve_active_theme_selection(None, "mica-system", Some("blue"));
        assert_eq!(saved, ("mica-system".to_string(), Some("blue".to_string())));
    }
}
