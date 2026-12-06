//! Unified URL workflow resolution and routing for incoming `Download` URLs.

use posthaze_engine::{DownloadWorkflow, Settings, WorkflowSource};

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
}
