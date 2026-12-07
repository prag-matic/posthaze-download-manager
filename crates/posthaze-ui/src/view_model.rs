//! Pure view-model logic for filtering, sorting, FIFO rank calculation, and formatting.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chronophoto_ui::motion::blend_hsla;
use chronophoto_ui::palette::ThemePalette;
use gpui_kit::Hsla;
use gpui_kit::assets::IconName;
use posthaze_engine::{
    DownloadCategory, DownloadId, DownloadRecord, DownloadState, EngineEvent, FailureKind,
    PersistedSpeedTelemetry, ProgressSnapshot, SegmentProgress, Settings,
    default_builtin_categories, resolve_category,
};

use crate::bridge::EngineSnapshot;

/// Resolved dual-tone colors for a download progress bar and its transient flashes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressBarColors {
    /// Writer-acknowledged disk checkpoint fill color.
    pub checkpoint: Hsla,
    /// In-flight network cursor fill color.
    pub inflight: Hsla,
    /// Border/divider flash color when dynamic work-stealing bisects a segment.
    pub split_flash: Hsla,
    /// Border flash color when a download transitions to `Completed`.
    pub completion_flash: Hsla,
}

/// Maps `state` and `palette` into cohesive accent-driven progress bar colors.
///
/// Active and probing downloads use `palette.accent` for the writer-acknowledged
/// checkpoint and a blended `accent`/`info` companion for the in-flight cursor.
/// Paused and queued downloads use a muted accent tint; terminal states retain
/// their semantic `success`, `danger`, or `muted` roles.
pub fn progress_bar_colors(state: DownloadState, palette: &ThemePalette) -> ProgressBarColors {
    let accent = palette.accent.hsla();
    let info = palette.info.hsla();
    let success = palette.success.hsla();
    let warning = palette.warning.hsla();
    let danger = palette.danger.hsla();
    let muted = palette.surface_muted.hsla();

    let (checkpoint, inflight) = match state {
        DownloadState::Active | DownloadState::Probing => {
            (accent, blend_hsla(accent, info, 0.35).opacity(0.55))
        }
        DownloadState::Paused | DownloadState::Queued => {
            (blend_hsla(accent, muted, 0.55), accent.opacity(0.25))
        }
        DownloadState::Completed => (success, Hsla::transparent_black()),
        DownloadState::Failed => (danger, danger.opacity(0.35)),
        DownloadState::Cancelled => (muted.opacity(0.55), Hsla::transparent_black()),
    };

    ProgressBarColors {
        checkpoint,
        inflight,
        split_flash: warning,
        completion_flash: success,
    }
}

/// Default width (in logical pixels) of the left filter & telemetry rail.
pub const DEFAULT_SIDEBAR_WIDTH: f32 = 170.0;
/// Maximum allowed expanded width (in logical pixels) of the left filter & telemetry rail.
pub const MAX_SIDEBAR_WIDTH: f32 = 170.0;
/// Width (in logical pixels) of the collapsed left icon rail.
pub const RAIL_SIDEBAR_WIDTH: f32 = 52.0;
/// Width (in logical pixels) below which the sidebar renders its compact icon-rail layout.
pub const SIDEBAR_RAIL_LAYOUT_THRESHOLD: f32 = 130.0;
/// Magnetic snap radius (in logical pixels) around the two sidebar snap points
/// ([`RAIL_SIDEBAR_WIDTH`] and [`DEFAULT_SIDEBAR_WIDTH`]).
pub const SIDEBAR_MAGNETIC_SNAP_RADIUS: f32 = 8.0;

/// Default height (in logical pixels) of the bottom selected-download inspector.
pub const DEFAULT_INSPECTOR_HEIGHT: f32 = 240.0;
/// Minimum allowed expanded height (in logical pixels) of the bottom selected-download inspector.
pub const MIN_INSPECTOR_HEIGHT: f32 = 150.0;
/// Maximum allowed height (in logical pixels) of the bottom selected-download inspector.
pub const MAX_INSPECTOR_HEIGHT: f32 = 460.0;
/// Height (in logical pixels) of the collapsed bottom inspector summary strip.
pub const COLLAPSED_INSPECTOR_HEIGHT: f32 = 28.0;
/// Dragging shorter than this threshold snaps the inspector to its collapsed strip.
pub const INSPECTOR_COLLAPSE_SNAP_THRESHOLD: f32 = 90.0;
/// Magnetic snap radius (in logical pixels) around canonical inspector landmarks.
pub const INSPECTOR_MAGNETIC_SNAP_RADIUS: f32 = 8.0;

/// Snaps `value` to `target` when within `radius`, returning `(snapped_value, did_snap)`.
pub fn apply_magnetic_detent(value: f32, target: f32, radius: f32) -> (f32, bool) {
    if (value - target).abs() <= radius {
        (target, true)
    } else {
        (value, false)
    }
}

/// Clamps the left sidebar width to `[RAIL_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH]`.
pub fn clamp_sidebar_width(width: f32) -> f32 {
    width.clamp(RAIL_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH)
}

/// Resolves `(collapsed, expanded_width, did_snap)` while dragging the left sidebar divider.
///
/// Resizing is freeform across `[RAIL_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH]` with only two
/// magnetic snap points: [`RAIL_SIDEBAR_WIDTH`] (collapsed rail) and
/// [`DEFAULT_SIDEBAR_WIDTH`]. When snapped to the rail, `previous_expanded_width` is
/// preserved (or defaulted to [`DEFAULT_SIDEBAR_WIDTH`] if it was too narrow) so the
/// expand button restores a readable width.
pub fn resolve_sidebar_drag(dragged_width: f32, previous_expanded_width: f32) -> (bool, f32, bool) {
    let clamped = clamp_sidebar_width(dragged_width);
    let (rail_snapped, did_snap_rail) =
        apply_magnetic_detent(clamped, RAIL_SIDEBAR_WIDTH, SIDEBAR_MAGNETIC_SNAP_RADIUS);
    if did_snap_rail {
        let _ = rail_snapped;
        let restored = if previous_expanded_width > SIDEBAR_RAIL_LAYOUT_THRESHOLD {
            clamp_sidebar_width(previous_expanded_width)
        } else {
            DEFAULT_SIDEBAR_WIDTH
        };
        return (true, restored, true);
    }

    let (default_snapped, did_snap_default) =
        apply_magnetic_detent(clamped, DEFAULT_SIDEBAR_WIDTH, SIDEBAR_MAGNETIC_SNAP_RADIUS);
    (false, default_snapped, did_snap_default)
}

/// Clamps the bottom inspector height to `[MIN_INSPECTOR_HEIGHT, MAX_INSPECTOR_HEIGHT]`.
pub fn clamp_inspector_height(height: f32) -> f32 {
    height.clamp(MIN_INSPECTOR_HEIGHT, MAX_INSPECTOR_HEIGHT)
}

/// Resolves `(collapsed, expanded_height)` while dragging the bottom inspector divider.
/// Dragging below [`INSPECTOR_COLLAPSE_SNAP_THRESHOLD`] snaps to the collapsed strip while
/// preserving `previous_expanded_height`.
pub fn resolve_inspector_drag(dragged_height: f32, previous_expanded_height: f32) -> (bool, f32) {
    if dragged_height < INSPECTOR_COLLAPSE_SNAP_THRESHOLD {
        (true, clamp_inspector_height(previous_expanded_height))
    } else {
        (false, clamp_inspector_height(dragged_height))
    }
}

/// Adaptive layout breakpoints and clamped inspector height for the current right-column size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutProfile {
    pub show_speed: bool,
    pub show_eta: bool,
    pub show_segs: bool,
    pub compact_toolbar: bool,
    pub progress_col_width: f32,
    pub effective_inspector_height: f32,
}

impl LayoutProfile {
    /// Applies persisted `Settings` column and toolbar-label preferences onto this responsive profile.
    pub fn with_settings(mut self, settings: &Settings) -> Self {
        self.show_speed &= settings.ui_show_speed_col;
        self.show_eta &= settings.ui_show_eta_col;
        self.show_segs &= settings.ui_show_segs_col;
        self.compact_toolbar |= !settings.ui_show_toolbar_labels;
        self
    }
}

/// Computes adaptive table/toolbar visibility and viewport-safe inspector height.
pub fn compute_layout_profile(
    right_width: f32,
    viewport_height: f32,
    inspector_height: f32,
) -> LayoutProfile {
    let show_speed = right_width >= 660.0;
    let show_eta = right_width >= 820.0;
    let show_segs = right_width >= 760.0;
    let compact_toolbar = right_width < 740.0;
    let progress_col_width = if right_width < 700.0 { 192.0 } else { 210.0 };
    let max_for_viewport = (viewport_height - 250.0).max(MIN_INSPECTOR_HEIGHT);
    let effective_inspector_height = clamp_inspector_height(inspector_height).min(max_for_viewport);
    LayoutProfile {
        show_speed,
        show_eta,
        show_segs,
        compact_toolbar,
        progress_col_width,
        effective_inspector_height,
    }
}

/// Sidebar queue filter categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterTab {
    All,
    Active,
    Queued,
    Paused,
    Completed,
    Failed,
}

impl FilterTab {
    /// Human-readable label for the left filter rail.
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Transfers",
            Self::Active => "Active",
            Self::Queued => "Queued",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
        }
    }

    /// Returns whether `state` matches this filter tab.
    pub fn matches(self, state: DownloadState) -> bool {
        match self {
            Self::All => true,
            Self::Active => matches!(state, DownloadState::Active | DownloadState::Probing),
            Self::Queued => state == DownloadState::Queued,
            Self::Paused => state == DownloadState::Paused,
            Self::Completed => state == DownloadState::Completed,
            Self::Failed => state == DownloadState::Failed,
        }
    }
}

/// Sortable columns in the `Downloads` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    State,
    Filename,
    Size,
    Progress,
    Speed,
    CreatedAt,
}

/// Sort direction for the `Downloads` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

impl SortDirection {
    /// Flips ascending <-> descending.
    pub fn toggle(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

/// Merged persisted + live telemetry state for a single `Download` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRowView {
    pub id: DownloadId,
    pub url: String,
    pub final_url: Option<String>,
    pub filename: String,
    pub output_path: Option<PathBuf>,
    pub state: DownloadState,
    pub bytes_downloaded: u64,
    pub checkpointed_bytes: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_sec: u64,
    pub eta_secs: Option<u64>,
    pub active_workers: usize,
    pub segment_count: usize,
    pub supports_ranges: bool,
    pub sync_on_complete: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub error_message: Option<String>,
    pub is_resource_changed: bool,
    pub fifo_rank: Option<usize>,
    pub created_at: i64,
    pub updated_at: i64,
    pub category_id: Option<String>,
    pub speed_limit_kib: u64,
}

impl DownloadRowView {
    /// Builds a row view from a persisted [`DownloadRecord`], optional live [`ProgressSnapshot`],
    /// and persisted `Segment` count.
    pub fn from_record(
        record: &DownloadRecord,
        live: Option<&ProgressSnapshot>,
        persisted_segment_count: usize,
        fifo_rank: Option<usize>,
    ) -> Self {
        let state = live.map_or(record.state, |s| s.state);
        let bytes_downloaded = live.map_or(record.bytes_downloaded, |s| s.bytes_downloaded);
        let total_bytes = live.and_then(|s| s.total_bytes).or(record.content_length);
        let bytes_per_sec = live.map_or(0, |s| s.bytes_per_sec);
        let eta_secs = live.and_then(|s| s.eta_secs);
        let active_workers = live.map_or(0, |s| s.active_workers);
        let live_segments: &[SegmentProgress] = live
            .filter(|s| !s.segments.is_empty())
            .map_or(&[], |s| s.segments.as_slice());

        let checkpointed_bytes = if state == DownloadState::Completed {
            bytes_downloaded
        } else if !live_segments.is_empty() {
            live_segments
                .iter()
                .map(|s| s.checkpointed_cursor.saturating_sub(s.start))
                .sum()
        } else {
            record.bytes_downloaded.min(bytes_downloaded)
        };
        let segment_count = if !live_segments.is_empty() {
            live_segments.len()
        } else {
            persisted_segment_count
        };

        let filename = derive_display_filename(record);
        let is_resource_changed = state == DownloadState::Failed
            && record.failure_kind() == Some(FailureKind::ResourceChanged);

        Self {
            id: record.id.clone(),
            url: record.url.clone(),
            final_url: record.final_url.clone(),
            filename,
            output_path: record.output_path.clone(),
            state,
            bytes_downloaded,
            checkpointed_bytes,
            total_bytes,
            bytes_per_sec,
            eta_secs,
            active_workers,
            segment_count,
            supports_ranges: record.supports_ranges,
            sync_on_complete: record.sync_on_complete,
            etag: record.etag.clone(),
            last_modified: record.last_modified.clone(),
            error_message: record.error_message.clone(),
            is_resource_changed,
            fifo_rank,
            created_at: record.created_at,
            updated_at: record.updated_at,
            category_id: record.category_id.clone(),
            speed_limit_kib: record.speed_limit_kib,
        }
    }

    /// Returns the explicit `category_id` if present, or resolves one dynamically from filename/URL.
    pub fn effective_category_id<'a>(
        &'a self,
        categories: &'a [DownloadCategory],
        url_rule_precedence: bool,
    ) -> Option<&'a str> {
        if let Some(id) = self.category_id.as_deref()
            && categories.iter().any(|c| c.id == id)
        {
            return Some(id);
        }
        resolve_category(
            categories,
            &self.filename,
            self.final_url.as_deref().or(Some(&self.url)),
            url_rule_precedence,
        )
        .map(|c| c.id.as_str())
    }

    /// Updates live progress metrics on this row in place without reallocating metadata strings.
    ///
    /// Returns `true` if `state` changed (which may affect active filter membership or State sort).
    pub fn apply_live_snapshot(&mut self, live: &ProgressSnapshot) -> bool {
        let state_changed = self.state != live.state;
        self.state = live.state;
        self.bytes_downloaded = live.bytes_downloaded;
        if live.total_bytes.is_some() {
            self.total_bytes = live.total_bytes;
        }
        self.bytes_per_sec = live.bytes_per_sec;
        self.eta_secs = live.eta_secs;
        self.active_workers = live.active_workers;
        if live.state == DownloadState::Completed {
            self.checkpointed_bytes = live.bytes_downloaded;
        } else if !live.segments.is_empty() {
            self.checkpointed_bytes = live
                .segments
                .iter()
                .map(|s| s.checkpointed_cursor.saturating_sub(s.start))
                .sum();
            self.segment_count = live.segments.len();
        }
        state_changed
    }

    /// Fraction `[0.0, 1.0]` of writer-acknowledged `Checkpoint` bytes.
    pub fn checkpoint_ratio(&self) -> f32 {
        match self.total_bytes {
            Some(total) if total > 0 => {
                (self.checkpointed_bytes as f64 / total as f64).clamp(0.0, 1.0) as f32
            }
            _ if self.state == DownloadState::Completed => 1.0,
            _ => 0.0,
        }
    }

    /// Fraction `[0.0, 1.0]` of total received bytes (checkpointed + in-flight).
    pub fn total_ratio(&self) -> f32 {
        match self.total_bytes {
            Some(total) if total > 0 => {
                (self.bytes_downloaded as f64 / total as f64).clamp(0.0, 1.0) as f32
            }
            _ if self.state == DownloadState::Completed => 1.0,
            _ => 0.0,
        }
    }
}

/// Derives a display filename from `output_path` or the URL path.
pub fn derive_display_filename(record: &DownloadRecord) -> String {
    if let Some(name) = record
        .output_path
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
    {
        return name.to_string();
    }
    let clean = record
        .url
        .split(['?', '#'])
        .next()
        .unwrap_or(&record.url);
    clean
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("download.bin")
        .to_string()
}

/// Computes 1-based FIFO ordinal rank (`#1`, `#2`, ...) for `Queued` `Download`s.
pub fn compute_fifo_ranks(
    records: &[DownloadRecord],
    live_map: &HashMap<DownloadId, ProgressSnapshot>,
) -> HashMap<DownloadId, usize> {
    let mut queued: Vec<&DownloadRecord> = records
        .iter()
        .filter(|rec| {
            let st = live_map.get(&rec.id).map_or(rec.state, |s| s.state);
            st == DownloadState::Queued
        })
        .collect();
    // `list_downloads()` is newest-first; oldest-first is FIFO admission order.
    queued.sort_by_key(|rec| rec.created_at);
    queued
        .into_iter()
        .enumerate()
        .map(|(idx, rec)| (rec.id.clone(), idx + 1))
        .collect()
}

/// Lucide state icon and short label for a [`DownloadState`].
pub fn state_icon(state: DownloadState) -> (IconName, &'static str) {
    match state {
        DownloadState::Queued => (IconName::Clock, "QUEUED"),
        DownloadState::Probing => (IconName::LoaderCircle, "PROBING"),
        DownloadState::Active => (IconName::ArrowDown, "ACTIVE"),
        DownloadState::Paused => (IconName::Pause, "PAUSED"),
        DownloadState::Completed => (IconName::CircleCheck, "DONE"),
        DownloadState::Failed => (IconName::TriangleAlert, "FAILED"),
        DownloadState::Cancelled => (IconName::CircleX, "CANCELLED"),
    }
}

/// Formats a byte count using binary IEC units (`B`, `KiB`, `MiB`, `GiB`).
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats throughput in `MiB/s` or `KiB/s`.
pub fn format_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec == 0 {
        return "—".to_string();
    }
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    let bps = bytes_per_sec as f64;
    if bps >= MIB {
        format!("{:.1} MiB/s", bps / MIB)
    } else if bps >= KIB {
        format!("{:.0} KiB/s", bps / KIB)
    } else {
        format!("{bytes_per_sec} B/s")
    }
}

/// Formats remaining seconds into `HH:MM:SS` or `MM:SS`.
pub fn format_eta(eta_secs: Option<u64>) -> String {
    let Some(secs) = eta_secs else {
        return "—".to_string();
    };
    format_duration_hms(secs)
}

/// Formats a duration in seconds as `HH:MM:SS` (when ≥ 1h) or `MM:SS`.
pub fn format_duration_hms(secs: u64) -> String {
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let rem = secs % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{rem:02}")
    } else {
        format!("{mins:02}:{rem:02}")
    }
}

/// Formats a Unix timestamp (seconds) as `YYYY-MM-DD HH:MM:SS` in local time.
///
/// Returns `"—"` when `unix_secs <= 0`.
pub fn format_unix_timestamp_local(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return "—".to_string();
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{
            FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime,
        };
        const WINDOWS_TICK: i64 = 10_000_000;
        const SEC_TO_UNIX_EPOCH: i64 = 11_644_473_600;
        if let Some(ticks) = unix_secs
            .checked_add(SEC_TO_UNIX_EPOCH)
            .and_then(|s| s.checked_mul(WINDOWS_TICK))
            && ticks >= 0
        {
            let ticks_u64 = ticks as u64;
            let ft = FILETIME {
                dwLowDateTime: (ticks_u64 & 0xFFFF_FFFF) as u32,
                dwHighDateTime: (ticks_u64 >> 32) as u32,
            };
            let mut utc_st = SYSTEMTIME::default();
            let mut local_st = SYSTEMTIME::default();
            // SAFETY: Win32 FILETIME/SYSTEMTIME pointers are valid stack structs.
            unsafe {
                if FileTimeToSystemTime(&ft, &mut utc_st).is_ok()
                    && SystemTimeToTzSpecificLocalTime(None, &utc_st, &mut local_st).is_ok()
                {
                    return format!(
                        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                        local_st.wYear,
                        local_st.wMonth,
                        local_st.wDay,
                        local_st.wHour,
                        local_st.wMinute,
                        local_st.wSecond
                    );
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        let time_t = unix_secs as libc::time_t;
        let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
        // SAFETY: `time_t` is a valid stack `time_t` and `tm` is a valid out-pointer.
        let res = unsafe { libc::localtime_r(&time_t, tm.as_mut_ptr()) };
        if !res.is_null() {
            // SAFETY: `localtime_r` returned non-null, so `tm` is initialized.
            let tm = unsafe { tm.assume_init() };
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                tm.tm_year + 1900,
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min,
                tm.tm_sec
            );
        }
    }
    format_unix_timestamp_utc(unix_secs)
}

/// Pure-Rust UTC fallback formatter (`YYYY-MM-DD HH:MM:SS UTC`).
pub fn format_unix_timestamp_utc(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return "—".to_string();
    }
    let days = unix_secs.div_euclid(86_400);
    let rem = unix_secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;

    // Howard Hinnant civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02}:{sec:02} UTC")
}

/// Active view tab inside the bottom Selected Download Inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    Telemetry,
    Segments,
    Ledger,
}

/// Maximum number of throughput samples retained per download for the inspector speed graph.
pub const SPEED_HISTORY_CAPACITY: usize = 120;
const SPEED_SAMPLE_MIN_INTERVAL: Duration = Duration::from_millis(250);

/// Rolling throughput history and session timing telemetry for a single download.
#[derive(Debug, Clone, Default)]
pub struct SpeedHistory {
    pub samples: VecDeque<u64>,
    pub peak_bytes_per_sec: u64,
    sum_bytes_per_sec: u128,
    sample_count: u64,
    last_sample_at: Option<Instant>,
    pub base_elapsed_secs: u64,
    pub active_started_at: Option<Instant>,
}

impl SpeedHistory {
    /// Hydrates a [`SpeedHistory`] from persisted SQLite telemetry.
    pub fn from_persisted(p: &PersistedSpeedTelemetry) -> Self {
        let sample_count = p.samples.len() as u64;
        let sum_bytes_per_sec =
            u128::from(p.avg_bytes_per_sec).saturating_mul(u128::from(sample_count));
        Self {
            samples: p.samples.iter().copied().collect(),
            peak_bytes_per_sec: p.peak_bytes_per_sec,
            sum_bytes_per_sec,
            sample_count,
            last_sample_at: None,
            base_elapsed_secs: p.active_elapsed_secs,
            active_started_at: None,
        }
    }

    /// Records a live progress sample, throttling dense bursts to [`SPEED_SAMPLE_MIN_INTERVAL`].
    pub fn record(&mut self, bytes_per_sec: u64, state: DownloadState, now: Instant) {
        if state == DownloadState::Active {
            if self.active_started_at.is_none() {
                self.active_started_at = Some(now);
            }
        } else if let Some(start) = self.active_started_at.take() {
            self.base_elapsed_secs = self
                .base_elapsed_secs
                .saturating_add(now.saturating_duration_since(start).as_secs());
            self.last_sample_at = None;
        }

        if state != DownloadState::Active {
            return;
        }

        if bytes_per_sec > self.peak_bytes_per_sec {
            self.peak_bytes_per_sec = bytes_per_sec;
        }

        let should_push = match self.last_sample_at {
            None => true,
            Some(prev) => now.saturating_duration_since(prev) >= SPEED_SAMPLE_MIN_INTERVAL,
        };
        if should_push {
            if self.samples.len() >= SPEED_HISTORY_CAPACITY {
                self.samples.pop_front();
            }
            self.samples.push_back(bytes_per_sec);
            self.sum_bytes_per_sec = self.sum_bytes_per_sec.saturating_add(u128::from(bytes_per_sec));
            self.sample_count = self.sample_count.saturating_add(1);
            self.last_sample_at = Some(now);
        } else if let Some(last) = self.samples.back_mut() {
            // Keep the newest point responsive between sample intervals.
            *last = bytes_per_sec;
        }
    }

    /// Returns the session-wide mean throughput in bytes/sec.
    pub fn average_bytes_per_sec(&self) -> u64 {
        if self.sample_count == 0 {
            return 0;
        }
        (self.sum_bytes_per_sec / u128::from(self.sample_count)) as u64
    }

    /// Computes a smoothed moving-average series aligned with `self.samples`.
    pub fn moving_average_series(&self, window: usize) -> Vec<u64> {
        let w = window.max(1);
        let mut out = Vec::with_capacity(self.samples.len());
        let mut running: u128 = 0;
        for (i, &val) in self.samples.iter().enumerate() {
            running += u128::from(val);
            if i >= w {
                running -= u128::from(self.samples[i - w]);
            }
            let denom = (i + 1).min(w) as u128;
            out.push((running / denom) as u64);
        }
        out
    }

    /// Returns cumulative active download seconds (persisted base + current active run).
    pub fn session_elapsed_secs(&self, now: Instant) -> Option<u64> {
        if let Some(start) = self.active_started_at {
            return Some(
                self.base_elapsed_secs
                    .saturating_add(now.saturating_duration_since(start).as_secs()),
            );
        }
        if self.base_elapsed_secs > 0 || self.sample_count > 0 {
            return Some(self.base_elapsed_secs);
        }
        None
    }
}

/// Filters and sorts [`DownloadRowView`] items for the center table.
#[cfg(test)]
pub fn filter_and_sort_rows(
    rows: &[DownloadRowView],
    filter: FilterTab,
    sort_col: SortColumn,
    sort_dir: SortDirection,
) -> Vec<DownloadRowView> {
    filter_and_sort_rows_with_query(rows, filter, "", sort_col, sort_dir)
}

fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(n.len())
        .any(|w| w.eq_ignore_ascii_case(n))
}

fn cmp_ascii_case_insensitive(a: &str, b: &str) -> std::cmp::Ordering {
    for (ba, bb) in a.bytes().zip(b.bytes()) {
        let ord = ba.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn compare_rows(
    a: &DownloadRowView,
    b: &DownloadRowView,
    sort_col: SortColumn,
    sort_dir: SortDirection,
) -> std::cmp::Ordering {
    let ord = match sort_col {
        SortColumn::State => a.state.as_str().cmp(b.state.as_str()),
        SortColumn::Filename => cmp_ascii_case_insensitive(&a.filename, &b.filename),
        SortColumn::Size => a
            .total_bytes
            .unwrap_or(a.bytes_downloaded)
            .cmp(&b.total_bytes.unwrap_or(b.bytes_downloaded)),
        SortColumn::Progress => a
            .total_ratio()
            .partial_cmp(&b.total_ratio())
            .unwrap_or(std::cmp::Ordering::Equal),
        SortColumn::Speed => a.bytes_per_sec.cmp(&b.bytes_per_sec),
        SortColumn::CreatedAt => a.created_at.cmp(&b.created_at),
    };
    match sort_dir {
        SortDirection::Ascending => ord,
        SortDirection::Descending => ord.reverse(),
    }
}

/// Filters `rows` by tab and optional search `query` (matching filename or URL), then sorts.
#[cfg(test)]
pub fn filter_and_sort_rows_with_query(
    rows: &[DownloadRowView],
    filter: FilterTab,
    query: &str,
    sort_col: SortColumn,
    sort_dir: SortDirection,
) -> Vec<DownloadRowView> {
    let q = query.trim().to_ascii_lowercase();
    let mut out: Vec<DownloadRowView> = rows
        .iter()
        .filter(|r| {
            filter.matches(r.state)
                && (q.is_empty()
                    || contains_ascii_case_insensitive(&r.filename, &q)
                    || contains_ascii_case_insensitive(&r.url, &q))
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| compare_rows(a, b, sort_col, sort_dir));
    out
}

/// Normalized geometry for rendering a `Segment` inside the **Graduated Interval Byte-Map Ruler**.
#[derive(Debug, Clone, PartialEq)]
pub struct ByteMapSegment {
    pub id: usize,
    pub start: u64,
    pub end: Option<u64>,
    pub width_ratio: f32,
    pub checkpoint_fill_ratio: f32,
    pub inflight_fill_ratio: f32,
    pub completed: bool,
}

/// Normalizes `SegmentProgress` entries into proportional `[0.0, 1.0]` bar widths and dual-tone fills.
pub fn normalize_byte_map_segments(
    segments: &[SegmentProgress],
    total_bytes: Option<u64>,
    state: DownloadState,
) -> Vec<ByteMapSegment> {
    if total_bytes == Some(0) || (segments.is_empty() && state == DownloadState::Completed) {
        let done = state == DownloadState::Completed;
        return vec![ByteMapSegment {
            id: 0,
            start: 0,
            end: total_bytes,
            width_ratio: 1.0,
            checkpoint_fill_ratio: if done { 1.0 } else { 0.0 },
            inflight_fill_ratio: 0.0,
            completed: done,
        }];
    }

    if segments.is_empty() {
        return Vec::new();
    }

    let mut ordered = segments.to_vec();
    ordered.sort_by_key(|s| s.start);

    if let Some(total) = total_bytes
        && total > 0
        && ordered.iter().all(|s| s.end.is_some())
    {
        return ordered
            .into_iter()
            .map(|seg| {
                let end = seg.end.unwrap_or(total);
                let raw_span = end.saturating_sub(seg.start);
                let span = raw_span.max(1);
                let cp_bytes = if seg.completed || state == DownloadState::Completed {
                    raw_span
                } else {
                    seg.checkpointed_cursor.saturating_sub(seg.start).min(raw_span)
                };
                let cur_bytes = if seg.completed || state == DownloadState::Completed {
                    raw_span
                } else {
                    seg.cursor
                        .saturating_sub(seg.start)
                        .min(raw_span)
                        .max(cp_bytes)
                };
                ByteMapSegment {
                    id: seg.id,
                    start: seg.start,
                    end: Some(end),
                    width_ratio: (raw_span as f64 / total as f64).clamp(0.0, 1.0) as f32,
                    checkpoint_fill_ratio: (cp_bytes as f64 / span as f64).clamp(0.0, 1.0) as f32,
                    inflight_fill_ratio: ((cur_bytes - cp_bytes) as f64 / span as f64)
                        .clamp(0.0, 1.0) as f32,
                    completed: seg.completed || state == DownloadState::Completed,
                }
            })
            .collect();
    }

    // Unknown total size / single-stream mode.
    let seg = &ordered[0];
    let denom = seg.cursor.max(1);
    let cp = seg.checkpointed_cursor.min(seg.cursor);
    let inflight = seg.cursor.saturating_sub(cp);
    vec![ByteMapSegment {
        id: seg.id,
        start: seg.start,
        end: seg.end,
        width_ratio: 1.0,
        checkpoint_fill_ratio: (cp as f64 / denom as f64).clamp(0.0, 1.0) as f32,
        inflight_fill_ratio: (inflight as f64 / denom as f64).clamp(0.0, 1.0) as f32,
        completed: seg.completed || state == DownloadState::Completed,
    }]
}

/// Validates and parses user-edited `Settings` form fields.
#[cfg(test)]
pub fn parse_settings_inputs(
    default_output_dir: &str,
    max_workers_str: &str,
    max_concurrent_str: &str,
    sync_on_complete: bool,
) -> Result<Settings, String> {
    let dir = default_output_dir.trim();
    if dir.is_empty() {
        return Err("Default output directory cannot be empty.".to_string());
    }
    let max_workers: usize = max_workers_str
        .trim()
        .parse()
        .map_err(|_| "Max workers must be a number between 1 and 32.".to_string())?;
    if !(1..=32).contains(&max_workers) {
        return Err("Max workers must be between 1 and 32.".to_string());
    }
    let max_concurrent_downloads: usize = max_concurrent_str
        .trim()
        .parse()
        .map_err(|_| "Max concurrent downloads must be at least 1.".to_string())?;
    if max_concurrent_downloads == 0 {
        return Err("Max concurrent downloads must be at least 1.".to_string());
    }
    Ok(Settings {
        default_output_dir: PathBuf::from(dir),
        max_workers,
        max_concurrent_downloads,
        sync_on_complete,
        ..Settings::default()
    })
}

/// Modal/focus context used to resolve global keyboard shortcut precedence.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyboardContext {
    pub has_confirm_modal: bool,
    pub has_preflight_resolved: bool,
    pub has_any_preflight: bool,
    pub has_file_op_modal: bool,
    pub url_input_focused: bool,
}

/// High-level action resolved from a key press and UI overlay/focus state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardAction {
    DismissOverlays,
    ConfirmActiveModal,
    StepSelection(isize),
    TriggerPrimaryAction,
    RequestDeleteSelected,
    None,
}

/// Resolves global keyboard shortcut precedence (`Escape` > `Enter` > focus guard > list navigation).
pub fn resolve_keyboard_action(key: &str, ctx: KeyboardContext) -> KeyboardAction {
    if key == "escape" {
        return KeyboardAction::DismissOverlays;
    }
    if key == "enter"
        && (ctx.has_confirm_modal || ctx.has_preflight_resolved || ctx.has_file_op_modal)
    {
        return KeyboardAction::ConfirmActiveModal;
    }
    if ctx.has_confirm_modal
        || ctx.has_any_preflight
        || ctx.has_file_op_modal
        || ctx.url_input_focused
    {
        return KeyboardAction::None;
    }
    match key {
        "up" => KeyboardAction::StepSelection(-1),
        "down" => KeyboardAction::StepSelection(1),
        "space" => KeyboardAction::TriggerPrimaryAction,
        "delete" => KeyboardAction::RequestDeleteSelected,
        _ => KeyboardAction::None,
    }
}

/// Aggregated queue telemetry rendered in the main window [`StatusBar`](chronophoto_ui::components::layout::StatusBar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusBarTelemetry {
    pub total_count: usize,
    pub active_count: usize,
    pub queued_count: usize,
    pub paused_count: usize,
    pub completed_count: usize,
    pub failed_count: usize,
    pub active_workers: usize,
    pub total_speed: u64,
    pub max_concurrent: usize,
}

impl StatusBarTelemetry {
    /// Formats the start-slot queue summary string.
    pub fn queue_summary(&self) -> String {
        if self.total_count == 0 {
            return "QUEUE EMPTY".to_string();
        }
        let mut parts = vec![
            format!("{} TOTAL", self.total_count),
            format!("{} ACTIVE", self.active_count),
        ];
        if self.queued_count > 0 {
            parts.push(format!("{} QUEUED", self.queued_count));
        }
        if self.paused_count > 0 {
            parts.push(format!("{} PAUSED", self.paused_count));
        }
        if self.completed_count > 0 {
            parts.push(format!("{} DONE", self.completed_count));
        }
        if self.failed_count > 0 {
            parts.push(format!("{} FAILED", self.failed_count));
        }
        parts.join(" · ")
    }

    /// Formats the center-slot aggregate speed string.
    pub fn speed_summary(&self) -> String {
        if self.active_count > 0 {
            format_speed(self.total_speed)
        } else {
            "IDLE".to_string()
        }
    }

    /// Formats the end-slot active workers and slot capacity string.
    pub fn workers_summary(&self) -> String {
        format!(
            "WORKERS {} · SLOTS {}/{}",
            self.active_workers, self.active_count, self.max_concurrent
        )
    }
}

/// Computes [`StatusBarTelemetry`] from the current `Download` rows and concurrency limit.
pub fn compute_status_bar_telemetry(
    rows: &[DownloadRowView],
    max_concurrent: usize,
) -> StatusBarTelemetry {
    let mut telemetry = StatusBarTelemetry {
        total_count: rows.len(),
        active_count: 0,
        queued_count: 0,
        paused_count: 0,
        completed_count: 0,
        failed_count: 0,
        active_workers: 0,
        total_speed: 0,
        max_concurrent,
    };
    for row in rows {
        match row.state {
            DownloadState::Active | DownloadState::Probing => {
                telemetry.active_count += 1;
                telemetry.active_workers += row.active_workers;
                telemetry.total_speed = telemetry.total_speed.saturating_add(row.bytes_per_sec);
            }
            DownloadState::Queued => telemetry.queued_count += 1,
            DownloadState::Paused => telemetry.paused_count += 1,
            DownloadState::Completed => telemetry.completed_count += 1,
            DownloadState::Failed => telemetry.failed_count += 1,
            DownloadState::Cancelled => {}
        }
    }
    telemetry
}

/// Primary action triggered by Space or a row's primary button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrimaryDownloadAction {
    Pause(DownloadId),
    Resume(DownloadId),
    RestartFresh(DownloadId),
}

/// Structured desktop notification payloads emitted by [`QueueController`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastEvent {
    Started {
        id: DownloadId,
        filename: String,
        output_path: Option<PathBuf>,
        total_bytes: Option<u64>,
    },
    Completed {
        id: DownloadId,
        filename: String,
        output_path: Option<PathBuf>,
        total_bytes: Option<u64>,
    },
    Failed {
        id: DownloadId,
        filename: String,
        error: Option<String>,
        failure_kind: Option<FailureKind>,
        resumable: bool,
    },
}

/// Side effects emitted by [`QueueController`] for the GPUI shell to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiEffect {
    RefreshFromEngine,
    ResumeDownload(DownloadId),
    ShowToast(ToastEvent),
    RunCompletionHook { path: PathBuf },
    LoadSegments(DownloadId),
}

const MAX_PERSISTED_SEGMENT_CACHE: usize = 8;

/// Memoized derived table rows and filtered/sorted indices for [`QueueController`].
#[derive(Debug)]
struct QueueProjectionCache {
    all_rows: Vec<DownloadRowView>,
    row_index: HashMap<DownloadId, usize>,
    visible_indices: Vec<usize>,
    visible_ids: std::sync::Arc<Vec<DownloadId>>,
    filter: FilterTab,
    category_filter: Option<String>,
    search_query: String,
    sort_col: SortColumn,
    sort_dir: SortDirection,
    rows_dirty: bool,
    view_dirty: bool,
    rebuild_count: u64,
}

impl Default for QueueProjectionCache {
    fn default() -> Self {
        Self {
            all_rows: Vec::new(),
            row_index: HashMap::new(),
            visible_indices: Vec::new(),
            visible_ids: std::sync::Arc::new(Vec::new()),
            filter: FilterTab::All,
            category_filter: None,
            search_query: String::new(),
            sort_col: SortColumn::CreatedAt,
            sort_dir: SortDirection::Descending,
            rows_dirty: true,
            view_dirty: true,
            rebuild_count: 0,
        }
    }
}

/// Outcome of applying `AutoStart` UI preferences after a `Download` is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoStartUiOutcome {
    /// Whether the newly created `Download` row was selected.
    pub selected: bool,
    /// Whether the bottom inspector transitioned from collapsed to expanded.
    pub expanded_inspector: bool,
}

/// Headless state and decision controller for the `Download` `Queue` UI.
#[derive(Debug)]
pub struct QueueController {
    pub records: Vec<DownloadRecord>,
    pub live_map: HashMap<DownloadId, ProgressSnapshot>,
    pub segment_counts: HashMap<DownloadId, usize>,
    pub persisted_segments: HashMap<DownloadId, Vec<SegmentProgress>>,
    persisted_segments_order: Vec<DownloadId>,
    pub speed_history: HashMap<DownloadId, SpeedHistory>,
    pub settings: Settings,
    pub categories: Vec<DownloadCategory>,
    pub selected_id: Option<DownloadId>,
    pub selected_ids: HashSet<DownloadId>,
    pub selection_anchor: Option<DownloadId>,
    pub auto_retries_used: HashMap<DownloadId, u32>,
    started_notified: HashSet<DownloadId>,
    projection: QueueProjectionCache,
}

impl Default for QueueController {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            live_map: HashMap::new(),
            segment_counts: HashMap::new(),
            persisted_segments: HashMap::new(),
            persisted_segments_order: Vec::new(),
            speed_history: HashMap::new(),
            settings: Settings::default(),
            categories: default_builtin_categories(),
            selected_id: None,
            selected_ids: HashSet::new(),
            selection_anchor: None,
            auto_retries_used: HashMap::new(),
            started_notified: HashSet::new(),
            projection: QueueProjectionCache::default(),
        }
    }
}

impl QueueController {
    /// Creates a new [`QueueController`] seeded with initial [`Settings`].
    pub fn with_settings(settings: Settings) -> Self {
        Self {
            settings,
            ..Default::default()
        }
    }

    /// Applies a fresh [`EngineSnapshot`] and returns an optional segment-load effect.
    pub fn apply_snapshot(&mut self, snapshot: EngineSnapshot) -> Option<UiEffect> {
        self.records = snapshot.records;
        self.settings = snapshot.settings;
        if !snapshot.categories.is_empty() {
            self.categories = snapshot.categories;
        }
        self.segment_counts = snapshot.segment_counts;
        let existing: HashSet<&DownloadId> = self.records.iter().map(|r| &r.id).collect();
        self.selected_ids.retain(|id| existing.contains(id));
        self.persisted_segments.retain(|id, _| existing.contains(id));
        self.persisted_segments_order
            .retain(|id| existing.contains(id));
        self.started_notified.retain(|id| existing.contains(id));
        self.auto_retries_used.retain(|id, _| existing.contains(id));
        self.speed_history.retain(|id, _| existing.contains(id));
        for rec in &self.records {
            if let Some(ref persisted) = rec.speed_telemetry {
                self.speed_history
                    .entry(rec.id.clone())
                    .and_modify(|hist| {
                        if hist.samples.is_empty() && !persisted.samples.is_empty() {
                            *hist = SpeedHistory::from_persisted(persisted);
                        }
                    })
                    .or_insert_with(|| SpeedHistory::from_persisted(persisted));
            }
        }
        if let Some(ref anchor) = self.selection_anchor
            && !existing.contains(anchor)
        {
            self.selection_anchor = None;
        }
        if let Some(ref sel) = self.selected_id
            && !existing.contains(sel)
        {
            self.selected_id = self.selected_ids.iter().next().cloned();
        }
        if let Some(ref sel) = self.selected_id {
            self.selected_ids.insert(sel.clone());
        }
        self.projection.rows_dirty = true;
        self.projection.view_dirty = true;
        self.selected_id.clone().map(UiEffect::LoadSegments)
    }

    /// Inserts persisted segments for `id` while bounding the cache to a small LRU.
    pub fn insert_persisted_segments(&mut self, id: DownloadId, segs: Vec<SegmentProgress>) {
        self.persisted_segments.insert(id.clone(), segs);
        self.persisted_segments_order.retain(|existing| existing != &id);
        self.persisted_segments_order.push(id);
        while self.persisted_segments.len() > MAX_PERSISTED_SEGMENT_CACHE {
            let evict_idx = self
                .persisted_segments_order
                .iter()
                .position(|candidate| self.selected_id.as_ref() != Some(candidate));
            match evict_idx {
                Some(idx) => {
                    let evicted = self.persisted_segments_order.remove(idx);
                    self.persisted_segments.remove(&evicted);
                }
                None => break,
            }
        }
    }

    /// Updates live progress for `id`, mutating the cached row in place when already built.
    pub fn on_progress_updated(&mut self, id: DownloadId, snapshot: ProgressSnapshot) {
        if !self.projection.rows_dirty
            && let Some(&idx) = self.projection.row_index.get(&id)
            && let Some(row) = self.projection.all_rows.get_mut(idx)
        {
            let state_changed = row.apply_live_snapshot(&snapshot);
            if state_changed
                || matches!(
                    self.projection.sort_col,
                    SortColumn::Progress | SortColumn::Speed
                )
            {
                self.projection.view_dirty = true;
            }
        }
        self.speed_history
            .entry(id.clone())
            .or_default()
            .record(snapshot.bytes_per_sec, snapshot.state, Instant::now());
        self.live_map.insert(id, snapshot);
    }

    /// Ensures the memoized row projection and filtered/sorted indices are up to date.
    pub fn ensure_projection(
        &mut self,
        filter: FilterTab,
        category_filter: Option<&str>,
        search_query: &str,
        sort_col: SortColumn,
        sort_dir: SortDirection,
    ) {
        if self.projection.rows_dirty {
            let ranks = compute_fifo_ranks(&self.records, &self.live_map);
            self.projection.all_rows.clear();
            self.projection.all_rows.reserve(self.records.len());
            self.projection.row_index.clear();
            self.projection.row_index.reserve(self.records.len());
            for (idx, rec) in self.records.iter().enumerate() {
                let row = DownloadRowView::from_record(
                    rec,
                    self.live_map.get(&rec.id),
                    self.segment_counts.get(&rec.id).copied().unwrap_or(0),
                    ranks.get(&rec.id).copied(),
                );
                self.projection.row_index.insert(rec.id.clone(), idx);
                self.projection.all_rows.push(row);
            }
            self.projection.rows_dirty = false;
            self.projection.view_dirty = true;
            self.projection.rebuild_count = self.projection.rebuild_count.saturating_add(1);
        }

        let query_changed = self.projection.filter != filter
            || self.projection.category_filter.as_deref() != category_filter
            || self.projection.search_query != search_query
            || self.projection.sort_col != sort_col
            || self.projection.sort_dir != sort_dir;

        if self.projection.view_dirty || query_changed {
            self.projection.filter = filter;
            self.projection.category_filter = category_filter.map(str::to_string);
            if self.projection.search_query != search_query {
                self.projection.search_query.clear();
                self.projection.search_query.push_str(search_query);
            }
            self.projection.sort_col = sort_col;
            self.projection.sort_dir = sort_dir;

            let q = search_query.trim().to_ascii_lowercase();
            let url_precedence = self.settings.category_url_rule_precedence;
            self.projection.visible_indices.clear();
            for (idx, row) in self.projection.all_rows.iter().enumerate() {
                let cat_matches = match category_filter {
                    Some(cat_id) => {
                        row.effective_category_id(&self.categories, url_precedence) == Some(cat_id)
                    }
                    None => true,
                };
                if filter.matches(row.state)
                    && cat_matches
                    && (q.is_empty()
                        || contains_ascii_case_insensitive(&row.filename, &q)
                        || contains_ascii_case_insensitive(&row.url, &q))
                {
                    self.projection.visible_indices.push(idx);
                }
            }
            let rows = &self.projection.all_rows;
            self.projection
                .visible_indices
                .sort_by(|&a, &b| compare_rows(&rows[a], &rows[b], sort_col, sort_dir));
            let ids: Vec<DownloadId> = self
                .projection
                .visible_indices
                .iter()
                .map(|&idx| rows[idx].id.clone())
                .collect();
            self.projection.visible_ids = std::sync::Arc::new(ids);
            self.projection.view_dirty = false;
        }
    }

    /// Returns all cached [`DownloadRowView`]s (call [`Self::ensure_projection`] first).
    pub fn all_rows(&self) -> &[DownloadRowView] {
        &self.projection.all_rows
    }

    /// Computes aggregate Windows taskbar progress across all `Active` / `Probing` transfers.
    pub(crate) fn taskbar_progress_state(&self) -> crate::platform_hooks::TaskbarProgressState {
        use crate::platform_hooks::TaskbarProgressState;

        let mut any_active = false;
        let mut known_total: u64 = 0;
        let mut known_done: u64 = 0;
        let mut has_known = false;

        for rec in &self.records {
            let live = self.live_map.get(&rec.id);
            let state = live.map_or(rec.state, |s| s.state);
            if matches!(state, DownloadState::Active | DownloadState::Probing) {
                any_active = true;
                let total = live.and_then(|s| s.total_bytes).or(rec.content_length);
                let done = live.map_or(rec.bytes_downloaded, |s| s.bytes_downloaded);
                if let Some(t) = total
                    && t > 0
                {
                    has_known = true;
                    known_total = known_total.saturating_add(t);
                    known_done = known_done.saturating_add(done.min(t));
                }
            }
        }

        if !any_active {
            TaskbarProgressState::None
        } else if has_known && known_total > 0 {
            TaskbarProgressState::Normal {
                completed: known_done,
                total: known_total,
            }
        } else {
            TaskbarProgressState::Indeterminate
        }
    }

    /// Returns the cached visible row indices into [`Self::all_rows`].
    pub fn visible_indices(&self) -> &[usize] {
        &self.projection.visible_indices
    }

    /// Returns the visible [`DownloadRowView`] at `visible_idx`, if in bounds.
    pub fn visible_row(&self, visible_idx: usize) -> Option<&DownloadRowView> {
        let &row_idx = self.projection.visible_indices.get(visible_idx)?;
        self.projection.all_rows.get(row_idx)
    }

    /// Returns the cached visible [`DownloadId`] list.
    pub fn visible_ids(&self) -> std::sync::Arc<Vec<DownloadId>> {
        std::sync::Arc::clone(&self.projection.visible_ids)
    }

    /// Looks up a cached [`DownloadRowView`] by [`DownloadId`] in O(1).
    pub fn row_by_id(&self, id: &DownloadId) -> Option<&DownloadRowView> {
        let &idx = self.projection.row_index.get(id)?;
        self.projection.all_rows.get(idx)
    }

    /// Returns how many times the full row projection was rebuilt (used in tests).
    #[cfg(test)]
    pub fn projection_rebuild_count(&self) -> u64 {
        self.projection.rebuild_count
    }

    /// Clears the one-shot started notification guard when a download is explicitly restarted.
    pub fn clear_started_notification(&mut self, id: &DownloadId) {
        self.started_notified.remove(id);
    }

    /// Processes an [`EngineEvent`] and returns any side effects for the UI shell.
    pub fn on_engine_event(&mut self, event: EngineEvent, window_active: bool) -> Vec<UiEffect> {
        let mut effects = Vec::new();
        match event {
            EngineEvent::ProgressUpdated { id, snapshot } => {
                self.on_progress_updated(id, snapshot);
            }
            EngineEvent::StateChanged {
                id,
                state,
                error,
                failure_kind,
            } => {
                let live_bytes_downloaded = self.live_map.get(&id).map_or(0, |s| s.bytes_downloaded);
                let live_bytes = self
                    .live_map
                    .get(&id)
                    .and_then(|s| s.total_bytes.filter(|b| *b > 0).or(Some(s.bytes_downloaded).filter(|b| *b > 0)));
                if state != DownloadState::Active {
                    self.live_map.remove(&id);
                    if let Some(hist) = self.speed_history.get_mut(&id) {
                        hist.record(0, state, Instant::now());
                    }
                }
                self.projection.rows_dirty = true;
                self.projection.view_dirty = true;
                let rec = self.records.iter().find(|r| r.id == id).cloned();
                if state == DownloadState::Active {
                    let is_first_start = rec
                        .as_ref()
                        .is_none_or(|r| r.bytes_downloaded == 0 && r.state != DownloadState::Failed)
                        && live_bytes_downloaded == 0
                        && !self.auto_retries_used.contains_key(&id)
                        && self.started_notified.insert(id.clone());
                    if is_first_start
                        && self.settings.notify_on_started
                        && (!self.settings.notify_only_inactive || !window_active)
                    {
                        let name = rec
                            .as_ref()
                            .map(derive_display_filename)
                            .unwrap_or_else(|| "Download".to_string());
                        let total_bytes = rec
                            .as_ref()
                            .and_then(|r| r.content_length.filter(|b| *b > 0))
                            .or(live_bytes);
                        let output_path = rec.as_ref().and_then(|r| r.output_path.clone());
                        effects.push(UiEffect::ShowToast(ToastEvent::Started {
                            id,
                            filename: name,
                            output_path,
                            total_bytes,
                        }));
                    }
                } else if state == DownloadState::Completed {
                    self.auto_retries_used.remove(&id);
                    let name = rec
                        .as_ref()
                        .map(derive_display_filename)
                        .unwrap_or_else(|| "Download".to_string());
                    let total_bytes = rec
                        .as_ref()
                        .and_then(|r| r.content_length.filter(|b| *b > 0))
                        .or(live_bytes);
                    let output_path = rec.as_ref().and_then(|r| r.output_path.clone());
                    if self.settings.notify_on_completed
                        && (!self.settings.notify_only_inactive || !window_active)
                    {
                        effects.push(UiEffect::ShowToast(ToastEvent::Completed {
                            id: id.clone(),
                            filename: name,
                            output_path: output_path.clone(),
                            total_bytes,
                        }));
                    }
                    if self.settings.completion_cmd_enabled
                        && let Some(out_path) = output_path
                    {
                        effects.push(UiEffect::RunCompletionHook { path: out_path });
                    }
                } else if state == DownloadState::Failed {
                    let is_resource_changed =
                        failure_kind == Some(FailureKind::ResourceChanged);
                    let used = self.auto_retries_used.get(&id).copied().unwrap_or(0);
                    if !is_resource_changed
                        && failure_kind != Some(FailureKind::NonResumable)
                        && used < self.settings.auto_retry_count
                    {
                        self.auto_retries_used.insert(id.clone(), used + 1);
                        effects.push(UiEffect::ResumeDownload(id));
                    } else if self.settings.notify_on_failed
                        && (!self.settings.notify_only_inactive || !window_active)
                    {
                        let name = rec
                            .as_ref()
                            .map(derive_display_filename)
                            .unwrap_or_else(|| "Download".to_string());
                        effects.push(UiEffect::ShowToast(ToastEvent::Failed {
                            id,
                            filename: name,
                            error,
                            failure_kind,
                            resumable: failure_kind != Some(FailureKind::NonResumable),
                        }));
                    }
                }
                effects.push(UiEffect::RefreshFromEngine);
            }
            EngineEvent::QueueUpdated => {
                effects.push(UiEffect::RefreshFromEngine);
            }
            EngineEvent::SettingsUpdated(settings) => {
                self.settings = settings;
                self.projection.view_dirty = true;
            }
            EngineEvent::CategoriesUpdated(categories) => {
                if !categories.is_empty() {
                    self.categories = categories;
                    self.projection.view_dirty = true;
                }
            }
        }
        effects
    }

    /// Returns the primary action (`Pause`, `Resume`, or `RestartFresh`) for `id`.
    pub fn primary_action_for(&self, id: &DownloadId) -> Option<PrimaryDownloadAction> {
        let rec = self.records.iter().find(|r| &r.id == id)?;
        let state = self.live_map.get(id).map_or(rec.state, |s| s.state);
        match state {
            DownloadState::Active | DownloadState::Queued | DownloadState::Probing => {
                Some(PrimaryDownloadAction::Pause(id.clone()))
            }
            DownloadState::Paused => Some(PrimaryDownloadAction::Resume(id.clone())),
            DownloadState::Failed => {
                if rec.failure_kind() == Some(FailureKind::ResourceChanged) {
                    Some(PrimaryDownloadAction::RestartFresh(id.clone()))
                } else {
                    Some(PrimaryDownloadAction::Resume(id.clone()))
                }
            }
            _ => None,
        }
    }

    /// Returns whether `id` is currently selected (either as the lead item or in multi-select).
    pub fn is_selected(&self, id: &DownloadId) -> bool {
        self.selected_ids.contains(id) || self.selected_id.as_ref() == Some(id)
    }

    /// Returns all currently selected `DownloadId`s in record order.
    pub fn selected_list(&self) -> Vec<DownloadId> {
        let mut out: Vec<DownloadId> = self
            .records
            .iter()
            .filter(|r| self.is_selected(&r.id))
            .map(|r| r.id.clone())
            .collect();
        if out.is_empty()
            && let Some(ref id) = self.selected_id
        {
            out.push(id.clone());
        }
        out
    }

    /// Replaces the current selection with a single `id` and resets the range anchor.
    pub fn select_single(&mut self, id: DownloadId) {
        self.selected_ids.clear();
        self.selected_ids.insert(id.clone());
        self.selected_id = Some(id.clone());
        self.selection_anchor = Some(id);
    }

    /// Applies `AutoStart` row-selection and inspector-expansion preferences after a `Download`
    /// is created.
    pub fn apply_auto_start_ui_options(
        &mut self,
        id: DownloadId,
        inspector_collapsed: &mut bool,
    ) -> AutoStartUiOutcome {
        let selected = if self.settings.auto_workflow_select_row {
            self.select_single(id);
            true
        } else {
            false
        };
        let expanded_inspector =
            if self.settings.auto_workflow_open_inspector && *inspector_collapsed {
                *inspector_collapsed = false;
                true
            } else {
                false
            };
        AutoStartUiOutcome {
            selected,
            expanded_inspector,
        }
    }

    /// Clears all active row selections and the range anchor.
    pub fn clear_selection(&mut self) {
        self.selected_id = None;
        self.selected_ids.clear();
        self.selection_anchor = None;
    }

    /// Toggles `id` in the multi-selection (`Ctrl+Click`).
    pub fn toggle_select(&mut self, id: DownloadId) {
        if self.selected_ids.is_empty()
            && let Some(existing) = self.selected_id.clone()
        {
            self.selected_ids.insert(existing);
        }
        if self.selected_ids.contains(&id) {
            self.selected_ids.remove(&id);
            if self.selected_id.as_ref() == Some(&id) {
                self.selected_id = self.selected_ids.iter().next().cloned();
            }
            if self.selection_anchor.as_ref() == Some(&id) {
                self.selection_anchor = self.selected_id.clone();
            }
        } else {
            self.selected_ids.insert(id.clone());
            self.selected_id = Some(id.clone());
            self.selection_anchor = Some(id);
        }
    }

    /// Selects a contiguous range from the current anchor to `target_id` within `visible_ids`.
    pub fn select_range(
        &mut self,
        visible_ids: &[DownloadId],
        target_id: DownloadId,
        additive: bool,
    ) {
        let Some(target_idx) = visible_ids.iter().position(|v| v == &target_id) else {
            self.select_single(target_id);
            return;
        };
        let anchor_id = self
            .selection_anchor
            .as_ref()
            .or(self.selected_id.as_ref());
        let anchor_idx = anchor_id
            .and_then(|aid| visible_ids.iter().position(|v| v == aid))
            .unwrap_or(target_idx);
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(visible_ids[anchor_idx].clone());
        }
        let (lo, hi) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };
        if !additive {
            self.selected_ids.clear();
        }
        for id in &visible_ids[lo..=hi] {
            self.selected_ids.insert(id.clone());
        }
        self.selected_id = Some(target_id);
    }

    /// Selects every row in `visible_ids` (`Ctrl+A`).
    pub fn select_all(&mut self, visible_ids: &[DownloadId]) {
        self.selected_ids.clear();
        for id in visible_ids {
            self.selected_ids.insert(id.clone());
        }
        if self
            .selected_id
            .as_ref()
            .is_none_or(|id| !self.selected_ids.contains(id))
        {
            self.selected_id = visible_ids.first().cloned();
        }
        if self.selection_anchor.is_none() {
            self.selection_anchor = self.selected_id.clone();
        }
    }

    /// Moves selection up (`delta < 0`) or down (`delta > 0`) within `visible_ids`.
    #[cfg(test)]
    pub fn step_selection(
        &mut self,
        visible_ids: &[DownloadId],
        delta: isize,
    ) -> Option<DownloadId> {
        self.step_selection_extending(visible_ids, delta, false)
    }

    /// Moves selection up or down within `visible_ids`, optionally extending a Shift-range.
    pub fn step_selection_extending(
        &mut self,
        visible_ids: &[DownloadId],
        delta: isize,
        extend: bool,
    ) -> Option<DownloadId> {
        if visible_ids.is_empty() {
            return None;
        }
        let current_idx = self
            .selected_id
            .as_ref()
            .and_then(|id| visible_ids.iter().position(|v| v == id));
        let next_idx = match (delta < 0, current_idx) {
            (true, Some(0)) | (true, None) => 0,
            (true, Some(i)) => i - 1,
            (false, None) => 0,
            (false, Some(i)) => (i + 1).min(visible_ids.len() - 1),
        };
        let next_id = visible_ids[next_idx].clone();
        if extend {
            self.select_range(visible_ids, next_id.clone(), false);
        } else {
            self.select_single(next_id.clone());
        }
        Some(next_id)
    }

    /// Returns IDs of all `Paused` or `Failed` `Download`s for `Resume All`.
    #[allow(dead_code)]
    pub fn resume_all_ids(&self) -> Vec<DownloadId> {
        self.records
            .iter()
            .filter(|r| matches!(r.state, DownloadState::Paused | DownloadState::Failed))
            .map(|r| r.id.clone())
            .collect()
    }

    /// Returns IDs of all `Active`, `Queued`, or `Probing` `Download`s for `Pause All`.
    pub fn pause_all_ids(&self) -> Vec<DownloadId> {
        self.records
            .iter()
            .filter(|r| {
                matches!(
                    self.live_map.get(&r.id).map_or(r.state, |s| s.state),
                    DownloadState::Active | DownloadState::Queued | DownloadState::Probing
                )
            })
            .map(|r| r.id.clone())
            .collect()
    }

    /// Returns IDs of all `Completed` or `Cancelled` `Download`s for `Clear Completed`.
    pub fn clear_completed_ids(&self) -> Vec<DownloadId> {
        self.records
            .iter()
            .filter(|r| matches!(r.state, DownloadState::Completed | DownloadState::Cancelled))
            .map(|r| r.id.clone())
            .collect()
    }

    /// Returns the selection-scoped actions shown in the dynamic top toolbar, or `None` when
    /// nothing is selected.
    pub fn selection_toolbar(&self) -> Option<SelectionToolbar> {
        let selected: Vec<&DownloadRecord> = self
            .records
            .iter()
            .filter(|r| self.is_selected(&r.id))
            .collect();
        if selected.is_empty() {
            return None;
        }
        let state_of = |r: &DownloadRecord| self.live_map.get(&r.id).map_or(r.state, |s| s.state);
        let pause_ids: Vec<DownloadId> = selected
            .iter()
            .filter(|r| {
                matches!(
                    state_of(r),
                    DownloadState::Active | DownloadState::Queued | DownloadState::Probing
                )
            })
            .map(|r| r.id.clone())
            .collect();
        let resume_ids = selected
            .iter()
            .filter(|r| {
                matches!(
                    self.primary_action_for(&r.id),
                    Some(PrimaryDownloadAction::Resume(_))
                )
            })
            .map(|r| r.id.clone())
            .collect();
        let restart_ids = selected
            .iter()
            .filter(|r| matches!(state_of(r), DownloadState::Paused | DownloadState::Failed))
            .map(|r| r.id.clone())
            .collect();
        Some(SelectionToolbar {
            cancel_ids: pause_ids.clone(),
            pause_ids,
            resume_ids,
            restart_ids,
            single: (selected.len() == 1).then(|| selected[0].clone()),
        })
    }
}

/// Selection-scoped actions for the dynamic top toolbar (`Pause`, `Resume`, `Restart Fresh`,
/// `Cancel`), each limited to the selected `Download`s it applies to.
#[derive(Debug, Clone)]
pub struct SelectionToolbar {
    /// Selected `Download`s that can be paused (`Active`, `Queued`, `Probing`).
    pub pause_ids: Vec<DownloadId>,
    /// Selected `Download`s whose primary action is `Resume`.
    pub resume_ids: Vec<DownloadId>,
    /// Selected `Download`s that can be restarted fresh (`Paused`, `Failed`).
    pub restart_ids: Vec<DownloadId>,
    /// Selected `Download`s that can be cancelled (same set as `pause_ids`).
    pub cancel_ids: Vec<DownloadId>,
    /// The selected record when exactly one `Download` is selected.
    pub single: Option<DownloadRecord>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_record(id: &str, url: &str, state: DownloadState, created_at: i64) -> DownloadRecord {
        DownloadRecord {
            id: DownloadId::from(id.to_string()),
            url: url.to_string(),
            final_url: None,
            output_dir: None,
            output_path: None,
            part_path: None,
            state,
            content_length: Some(1000),
            supports_ranges: true,
            etag: None,
            last_modified: None,
            max_workers: 8,
            sync_on_complete: false,
            headers: Vec::new(),
            bytes_downloaded: 250,
            error_message: None,
            created_at,
            updated_at: created_at,
            category_id: None,
            speed_telemetry: None,
            speed_limit_kib: 0,
        }
    }

    #[test]
    fn selection_toolbar_scopes_actions_to_selected_states() {
        let mut ctrl = QueueController::default();
        assert!(ctrl.selection_toolbar().is_none());
        ctrl.records = vec![
            make_record("1", "https://example.com/a.bin", DownloadState::Active, 10),
            make_record("2", "https://example.com/b.bin", DownloadState::Paused, 20),
            make_record("3", "https://example.com/c.bin", DownloadState::Completed, 30),
        ];
        let id1 = DownloadId::from("1".to_string());
        let id2 = DownloadId::from("2".to_string());
        let id3 = DownloadId::from("3".to_string());

        ctrl.select_single(id1.clone());
        let single = ctrl.selection_toolbar().unwrap();
        assert_eq!(single.pause_ids, vec![id1.clone()]);
        assert!(single.resume_ids.is_empty());
        assert_eq!(single.single.as_ref().map(|r| r.id.clone()), Some(id1.clone()));

        ctrl.toggle_select(id2.clone());
        ctrl.toggle_select(id3);
        let mixed = ctrl.selection_toolbar().unwrap();
        assert_eq!(mixed.pause_ids, vec![id1]);
        assert_eq!(mixed.resume_ids, vec![id2.clone()]);
        assert_eq!(mixed.restart_ids, vec![id2]);
        assert!(mixed.single.is_none());
    }

    #[test]
    fn formats_bytes_speed_and_eta() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GiB");

        assert_eq!(format_speed(0), "—");
        assert_eq!(format_speed(512 * 1024), "512 KiB/s");
        assert_eq!(format_speed(10 * 1024 * 1024), "10.0 MiB/s");

        assert_eq!(format_eta(None), "—");
        assert_eq!(format_eta(Some(65)), "01:05");
        assert_eq!(format_eta(Some(3661)), "01:01:01");
    }

    #[test]
    fn computes_fifo_ranks_oldest_first() {
        let records = vec![
            make_record("newest", "https://example.com/c.bin", DownloadState::Queued, 300),
            make_record("active", "https://example.com/a.bin", DownloadState::Active, 100),
            make_record("oldest", "https://example.com/b.bin", DownloadState::Queued, 200),
        ];
        let ranks = compute_fifo_ranks(&records, &HashMap::new());
        assert_eq!(ranks.get(&DownloadId::from("oldest".to_string())), Some(&1));
        assert_eq!(ranks.get(&DownloadId::from("newest".to_string())), Some(&2));
        assert!(!ranks.contains_key(&DownloadId::from("active".to_string())));
    }

    #[test]
    fn dual_tone_progress_ratios_distinguish_checkpoint_from_inflight() {
        let rec = make_record("id1", "https://example.com/model.gguf", DownloadState::Active, 1);
        let snap = ProgressSnapshot {
            state: DownloadState::Active,
            bytes_downloaded: 750,
            total_bytes: Some(1000),
            active_workers: 2,
            bytes_per_sec: 1024,
            eta_secs: Some(1),
            segments: vec![
                SegmentProgress {
                    id: 0,
                    start: 0,
                    cursor: 400,
                    checkpointed_cursor: 250,
                    end: Some(500),
                    completed: false,
                },
                SegmentProgress {
                    id: 1,
                    start: 500,
                    cursor: 850,
                    checkpointed_cursor: 750,
                    end: Some(1000),
                    completed: false,
                },
            ],
        };
        let row = DownloadRowView::from_record(&rec, Some(&snap), 0, None);
        assert!((row.checkpoint_ratio() - 0.5).abs() < 1e-6);
        assert!((row.total_ratio() - 0.75).abs() < 1e-6);
        assert_eq!(row.segment_count, 2);
    }

    #[test]
    fn filters_and_sorts_rows() {
        let r1 = DownloadRowView::from_record(
            &make_record("1", "https://example.com/zeta.bin", DownloadState::Paused, 10),
            None,
            0,
            None,
        );
        let r2 = DownloadRowView::from_record(
            &make_record("2", "https://example.com/alpha.bin", DownloadState::Queued, 20),
            None,
            0,
            Some(1),
        );
        let filtered = filter_and_sort_rows(
            &[r1.clone(), r2.clone()],
            FilterTab::Queued,
            SortColumn::CreatedAt,
            SortDirection::Descending,
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].filename, "alpha.bin");

        let sorted = filter_and_sort_rows(
            &[r1, r2],
            FilterTab::All,
            SortColumn::Filename,
            SortDirection::Ascending,
        );
        assert_eq!(sorted[0].filename, "alpha.bin");
        assert_eq!(sorted[1].filename, "zeta.bin");
    }

    #[test]
    fn normalizes_byte_map_segments_across_edge_cases() {
        let zero = normalize_byte_map_segments(&[], Some(0), DownloadState::Completed);
        assert_eq!(zero.len(), 1);
        assert!((zero[0].width_ratio - 1.0).abs() < 1e-6);
        assert!((zero[0].checkpoint_fill_ratio - 1.0).abs() < 1e-6);

        let stream = vec![SegmentProgress {
            id: 0,
            start: 0,
            cursor: 4096,
            checkpointed_cursor: 2048,
            end: None,
            completed: false,
        }];
        let unknown = normalize_byte_map_segments(&stream, None, DownloadState::Active);
        assert_eq!(unknown.len(), 1);
        assert!((unknown[0].checkpoint_fill_ratio - 0.5).abs() < 1e-6);
        assert!((unknown[0].inflight_fill_ratio - 0.5).abs() < 1e-6);

        let seg_size = 1024 * 1024u64;
        let segs_32: Vec<SegmentProgress> = (0..32)
            .map(|i| SegmentProgress {
                id: i,
                start: i as u64 * seg_size,
                cursor: i as u64 * seg_size + seg_size / 2,
                checkpointed_cursor: i as u64 * seg_size + seg_size / 4,
                end: Some((i as u64 + 1) * seg_size),
                completed: false,
            })
            .collect();
        let norm_32 = normalize_byte_map_segments(
            &segs_32,
            Some(32 * seg_size),
            DownloadState::Active,
        );
        assert_eq!(norm_32.len(), 32);
        assert!((norm_32[0].width_ratio - (1.0 / 32.0)).abs() < 1e-5);
        assert!((norm_32[0].checkpoint_fill_ratio - 0.25).abs() < 1e-5);
        assert!((norm_32[0].inflight_fill_ratio - 0.25).abs() < 1e-5);
    }

    #[test]
    fn validates_settings_form_bounds() {
        assert!(parse_settings_inputs("C:\\Downloads", "8", "3", true).is_ok());
        assert!(parse_settings_inputs("", "8", "3", false).is_err());
        assert!(parse_settings_inputs("C:\\Downloads", "0", "3", false).is_err());
        assert!(parse_settings_inputs("C:\\Downloads", "8", "0", false).is_err());
        assert!(parse_settings_inputs("C:\\Downloads", "64", "3", false).is_err());
    }

    #[test]
    fn detects_resource_changed_error_for_errata_recovery() {
        let mut rec = make_record("rc", "https://example.com/fw.bin", DownloadState::Failed, 1);
        rec.error_message = Some("remote resource changed: ETag mismatch".to_string());
        let row = DownloadRowView::from_record(&rec, None, 0, None);
        assert!(row.is_resource_changed);

        rec.error_message = Some("HTTP error: timeout".to_string());
        let transient_row = DownloadRowView::from_record(&rec, None, 0, None);
        assert!(!transient_row.is_resource_changed);
        assert_eq!(
            transient_row.error_message.as_deref(),
            Some("HTTP error: timeout")
        );
    }

    #[test]
    fn preserves_persisted_segment_count_when_live_snapshot_absent() {
        for state in [
            DownloadState::Paused,
            DownloadState::Failed,
            DownloadState::Completed,
        ] {
            let rec = make_record("s", "https://example.com/archive.bin", state, 1);
            let row = DownloadRowView::from_record(&rec, None, 2, None);
            assert_eq!(row.segment_count, 2);
        }
    }

    #[test]
    fn maps_every_download_state_to_lucide_icon() {
        assert_eq!(state_icon(DownloadState::Queued).1, "QUEUED");
        assert_eq!(state_icon(DownloadState::Probing).1, "PROBING");
        assert_eq!(state_icon(DownloadState::Active).1, "ACTIVE");
        assert_eq!(state_icon(DownloadState::Paused).1, "PAUSED");
        assert_eq!(state_icon(DownloadState::Completed).1, "DONE");
        assert_eq!(state_icon(DownloadState::Failed).1, "FAILED");
        assert_eq!(state_icon(DownloadState::Cancelled).1, "CANCELLED");
    }

    #[test]
    fn progress_bar_colors_follow_accent_and_semantic_states() {
        use chronophoto_ui::palette::{CHRONOPHOTOGRAPHIC, MICA_DARK, MICA_LIGHT};

        for palette in [CHRONOPHOTOGRAPHIC, MICA_DARK, MICA_LIGHT] {
            let active = progress_bar_colors(DownloadState::Active, &palette);
            assert_eq!(active.checkpoint, palette.accent.hsla());
            assert_ne!(active.checkpoint, active.inflight);
            assert_eq!(active.split_flash, palette.warning.hsla());

            let paused = progress_bar_colors(DownloadState::Paused, &palette);
            assert_ne!(paused.checkpoint, active.checkpoint);

            let completed = progress_bar_colors(DownloadState::Completed, &palette);
            assert_eq!(completed.checkpoint, palette.success.hsla());
            assert_eq!(completed.completion_flash, palette.success.hsla());

            let failed = progress_bar_colors(DownloadState::Failed, &palette);
            assert_eq!(failed.checkpoint, palette.danger.hsla());

            let cancelled = progress_bar_colors(DownloadState::Cancelled, &palette);
            assert_eq!(cancelled.inflight, Hsla::transparent_black());
        }
    }

    #[test]
    fn clamps_panel_dimensions_within_bounds() {
        assert_eq!(clamp_sidebar_width(20.0), RAIL_SIDEBAR_WIDTH);
        assert_eq!(clamp_sidebar_width(140.0), 140.0);
        assert_eq!(clamp_sidebar_width(170.0), MAX_SIDEBAR_WIDTH);
        assert_eq!(clamp_sidebar_width(900.0), MAX_SIDEBAR_WIDTH);

        assert_eq!(clamp_inspector_height(40.0), MIN_INSPECTOR_HEIGHT);
        assert_eq!(clamp_inspector_height(310.0), 310.0);
        assert_eq!(clamp_inspector_height(800.0), MAX_INSPECTOR_HEIGHT);

        assert_eq!(resolve_sidebar_drag(56.0, 160.0), (true, 160.0, true));
        assert_eq!(
            resolve_sidebar_drag(56.0, 90.0),
            (true, DEFAULT_SIDEBAR_WIDTH, true)
        );
        assert_eq!(resolve_sidebar_drag(65.0, 170.0), (false, 65.0, false));
        assert_eq!(resolve_sidebar_drag(130.0, 170.0), (false, 130.0, false));
        assert_eq!(
            resolve_sidebar_drag(165.0, 150.0),
            (false, DEFAULT_SIDEBAR_WIDTH, true)
        );
        assert_eq!(
            resolve_sidebar_drag(250.0, 170.0),
            (false, MAX_SIDEBAR_WIDTH, true)
        );

        assert_eq!(resolve_inspector_drag(60.0, 280.0), (true, 280.0));
        assert_eq!(resolve_inspector_drag(90.0, 280.0), (false, MIN_INSPECTOR_HEIGHT));
        assert_eq!(resolve_inspector_drag(320.0, 240.0), (false, 320.0));

        assert_eq!(apply_magnetic_detent(225.0, 220.0, 8.0), (220.0, true));
        assert_eq!(apply_magnetic_detent(212.0, 220.0, 8.0), (220.0, true));
        assert_eq!(apply_magnetic_detent(235.0, 220.0, 8.0), (235.0, false));
    }

    #[test]
    fn computes_adaptive_layout_profile_breakpoints() {
        let wide = compute_layout_profile(960.0, 640.0, 240.0);
        assert!(wide.show_speed);
        assert!(wide.show_eta);
        assert!(wide.show_segs);
        assert!(!wide.compact_toolbar);
        assert_eq!(wide.progress_col_width, 210.0);
        assert_eq!(wide.effective_inspector_height, 240.0);

        let mid = compute_layout_profile(790.0, 640.0, 460.0);
        assert!(mid.show_speed);
        assert!(!mid.show_eta);
        assert!(mid.show_segs);
        assert!(!mid.compact_toolbar);
        assert_eq!(mid.effective_inspector_height, 390.0);

        let narrow = compute_layout_profile(630.0, 640.0, 240.0);
        assert!(!narrow.show_speed);
        assert!(!narrow.show_eta);
        assert!(!narrow.show_segs);
        assert!(narrow.compact_toolbar);
        assert_eq!(narrow.progress_col_width, 192.0);
    }

    #[test]
    fn queue_controller_auto_retries_resumable_failures_and_skips_resource_changed() {
        let mut ctrl = QueueController::default();
        ctrl.settings.auto_retry_count = 1;
        ctrl.settings.notify_on_failed = true;
        ctrl.settings.notify_only_inactive = false;
        let id = DownloadId::from("dl-1".to_string());
        ctrl.records
            .push(make_record("dl-1", "https://example.com/a.bin", DownloadState::Active, 1));

        let effects = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: id.clone(),
                state: DownloadState::Failed,
                error: Some("network drop".to_string()),
                failure_kind: Some(FailureKind::Resumable),
            },
            true,
        );
        assert_eq!(
            effects,
            vec![UiEffect::ResumeDownload(id.clone()), UiEffect::RefreshFromEngine]
        );
        assert_eq!(ctrl.auto_retries_used.get(&id), Some(&1));

        // Second failure exhausts retry budget and emits toast instead of resume.
        let effects_exhausted = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: id.clone(),
                state: DownloadState::Failed,
                error: Some("network drop".to_string()),
                failure_kind: Some(FailureKind::Resumable),
            },
            true,
        );
        assert!(effects_exhausted.iter().any(|e| matches!(e, UiEffect::ShowToast { .. })));
        assert!(!effects_exhausted.iter().any(|e| matches!(e, UiEffect::ResumeDownload(_))));

        // ResourceChanged never auto-retries even with budget available.
        let id2 = DownloadId::from("dl-2".to_string());
        let effects_rc = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: id2.clone(),
                state: DownloadState::Failed,
                error: Some("remote resource changed".to_string()),
                failure_kind: Some(FailureKind::ResourceChanged),
            },
            false,
        );
        assert!(!effects_rc.iter().any(|e| matches!(e, UiEffect::ResumeDownload(_))));
        assert!(effects_rc.iter().any(|e| matches!(e, UiEffect::ShowToast { .. })));

        // NonResumable never auto-retries either.
        let id3 = DownloadId::from("dl-3".to_string());
        let effects_nr = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: id3,
                state: DownloadState::Failed,
                error: Some("404 Not Found".to_string()),
                failure_kind: Some(FailureKind::NonResumable),
            },
            false,
        );
        assert!(!effects_nr.iter().any(|e| matches!(e, UiEffect::ResumeDownload(_))));

        // Fast completion before `records` caches the row must still emit ShowToast.
        ctrl.settings.notify_on_completed = true;
        let fast_id = DownloadId::from("dl-fast".to_string());
        let effects_fast = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: fast_id.clone(),
                state: DownloadState::Completed,
                error: None,
                failure_kind: None,
            },
            false,
        );
        assert!(effects_fast.iter().any(|e| matches!(
            e,
            UiEffect::ShowToast(ToastEvent::Completed { id, .. }) if *id == fast_id
        )));
    }

    #[test]
    fn queue_controller_emits_started_toast_only_on_first_start() {
        let mut ctrl = QueueController::default();
        ctrl.settings.notify_on_started = true;
        ctrl.settings.notify_only_inactive = true;

        // Suppressed when window is focused and `notify_only_inactive` is true.
        let id_suppressed = DownloadId::from("dl-focused".to_string());
        let eff_focused = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: id_suppressed,
                state: DownloadState::Active,
                error: None,
                failure_kind: None,
            },
            true,
        );
        assert!(
            !eff_focused
                .iter()
                .any(|e| matches!(e, UiEffect::ShowToast(ToastEvent::Started { .. })))
        );

        // First start when unfocused emits `ToastEvent::Started`, even before `records` refreshes.
        let id1 = DownloadId::from("dl-new".to_string());
        let eff_first = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: id1.clone(),
                state: DownloadState::Active,
                error: None,
                failure_kind: None,
            },
            false,
        );
        assert!(eff_first.iter().any(|e| matches!(
            e,
            UiEffect::ShowToast(ToastEvent::Started { id, .. }) if *id == id1
        )));

        // Second Active transition (e.g. after Pause -> Resume) must NOT re-emit Started.
        let eff_second = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: id1,
                state: DownloadState::Active,
                error: None,
                failure_kind: None,
            },
            false,
        );
        assert!(
            !eff_second
                .iter()
                .any(|e| matches!(e, UiEffect::ShowToast(ToastEvent::Started { .. })))
        );

        // A download with existing `bytes_downloaded > 0` (resumed from persisted Paused) or Failed
        // state must NOT emit `Started`.
        let mut rec_resumed = make_record("dl-resumed", "https://example.com/r.bin", DownloadState::Paused, 1);
        rec_resumed.bytes_downloaded = 1024;
        let rec_failed = make_record("dl-failed", "https://example.com/f.bin", DownloadState::Failed, 2);
        ctrl.records = vec![rec_resumed, rec_failed];

        let eff_resumed = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: DownloadId::from("dl-resumed".to_string()),
                state: DownloadState::Active,
                error: None,
                failure_kind: None,
            },
            false,
        );
        assert!(
            !eff_resumed
                .iter()
                .any(|e| matches!(e, UiEffect::ShowToast(ToastEvent::Started { .. })))
        );

        let eff_failed_resume = ctrl.on_engine_event(
            EngineEvent::StateChanged {
                id: DownloadId::from("dl-failed".to_string()),
                state: DownloadState::Active,
                error: None,
                failure_kind: None,
            },
            false,
        );
        assert!(
            !eff_failed_resume
                .iter()
                .any(|e| matches!(e, UiEffect::ShowToast(ToastEvent::Started { .. })))
        );
    }

    #[test]
    fn queue_controller_primary_action_and_keyboard_precedence() {
        let mut ctrl = QueueController::default();
        let id_active = DownloadId::from("a".to_string());
        let id_paused = DownloadId::from("b".to_string());
        let mut rec_rc = make_record("c", "https://example.com/c.bin", DownloadState::Failed, 3);
        rec_rc.error_message = Some("remote resource changed: ETag".to_string());
        let mut rec_resumable_fail =
            make_record("d", "https://example.com/d.bin", DownloadState::Failed, 4);
        rec_resumable_fail.error_message = Some("HTTP error: timeout".to_string());

        ctrl.records = vec![
            make_record("a", "https://example.com/a.bin", DownloadState::Active, 1),
            make_record("b", "https://example.com/b.bin", DownloadState::Paused, 2),
            rec_rc,
            rec_resumable_fail,
        ];
        let id_rc = DownloadId::from("c".to_string());
        let id_resumable_fail = DownloadId::from("d".to_string());

        assert_eq!(
            ctrl.primary_action_for(&id_active),
            Some(PrimaryDownloadAction::Pause(id_active.clone()))
        );
        assert_eq!(
            ctrl.primary_action_for(&id_paused),
            Some(PrimaryDownloadAction::Resume(id_paused.clone()))
        );
        assert_eq!(
            ctrl.primary_action_for(&id_rc),
            Some(PrimaryDownloadAction::RestartFresh(id_rc.clone()))
        );
        assert_eq!(
            ctrl.primary_action_for(&id_resumable_fail),
            Some(PrimaryDownloadAction::Resume(id_resumable_fail))
        );

        let visible = vec![id_active.clone(), id_paused.clone(), id_rc.clone()];
        assert_eq!(ctrl.step_selection(&visible, 1), Some(id_active.clone()));
        assert_eq!(ctrl.step_selection(&visible, 1), Some(id_paused.clone()));
        assert_eq!(ctrl.step_selection(&visible, -1), Some(id_active));

        // Keyboard precedence: Escape > Enter on modal > URL/modal block > list shortcuts.
        let modal_ctx = KeyboardContext {
            has_confirm_modal: true,
            url_input_focused: true,
            ..Default::default()
        };
        assert_eq!(
            resolve_keyboard_action("escape", modal_ctx),
            KeyboardAction::DismissOverlays
        );
        assert_eq!(
            resolve_keyboard_action("enter", modal_ctx),
            KeyboardAction::ConfirmActiveModal
        );
        assert_eq!(
            resolve_keyboard_action("space", modal_ctx),
            KeyboardAction::None
        );

        let list_ctx = KeyboardContext::default();
        assert_eq!(
            resolve_keyboard_action("up", list_ctx),
            KeyboardAction::StepSelection(-1)
        );
        assert_eq!(
            resolve_keyboard_action("space", list_ctx),
            KeyboardAction::TriggerPrimaryAction
        );
        assert_eq!(
            resolve_keyboard_action("delete", list_ctx),
            KeyboardAction::RequestDeleteSelected
        );
    }

    #[test]
    fn queue_controller_multi_select_ctrl_shift_and_select_all() {
        let mut ctrl = QueueController::default();
        let id1 = DownloadId::from("1".to_string());
        let id2 = DownloadId::from("2".to_string());
        let id3 = DownloadId::from("3".to_string());
        let id4 = DownloadId::from("4".to_string());
        ctrl.records = vec![
            make_record("1", "https://example.com/a.bin", DownloadState::Paused, 10),
            make_record("2", "https://example.com/b.bin", DownloadState::Paused, 20),
            make_record("3", "https://example.com/c.bin", DownloadState::Paused, 30),
            make_record("4", "https://example.com/d.bin", DownloadState::Paused, 40),
        ];
        let visible = vec![id1.clone(), id2.clone(), id3.clone(), id4.clone()];

        // Single click sets anchor and selection.
        ctrl.select_single(id1.clone());
        assert_eq!(ctrl.selected_list(), vec![id1.clone()]);

        // Shift+Click on id3 selects id1..=id3.
        ctrl.select_range(&visible, id3.clone(), false);
        assert_eq!(ctrl.selected_list(), vec![id1.clone(), id2.clone(), id3.clone()]);
        assert_eq!(ctrl.selected_id.as_ref(), Some(&id3));

        // Ctrl+Click toggles id2 off, then id4 on.
        ctrl.toggle_select(id2.clone());
        assert!(!ctrl.is_selected(&id2));
        assert_eq!(ctrl.selected_list(), vec![id1.clone(), id3.clone()]);

        ctrl.toggle_select(id4.clone());
        assert_eq!(ctrl.selected_list(), vec![id1.clone(), id3.clone(), id4.clone()]);

        // Shift+Down from id1 extends range from anchor.
        ctrl.select_single(id1.clone());
        ctrl.step_selection_extending(&visible, 1, true);
        ctrl.step_selection_extending(&visible, 1, true);
        assert_eq!(ctrl.selected_list(), vec![id1.clone(), id2.clone(), id3.clone()]);

        // Ctrl+A selects all visible.
        ctrl.select_all(&visible);
        assert_eq!(ctrl.selected_list(), visible);

        // Clear removes all selections and anchor.
        ctrl.clear_selection();
        assert!(ctrl.selected_list().is_empty());
        assert_eq!(ctrl.selected_id, None);
        assert_eq!(ctrl.selection_anchor, None);
    }

    #[test]
    fn filter_and_sort_rows_with_query_matches_filename_and_url() {
        let r1 = DownloadRowView::from_record(
            &make_record("1", "https://cdn.example.com/ubuntu-24.04.iso", DownloadState::Paused, 10),
            None,
            0,
            None,
        );
        let r2 = DownloadRowView::from_record(
            &make_record("2", "https://mirror.arch.org/linux.tar.zst", DownloadState::Completed, 20),
            None,
            0,
            None,
        );
        let rows = vec![r1, r2];

        let by_name = filter_and_sort_rows_with_query(
            &rows,
            FilterTab::All,
            "UBUNTU",
            SortColumn::CreatedAt,
            SortDirection::Ascending,
        );
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].id, DownloadId::from("1".to_string()));

        let by_url = filter_and_sort_rows_with_query(
            &rows,
            FilterTab::All,
            "mirror.arch.org",
            SortColumn::CreatedAt,
            SortDirection::Ascending,
        );
        assert_eq!(by_url.len(), 1);
        assert_eq!(by_url[0].id, DownloadId::from("2".to_string()));
    }

    #[test]
    fn memoized_projection_updates_in_place_and_bounds_persisted_segments() {
        let mut ctrl = QueueController::default();
        let rec1 = make_record("1", "https://example.com/a.bin", DownloadState::Active, 10);
        let rec2 = make_record("2", "https://example.com/b.bin", DownloadState::Completed, 20);
        let id1 = rec1.id.clone();

        let snap = EngineSnapshot {
            records: vec![rec1, rec2],
            settings: Settings::default(),
            categories: default_builtin_categories(),
            segment_counts: HashMap::new(),
        };
        ctrl.apply_snapshot(snap);
        ctrl.ensure_projection(
            FilterTab::All,
            None,
            "",
            SortColumn::CreatedAt,
            SortDirection::Descending,
        );
        assert_eq!(ctrl.projection_rebuild_count(), 1);
        assert_eq!(ctrl.visible_indices().len(), 2);

        // Repeated ensure_projection with unchanged inputs does not rebuild rows.
        ctrl.ensure_projection(
            FilterTab::All,
            None,
            "",
            SortColumn::CreatedAt,
            SortDirection::Descending,
        );
        assert_eq!(ctrl.projection_rebuild_count(), 1);

        // Progress updates mutate the single active row in place without forcing a full rebuild.
        ctrl.on_progress_updated(
            id1.clone(),
            ProgressSnapshot {
                state: DownloadState::Active,
                bytes_downloaded: 4096,
                total_bytes: Some(8192),
                active_workers: 4,
                bytes_per_sec: 123_456,
                eta_secs: Some(1),
                segments: vec![],
            },
        );
        ctrl.ensure_projection(
            FilterTab::All,
            None,
            "",
            SortColumn::CreatedAt,
            SortDirection::Descending,
        );
        assert_eq!(ctrl.projection_rebuild_count(), 1);
        let updated = ctrl.row_by_id(&id1).unwrap();
        assert_eq!(updated.bytes_downloaded, 4096);
        assert_eq!(updated.bytes_per_sec, 123_456);

        // Bounded persisted_segments cache evicts oldest non-selected entries beyond capacity.
        ctrl.selected_id = Some(id1.clone());
        for i in 0..12 {
            let id = if i == 0 {
                id1.clone()
            } else {
                DownloadId::from(format!("seg-{i}"))
            };
            ctrl.insert_persisted_segments(id, vec![]);
        }
        assert!(ctrl.persisted_segments.len() <= MAX_PERSISTED_SEGMENT_CACHE);
        assert!(
            ctrl.persisted_segments.contains_key(&id1),
            "selected download segments must not be evicted"
        );
    }

    #[test]
    fn category_filter_matches_explicit_and_inferred_rows() {
        let mut ctrl = QueueController::default();
        let rec_zip = make_record("1", "https://example.com/archive.zip", DownloadState::Completed, 10);
        let mut rec_bin = make_record("2", "https://example.com/data.bin", DownloadState::Completed, 20);
        rec_bin.category_id = Some("general".to_string());

        ctrl.apply_snapshot(EngineSnapshot {
            records: vec![rec_zip, rec_bin],
            settings: Settings::default(),
            categories: default_builtin_categories(),
            segment_counts: HashMap::new(),
        });

        ctrl.ensure_projection(
            FilterTab::All,
            Some("archives"),
            "",
            SortColumn::CreatedAt,
            SortDirection::Descending,
        );
        assert_eq!(ctrl.visible_indices().len(), 1);
        assert_eq!(ctrl.visible_row(0).unwrap().id, DownloadId::from("1"));

        ctrl.ensure_projection(
            FilterTab::All,
            Some("general"),
            "",
            SortColumn::CreatedAt,
            SortDirection::Descending,
        );
        assert_eq!(ctrl.visible_indices().len(), 1);
        assert_eq!(ctrl.visible_row(0).unwrap().id, DownloadId::from("2"));
    }

    #[test]
    fn status_bar_telemetry_aggregates_counts_speed_and_workers() {
        let mut r1 = DownloadRowView::from_record(
            &make_record("1", "https://example.com/a.bin", DownloadState::Active, 10),
            None,
            0,
            None,
        );
        r1.active_workers = 4;
        r1.bytes_per_sec = 2_048_000;

        let r2 = DownloadRowView::from_record(
            &make_record("2", "https://example.com/b.bin", DownloadState::Paused, 20),
            None,
            0,
            None,
        );
        let r3 = DownloadRowView::from_record(
            &make_record("3", "https://example.com/c.bin", DownloadState::Completed, 30),
            None,
            0,
            None,
        );
        let r4 = DownloadRowView::from_record(
            &make_record("4", "https://example.com/d.bin", DownloadState::Failed, 40),
            None,
            0,
            None,
        );

        let empty = compute_status_bar_telemetry(&[], 3);
        assert_eq!(empty.total_count, 0);
        assert_eq!(empty.active_workers, 0);
        assert_eq!(empty.queue_summary(), "QUEUE EMPTY");
        assert_eq!(empty.speed_summary(), "IDLE");
        assert_eq!(empty.workers_summary(), "WORKERS 0 · SLOTS 0/3");

        let telemetry = compute_status_bar_telemetry(&[r1, r2, r3, r4], 3);
        assert_eq!(telemetry.total_count, 4);
        assert_eq!(telemetry.active_count, 1);
        assert_eq!(telemetry.paused_count, 1);
        assert_eq!(telemetry.completed_count, 1);
        assert_eq!(telemetry.failed_count, 1);
        assert_eq!(telemetry.active_workers, 4);
        assert_eq!(telemetry.total_speed, 2_048_000);
        assert_eq!(
            telemetry.queue_summary(),
            "4 TOTAL · 1 ACTIVE · 1 PAUSED · 1 DONE · 1 FAILED"
        );
        assert_eq!(telemetry.speed_summary(), format_speed(2_048_000));
        assert_eq!(telemetry.workers_summary(), "WORKERS 4 · SLOTS 1/3");
    }

    #[test]
    fn speed_history_tracks_peak_average_and_moving_average() {
        let mut hist = SpeedHistory::default();
        let t0 = Instant::now();
        hist.record(1000, DownloadState::Active, t0);
        hist.record(3000, DownloadState::Active, t0 + Duration::from_millis(300));
        hist.record(2000, DownloadState::Active, t0 + Duration::from_millis(600));
        assert_eq!(hist.samples.len(), 3);
        assert_eq!(hist.peak_bytes_per_sec, 3000);
        assert_eq!(hist.average_bytes_per_sec(), 2000);
        assert_eq!(hist.moving_average_series(2), vec![1000, 2000, 2500]);

        hist.record(0, DownloadState::Completed, t0 + Duration::from_secs(2));
        assert_eq!(hist.session_elapsed_secs(t0 + Duration::from_secs(10)), Some(2));
    }

    #[test]
    fn speed_history_accumulates_active_elapsed_across_pause_and_resume() {
        let persisted = PersistedSpeedTelemetry {
            peak_bytes_per_sec: 2048,
            avg_bytes_per_sec: 1024,
            active_elapsed_secs: 30,
            samples: vec![1024, 2048],
        };
        let mut hist = SpeedHistory::from_persisted(&persisted);
        let t0 = Instant::now();
        assert_eq!(hist.session_elapsed_secs(t0 + Duration::from_secs(600)), Some(30));

        // Resume 10 minutes later and run for 12s: total active elapsed should be 42s, not 642s.
        let resume_at = t0 + Duration::from_secs(600);
        hist.record(1500, DownloadState::Active, resume_at);
        assert_eq!(
            hist.session_elapsed_secs(resume_at + Duration::from_secs(12)),
            Some(42)
        );
        hist.record(0, DownloadState::Paused, resume_at + Duration::from_secs(12));
        assert_eq!(
            hist.session_elapsed_secs(resume_at + Duration::from_secs(999)),
            Some(42)
        );
    }

    #[test]
    fn format_unix_timestamp_utc_handles_epoch_and_modern_dates() {
        assert_eq!(format_unix_timestamp_utc(0), "—");
        assert_eq!(format_unix_timestamp_utc(1), "1970-01-01 00:00:01 UTC");
        assert_eq!(
            format_unix_timestamp_utc(1_700_000_000),
            "2023-11-14 22:13:20 UTC"
        );
    }

    #[test]
    fn format_duration_hms_formats_minutes_and_hours() {
        assert_eq!(format_duration_hms(0), "00:00");
        assert_eq!(format_duration_hms(65), "01:05");
        assert_eq!(format_duration_hms(3661), "01:01:01");
    }

    #[test]
    fn apply_auto_start_ui_options_respects_selection_and_inspector_flags() {
        let mut ctrl = QueueController::default();
        let existing_id = DownloadId::new();
        let new_id = DownloadId::new();
        ctrl.select_single(existing_id.clone());

        // When select_row = false and open_inspector = false, selection and inspector stay untouched.
        ctrl.settings.auto_workflow_select_row = false;
        ctrl.settings.auto_workflow_open_inspector = false;
        let mut inspector_collapsed = true;
        let outcome = ctrl.apply_auto_start_ui_options(new_id.clone(), &mut inspector_collapsed);
        assert_eq!(
            outcome,
            AutoStartUiOutcome {
                selected: false,
                expanded_inspector: false,
            }
        );
        assert_eq!(ctrl.selected_id, Some(existing_id));
        assert!(inspector_collapsed);

        // When select_row = true and open_inspector = true, new row is selected and inspector expands.
        ctrl.settings.auto_workflow_select_row = true;
        ctrl.settings.auto_workflow_open_inspector = true;
        let outcome = ctrl.apply_auto_start_ui_options(new_id.clone(), &mut inspector_collapsed);
        assert_eq!(
            outcome,
            AutoStartUiOutcome {
                selected: true,
                expanded_inspector: true,
            }
        );
        assert_eq!(ctrl.selected_id, Some(new_id.clone()));
        assert!(!inspector_collapsed);

        // If inspector is already expanded, expanded_inspector is false (no redundant animation).
        let outcome_again = ctrl.apply_auto_start_ui_options(new_id, &mut inspector_collapsed);
        assert_eq!(
            outcome_again,
            AutoStartUiOutcome {
                selected: true,
                expanded_inspector: false,
            }
        );
        assert!(!inspector_collapsed);
    }
}
