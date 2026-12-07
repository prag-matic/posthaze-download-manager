# Changelog

All notable changes to Posthaze Download Manager are documented in this file.
When a `vX.Y.Z` tag is pushed, `.github/workflows/release.yml` automatically uses the matching `## [X.Y.Z]` section below as the GitHub Release notes (falling back to GitHub's auto-generated notes if no section is present).

## [0.3.2] - 2026-12-07

### What's New
- **Download Workflows & IDM-Style Progress Window:**
  - Added configurable **Download Workflows** (**Pre-Flight**, **Auto-Start**, and **IDM-Style Progress Window**) in **Settings → Workflows** with SQLite persistence and unified URL routing.
  - Added `DownloadProgressWindow` with live throughput oscilloscope, per-segment connection telemetry, per-download KiB/s speed limiter, completion actions (*Open file*, *Open folder*, *Close window*), and single-pass checksum verification.
- **Linux x64 Cross-Platform Readiness:**
  - Added Linux x64 support and release packaging (`.deb`, `AppImage`, and portable `.tar.gz`).
- **Collapsible Plate Tabs & UI Polish (`posthaze-ui` & `extensions/chrome`):**
  - Adopted `TabsVariant::Plate` and collapsible tab panels from `chronophoto-ui` in the Inspector and Progress Window, and refined Settings, queue table, and browser extension popup layouts.
- **Documentation & GitHub Banner:**
  - Rewrote `README.md` with user-focused copy, updated `docs/PRODUCT.md`, and refreshed `assets/git_banner_mica_dark.png`.

## [0.3.1] - 2026-12-06

### What's New
- **Settings Window Guttered Layout & Clarity (`posthaze-ui`):**
  - Redesigned Settings with independent guttered `PanePlate` setting groups (`8px` recessed channel), a pinned header plate matching the sidebar surface, and a dedicated scrollbar gutter.
  - Compacted the theme picker into a 3-column single-row tile grid with an active-theme summary line, and added an **About** section to **Settings → System**.
  - Renamed **Categorize Downloads**, disabled dependent category controls when off, and hid the Category selector in **Pre-Flight** when categorization is disabled.
  - Quieted typography and clarified labels and helper copy across all six Settings tabs.
- **Persistent Speed Telemetry (`posthaze-engine` & Inspector):**
  - Added SQLite migration `0014_speed_telemetry.sql` and persisted download speed telemetry (`speed_telemetry`) for the Inspector speed graph and stats.

### Polish & Fixes
- **Deterministic CLI Fault-Injection Tests (`posthaze-cli`):** Seeded the `serve` fault-injection test with `--seed` and `SplitMix64`.

## [0.3.0] - 2026-12-06

### What's New
- **Standalone `chronophoto-ui` `0.2.0` Design System & Full UI Overhaul:**
  - Extracted the Chronophotographic Interval Plate design system into the standalone `chronophoto-ui` (`v0.2.0`) crate, removing in-tree UI shims (`grid_cells.rs`, `theme.rs`) and unifying tokens, palettes, motion primitives, and Windows 11 Mica backdrop sync across all windows.
  - **Main Window Chrome & Command Palette:** Adopted `WindowTitleBar`, `StatusBar` (live queue counts, total throughput, and active worker telemetry), `ToastStack` (in-app transient notifications), and `CommandPalette` (`Ctrl+K` quick actions and transfer commands).
  - **Transfer Table & Context Menus:** Adopted `EmptyState` (for empty queue and filtered-empty states), `ScrollArea`/`Scrollbar`, `PopupMenu` context menus, and a redesigned inline category filter cell.
  - **Pre-Flight, Integrity & Inspector:** Added `Spinner` probing/hashing indicators and `Accordion` collapsible disclosures for HTTP headers, transfer segments, and file details.
  - **Settings Controls Overhaul:** Replaced legacy Settings inputs with `chronophoto-ui` `0.2.0` `NumberInput` (unified `140px` counter widths), `Select`, `Switch`, `Checkbox`, and `GridNavRow` sidebar navigation, with the action footer stacked cleanly below the sidebar and scroll pane.
- **Standalone Add URL Window:** Added a dedicated **Add URL** OS window (`Ctrl+N` / toolbar action) with URL and cURL command parsing, keyboard shortcuts, and Mica backdrop sync.
- **Post-Probe Auto-Categorization (`posthaze-engine`):** Downloads started without a pre-flight probe (such as browser handoffs or CLI enqueues) now resolve their category and destination folder from the server's `Content-Disposition` filename and final redirected URL, updating SQLite and creating the target directory automatically.

### Polish & Fixes
- **Layout, Seams & Quieter Chrome:** Collapsed the sidebar `SplitSash` to a single-line seam, aligned the table category filter cell, and toned down the titlebar update chip and command palette trigger.
- **Destination Directory & Folder Memory Guards:** Ensured destination directories are created on enqueue (`enqueue_download`, `enqueue_paused_download`, and direct `download`), normalized Windows case-insensitive path comparisons, and prevented default-folder downloads from overwriting per-category `"remember last folder"` memory when auto-categorization is disabled.

## [0.2.3] - 2026-11-24

### What's New
- **Customizable Download Categories & Rule Routing:**
  - Added persistent download categories (`Archives`, `Video`, `Audio`, `Documents`, `Programs`, `General`, plus custom categories) with file-extension rules, host/URL wildcard patterns, dynamic `<Default Save Folder>\<Category>` routing, custom destination overrides, and per-category `"remember last selected folder"` memory.
  - Added a toggleable **Prioritize host / URL rules over extensions** precedence switch (enabled by default), extension-conflict detection, and a live **Rule Tester** in **Settings → Downloads**.
  - Added a searchable category picker drawer, inline chip-style **File types** and **Host / URL** rule editors, a **Category** selector in **Add Download / Pre-Flight**, and a live **Category** filter in the main queue toolbar.
- **Server File Timestamps:** Added optional **Set file creation date as provided by the server** (`HTTP Last-Modified`) support to preserve server file timestamps on completed downloads.
- **Metallic App Icon:** Updated the desktop executable icon (`posthaze.ico`), embedded UI app icon, and Chrome extension icons (`16px`–`128px`) to the brushed-steel metallic Posthaze icon.

### Polish & Fixes
- **Mica & Hairline Alignment:** Aligned the titlebar-to-sidebar vertical divider seams in both the main window and standalone Settings window, and extended Windows 11 Mica translucency cleanly into the Settings content panel.
- **Extension Popup Consistency:** Refined the Chrome Browser Capture popup spacing, typography, and hairline grid framing.

## [0.2.2] - 2026-11-24

### What's New
- **Standalone Settings Window & 6-Tab Cleanup:** Upgraded Settings into its own resizable OS window (`Ctrl+,`, tray menu, or TitleBar update chip) and reorganized options into 6 clean tabs (`General`, `Downloads`, `Network`, `Appearance`, `Integrations`, `System`).
- **In-Process Windows Toast Notifications:** Replaced external PowerShell notification spawns with native WinRT toasts (`Posthaze.DownloadManager` AUMID) that open/select transfers on click, offer **Open File**, **Show in Folder**, and **Retry** action buttons, display cleaner 3-line details, and include a new opt-in **Download Started** toggle.
- **File Integrity Verification & Recycle Bin Safety:**
  - Single-pass **Verify Checksum / File Integrity** modal computing `BLAKE3`, `SHA-256`, `SHA-512`, `SHA-1`, `MD5`, and `CRC32` with paste-to-verify (`PASTE` / raw / Base64 / `Repr-Digest`) and server digest matching.
  - Configurable **Windows Recycle Bin** deletion mode (`Keep on Disk`, `Recycle Bin`, `Permanent` via `Shift+Delete`).
  - Persisted destination **Folder History** quick-picks in the Add Download window.
- **Browser Extension Wave 2:** Added CHIPS partitioned cookie capture, active-tab `Referer` fallback, Chrome `DownloadItem` byte-size forwarding with signed-URL single-stream hints, domain/extension/min-size skip filters, and pre-filled Extension ID registration using `posthaze-cli.exe` directly without `.cmd` shims.
- **Refreshed App Icon & Installer Branding:** Updated desktop app icons, tray icons, Chrome extension icons, and Windows 11 Inno Setup wizard assets.

### Fixes
- **Duplicate & Collision Handling:** Normalized `(n)` auto-renamed suffixes in duplicate-URL/file detection and reserved active/paused output paths to prevent concurrent overwrites.
- **Zero Console Flashes & Modal Polish:** Added `CREATE_NO_WINDOW` to post-download external command hooks, eliminated silent fast-completion notification drops, and aligned all in-window modal action footers and copy buttons flush against their card frames.
- **Transfer & Probe Resilience:** Added disk-space and FAT32 `4 GiB - 1` pre-flight validation, persisted HTTP redirect target URLs, and improved `429 Retry-After` and slow-worker shedding recovery.

## [0.2.1] - 2026-11-23

### What's New
- **Drag & Drop Files Out of Posthaze UI:** Drag single or multi-selected completed downloads directly from the download table into Windows Explorer, the Desktop, browsers, or chat apps via native Windows OLE (`CF_HDROP`).
- **Windows Platform Performance:**
  - Enabled Windows 11 EcoQoS (`ProcessPowerThrottling`) while hidden in the System Tray with zero active downloads.
  - Replaced `reg.exe` subprocesses with in-process Win32 Registry APIs for browser Native Messaging registration.
  - Added `FILE_FLAG_SEQUENTIAL_SCAN` to `compute_file_blake3` integrity checks.

### Fixes
- **Shell Open Crash Fix:** Offloaded `ShellExecuteW` / `explorer.exe` launches off the GPUI main thread with COM STA initialization to prevent `RefCell already borrowed` panics when opening downloaded files (including `.zip` archives).
- **Windows Known Downloads Folder:** `default_downloads_dir()` now queries `SHGetKnownFolderPath(FOLDERID_Downloads)` so custom or relocated Windows Downloads folders are honored.
- **Chrome Extension History & Offline Fallback:** Ignored historical/paused Chrome downloads on `onCreated` and added a native-host `ping` check so Chrome keeps downloads when Posthaze is not running.
- **cURL & Probe Reliability:** Fixed Windows `cmd` Copy-as-cURL `^\^"` inner-quote unescaping and stripped `If-Modified-Since` / `If-None-Match` headers during probes.

## [0.2.0] - 2026-11-22

### What's New
- **Windows 11 Mica Themes:** Added **Mica (System)**, **Mica Dark**, and **Mica Light** themes with automatic light/dark switching and clean fallback on Windows 10.
- **Lower RAM & Idle CPU (Same Full Speed):**
  - Cut transfer memory usage by up to 4× during heavy or multi-file downloads while improving sustained disk write speeds.
  - Paused background UI rendering and removed tray polling when minimized to the System Tray (near-0% idle CPU).
  - Made large download lists smoother with less memory churn and faster SQLite checkpoints.
- **Built-In Auto-Updater:** Automatically checks GitHub Releases for updates with Ed25519 + SHA-256 verification and one-click silent upgrades (update alerts only in portable mode).
- **Dynamic Top Toolbar:** Shows quick, labelled actions whenever you select one or more downloads.
- **Redesigned Windows 11 Installer:** Follows Windows Light/Dark mode with new Posthaze branding, adds `posthaze-cli` to your user `PATH` by default, safely closes tray instances during upgrades, and cleans up browser integration on uninstall.

## [0.1.1] - 2026-11-20

- Initial public Windows release with multi-connection HTTP/HTTPS engine, SQLite crash recovery, GPUI desktop UI, System Tray support, Browser Capture Native Messaging Host, and portable mode.
