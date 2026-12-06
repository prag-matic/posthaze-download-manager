//! Unified URL workflow resolution and routing for incoming `Download` URLs.

use std::path::{Path, PathBuf};

use chronophoto_ui::theme::ChronoAppExt;
use crate::gpui::{AnyWindowHandle, AppContext as _, Context};
use posthaze_engine::{
    CollisionPolicy, DownloadCategory, DownloadRequest, DownloadWorkflow, PreflightInfo, Settings,
    WorkflowSource, effective_category_dir, resolve_category, resolve_target_path,
    resolve_target_path_with_reserved,
};

use crate::PosthazeApp;
use crate::bridge::{CommandOutcome, EngineBridge, EngineCommand};
use crate::platform_hooks::show_window_from_tray;
use crate::preflight_window::PreflightHints;

/// Resolved dispatch target for an incoming URL entry point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkflowRoute {
    /// Open the `Pre-Flight` confirmation window.
    Preflight {
        /// Whether `Pre-Flight` should transition into the dedicated progress window on start.
        open_progress_window_on_start: bool,
    },
    /// Skip `Pre-Flight` and auto-start/enqueue directly into the main UI `Queue`.
    AutoStart,
}

/// Resolves the effective [`WorkflowRoute`] for an incoming URL from `settings` and `source`.
pub(crate) fn resolve_workflow_route(settings: &Settings, source: WorkflowSource) -> WorkflowRoute {
    match settings.effective_workflow(source) {
        DownloadWorkflow::Preflight => WorkflowRoute::Preflight {
            open_progress_window_on_start: false,
        },
        DownloadWorkflow::ProgressWindow => WorkflowRoute::Preflight {
            open_progress_window_on_start: true,
        },
        DownloadWorkflow::AutoStart => WorkflowRoute::AutoStart,
    }
}

/// Maps [`CollisionPolicy::Ask`] to [`CollisionPolicy::Rename`] for automated workflows so
/// `AutoStart` never stalls on a modal overwrite prompt.
pub(crate) fn effective_auto_collision_policy(policy: CollisionPolicy) -> CollisionPolicy {
    match policy {
        CollisionPolicy::Ask => CollisionPolicy::Rename,
        other => other,
    }
}

/// Extracts a fallback filename from a raw URL string when no `Content-Disposition` or hint is
/// available.
pub(crate) fn fallback_filename_from_url_str(raw_url: &str) -> String {
    raw_url
        .split('?')
        .next()
        .and_then(|path| path.rsplit('/').next())
        .filter(|s| !s.is_empty())
        .unwrap_or("download.bin")
        .to_string()
}

/// Synthesizes a [`PreflightInfo`] record for `AutoStart` or `Pre-Flight` when `skip_probe` is
/// set.
pub(crate) fn build_skip_probe_preflight_info(
    url: &str,
    hints: &PreflightHints,
    default_output_dir: &Path,
    collision_policy: CollisionPolicy,
) -> PreflightInfo {
    let suggested_filename = hints
        .filename
        .as_deref()
        .and_then(|s| Path::new(s).file_name())
        .and_then(|n| n.to_str())
        .filter(|s| !s.trim().is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| fallback_filename_from_url_str(url));
    let disambiguated_output_path = resolve_target_path(
        default_output_dir,
        &suggested_filename,
        effective_auto_collision_policy(collision_policy),
    )
    .path;
    PreflightInfo {
        original_url: url.to_string(),
        final_url: url.to_string(),
        suggested_filename,
        disambiguated_output_path,
        content_length: hints.total_bytes,
        supports_ranges: false,
        etag: None,
        last_modified: None,
        server_digest: None,
    }
}

/// Fully resolved `AutoStart` dispatch plan ready to send to `DownloadEngine`.
#[derive(Debug, Clone)]
pub(crate) struct AutoStartPlan {
    /// Request to enqueue or start in `DownloadEngine`.
    pub(crate) request: DownloadRequest,
    /// `true` to dispatch `Start`, `false` to dispatch `EnqueuePaused`.
    pub(crate) start_immediately: bool,
}

/// Resolves the destination directory, target path (with `Ask` -> `Rename` fallback), worker
/// count, and start/paused mode for an `AutoStart` URL.
pub(crate) fn resolve_auto_start_plan(
    info: PreflightInfo,
    headers: Vec<(String, String)>,
    hints: &PreflightHints,
    settings: &Settings,
    categories: &[DownloadCategory],
    reserved_paths: &[PathBuf],
) -> AutoStartPlan {
    let matched_category = resolve_category(
        categories,
        &info.suggested_filename,
        Some(&info.final_url),
        settings.category_url_rule_precedence,
    );
    let out_dir = if settings.auto_categorize_folders
        && let Some(cat) = matched_category
    {
        effective_category_dir(cat, &settings.default_output_dir)
    } else {
        info.disambiguated_output_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| settings.default_output_dir.clone())
    };
    let collision_policy = effective_auto_collision_policy(settings.collision_policy);
    let resolution = resolve_target_path_with_reserved(
        &out_dir,
        &info.suggested_filename,
        collision_policy,
        reserved_paths,
    );
    let workers = if info.supports_ranges && !hints.single_stream && !hints.skip_probe {
        settings.max_workers.clamp(1, 32)
    } else {
        1
    };

    let mut request = DownloadRequest::new(info.original_url.clone(), &out_dir);
    request.output_path = Some(resolution.path);
    request.max_workers = workers;
    request.sync_on_complete = settings.sync_on_complete;
    request.headers = headers;
    request.known_content_length = info.content_length;
    request.skip_probe = hints.skip_probe;
    request.category_id = settings
        .auto_categorize_folders
        .then(|| matched_category.map(|c| c.id.clone()))
        .flatten();
    if !hints.skip_probe {
        request.preflight_probe = Some(info);
    }

    AutoStartPlan {
        request,
        start_immediately: !settings.auto_workflow_start_paused,
    }
}

/// Probes (unless `hints.skip_probe`), checks conflicts, resolves the `AutoStartPlan`, and
/// dispatches the resulting command to `EngineBridge`.
async fn execute_auto_start_workflow(
    bridge: &EngineBridge,
    url: String,
    headers: Vec<(String, String)>,
    hints: &PreflightHints,
    settings: &Settings,
    categories: &[DownloadCategory],
) -> Result<CommandOutcome, String> {
    let info = if hints.skip_probe {
        build_skip_probe_preflight_info(
            &url,
            hints,
            &settings.default_output_dir,
            settings.collision_policy,
        )
    } else {
        let probe_res = bridge
            .probe(url, settings.default_output_dir.clone(), headers.clone())
            .await;
        match probe_res {
            Ok(Ok(info)) => info,
            Ok(Err(err)) => return Err(format!("Auto-Start probe failed: {err}")),
            Err(_) => return Err("Auto-Start probe worker channel closed.".to_string()),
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

    let plan = resolve_auto_start_plan(info, headers, hints, settings, categories, reserved);
    let cmd = if plan.start_immediately {
        EngineCommand::Start {
            request: plan.request,
        }
    } else {
        EngineCommand::EnqueuePaused {
            request: plan.request,
        }
    };

    match bridge.execute(cmd).await {
        Ok(Ok(outcome)) => Ok(outcome),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err("Engine bridge channel closed".to_string()),
    }
}

/// Spawns the async `AutoStart` workflow orchestration and applies its outcome to `PosthazeApp`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dispatch_auto_start_workflow(
    bridge: EngineBridge,
    settings: Settings,
    categories: Vec<DownloadCategory>,
    url: String,
    headers: Vec<(String, String)>,
    hints: PreflightHints,
    main_window: AnyWindowHandle,
    cx: &mut Context<PosthazeApp>,
) {
    cx.spawn(async move |this, cx| {
        let outcome =
            match execute_auto_start_workflow(&bridge, url, headers, &hints, &settings, &categories)
                .await
            {
                Ok(outcome) => outcome,
                Err(err) => {
                    let _ = this.update(cx, |app, cx| {
                        app.set_status_banner(Some(err), cx);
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
            app.apply_auto_start_outcome(outcome, cx);
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use posthaze_engine::{DownloadWorkflow, Settings, WorkflowSource};

    use super::{WorkflowRoute, resolve_workflow_route};

    #[test]
    fn resolve_workflow_route_respects_source_override_precedence() {
        let mut settings = Settings::default();
        assert_eq!(
            resolve_workflow_route(&settings, WorkflowSource::BrowserCapture),
            WorkflowRoute::Preflight {
                open_progress_window_on_start: false
            }
        );
        assert_eq!(
            resolve_workflow_route(&settings, WorkflowSource::ManualAdd),
            WorkflowRoute::Preflight {
                open_progress_window_on_start: false
            }
        );

        settings.default_workflow = DownloadWorkflow::AutoStart;
        settings.browser_capture_workflow = Some(DownloadWorkflow::ProgressWindow);
        settings.manual_add_workflow = None;

        assert_eq!(
            resolve_workflow_route(&settings, WorkflowSource::BrowserCapture),
            WorkflowRoute::Preflight {
                open_progress_window_on_start: true
            }
        );
        assert_eq!(
            resolve_workflow_route(&settings, WorkflowSource::ManualAdd),
            WorkflowRoute::AutoStart
        );

        settings.manual_add_workflow = Some(DownloadWorkflow::Preflight);
        assert_eq!(
            resolve_workflow_route(&settings, WorkflowSource::ManualAdd),
            WorkflowRoute::Preflight {
                open_progress_window_on_start: false
            }
        );
    }

    #[test]
    fn effective_auto_collision_policy_maps_ask_to_rename() {
        use posthaze_engine::CollisionPolicy;

        assert_eq!(
            super::effective_auto_collision_policy(CollisionPolicy::Ask),
            CollisionPolicy::Rename
        );
        assert_eq!(
            super::effective_auto_collision_policy(CollisionPolicy::Rename),
            CollisionPolicy::Rename
        );
        assert_eq!(
            super::effective_auto_collision_policy(CollisionPolicy::Overwrite),
            CollisionPolicy::Overwrite
        );
    }

    #[test]
    fn resolve_auto_start_plan_routes_category_and_applies_ask_to_rename_fallback() {
        use std::fs;
        use posthaze_engine::{
            CollisionPolicy, PreflightInfo, default_builtin_categories,
        };
        use crate::preflight_window::PreflightHints;

        let base = std::env::temp_dir().join(format!(
            "posthaze-autostart-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let archives_dir = base.join("Archives");
        fs::create_dir_all(&archives_dir).unwrap();
        // Pre-create collision file in category folder so Rename must disambiguate.
        fs::write(archives_dir.join("bundle.zip"), b"existing").unwrap();

        let mut categories = default_builtin_categories();
        for cat in &mut categories {
            if cat.id == "archives" {
                cat.output_dir = Some(archives_dir.clone());
            }
        }

        let settings = Settings {
            default_output_dir: base.clone(),
            auto_categorize_folders: true,
            collision_policy: CollisionPolicy::Ask,
            auto_workflow_start_paused: true,
            max_workers: 6,
            ..Settings::default()
        };

        let info = PreflightInfo {
            original_url: "https://example.com/bundle.zip".to_string(),
            final_url: "https://cdn.example.com/bundle.zip".to_string(),
            suggested_filename: "bundle.zip".to_string(),
            disambiguated_output_path: base.join("bundle.zip"),
            content_length: Some(4096),
            supports_ranges: true,
            etag: None,
            last_modified: None,
            server_digest: None,
        };

        let plan = super::resolve_auto_start_plan(
            info,
            vec![("User-Agent".to_string(), "PosthazeTest".to_string())],
            &PreflightHints::default(),
            &settings,
            &categories,
            &[],
        );

        assert!(!plan.start_immediately);
        assert_eq!(plan.request.output_dir, archives_dir);
        assert_eq!(
            plan.request.output_path.as_deref(),
            Some(archives_dir.join("bundle (1).zip").as_path())
        );
        assert_eq!(plan.request.category_id.as_deref(), Some("archives"));
        assert_eq!(plan.request.max_workers, 6);
        assert!(!plan.request.skip_probe);
        assert!(plan.request.preflight_probe.is_some());

        // Also verify skip_probe synthesizes PreflightInfo and forces 1 worker.
        let skip_hints = PreflightHints {
            filename: Some("video.mp4".to_string()),
            total_bytes: Some(2048),
            single_stream: false,
            skip_probe: true,
            original_url: None,
            source_page_url: None,
        };
        let skip_info = super::build_skip_probe_preflight_info(
            "https://example.com/stream",
            &skip_hints,
            &base,
            CollisionPolicy::Ask,
        );
        assert_eq!(skip_info.suggested_filename, "video.mp4");
        assert_eq!(skip_info.content_length, Some(2048));
        assert!(!skip_info.supports_ranges);

        let mut no_cat_settings = settings;
        no_cat_settings.auto_categorize_folders = false;
        no_cat_settings.auto_workflow_start_paused = false;
        let skip_plan = super::resolve_auto_start_plan(
            skip_info,
            vec![],
            &skip_hints,
            &no_cat_settings,
            &categories,
            &[],
        );
        assert!(skip_plan.start_immediately);
        assert_eq!(skip_plan.request.output_dir, base);
        assert_eq!(skip_plan.request.max_workers, 1);
        assert!(skip_plan.request.skip_probe);
        assert!(skip_plan.request.preflight_probe.is_none());
        assert_eq!(skip_plan.request.category_id, None);

        let _ = fs::remove_dir_all(&base);
    }
}
