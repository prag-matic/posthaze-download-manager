# Download Workflows & IDM-Style Progress Window

Posthaze supports three configurable **Download Workflow**s (`DownloadWorkflow`) in **Settings → Workflows**, with optional per-source overrides for `Browser Capture` and manual URL entry:

1. **Pre-Flight (`Preflight`, Default):** Opens the `Pre-Flight` window to probe the URL, confirm the destination folder, filename, and `Worker` count, and enqueue the `Download` into the main `Queue`.
2. **Auto-Start to UI (`AutoStart`):** Skips `Pre-Flight`, silently probes the URL (unless `skip_probe` is set), resolves the destination using `Download Category` rules and `default_output_dir`, maps `CollisionPolicy::Ask` to `CollisionPolicy::Rename`, and enqueues/starts the `Download` directly in the main UI according to `auto_workflow_*` preferences.
3. **IDM-Style Progress Window (`ProgressWindow`):** Opens `Pre-Flight` to confirm save path, filename, and `Worker` count, then closes `Pre-Flight` and opens a dedicated, cascaded **Download Progress Window** (`DownloadProgressWindow`) for that `Download`.

## `DownloadProgressWindow`

A `DownloadProgressWindow` can be opened for any `Download` via the `ProgressWindow` workflow, the `Pre-Flight` per-download toggle, row double-click, or the `Open Download Window` context menu action. Open windows are tracked by `DownloadId` in `ProgressWindowRegistry`—re-opening an already-open `Download` activates its existing window, while new windows cascade cleanly.

Each window provides four tabs:

1. **Status & Connections:** Live throughput oscilloscope (`SpeedHistory`), overall progress and byte-map ruler, and a per-`Segment` connections table.
2. **Speed Limiter:** Per-`Download` KiB/s bandwidth cap (`0` = unlimited) composing with the global `BandwidthLimiter`.
3. **Options on Completion:** Per-window checkboxes for:
   - *Close window when done* (initialized from `Settings::progress_window_close_on_complete`, default `false`)
   - *Open file when done*
   - *Open folder when done*

   Checked actions execute automatically once when the `Download` transitions to `Completed`. When *Close window when done* is unchecked, the window remains open with **Open**, **Open Folder**, and **Close** footer controls.
4. **Details & Checksums:** Displays the target output path, `.part` path, source/final URLs, `Validator`s (`ETag`, `Last-Modified`), `Content-Length`, range/worker metadata, request headers, and on-demand `Integrity Checksum` computation and comparison (`BLAKE3`, `SHA-256`, `SHA-512`, `SHA-1`, `MD5`, `CRC32`) via `DownloadEngine::compute_file_checksums`.
