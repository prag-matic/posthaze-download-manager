# Product

<!-- impeccable:product-schema 1 -->

## Platform

Windows 10 (1809+) / Windows 11 x64 and Linux x64

## Stack

Rust (Edition 2024) + GPUI & GPUI Kit + `chronophoto-ui` (`0.2.0` GPU-accelerated desktop UI), Tokio async runtime, `reqwest` (`rustls-tls`) HTTP/HTTPS client, SQLite via `sqlx` (WAL mode), `BLAKE3` / `SHA-256` / `SHA-512` / `SHA-1` / `MD5` / `CRC32` integrity verification, `ed25519-dalek` + `sha2` auto-updater verification, `tray-icon`, Win32 DWM (`windows-sys`), `clap` headless CLI (`posthaze-cli`), and a Manifest V3 browser extension (`extensions/chrome/`).

## Users

Windows 10/11 and Linux x64 power users and heavy downloaders who regularly fetch large files and want IDM-class multi-connection throughput, dynamic work-stealing, browser handoff, and crash-safe pause/resume without Electron bloat or legacy shareware clutter.

## Product Purpose

Posthaze Download Manager is a native download manager built to maximize sustainable HTTP/HTTPS download throughput, minimize CPU and RAM usage, and deliver reliable pause, resume, and crash recovery in a fast, quiet desktop application.

## Positioning

Unlike browser-built-in downloaders (single-stream or easily broken on drops) or heavy Electron/legacy download managers, Posthaze pairs a headless, benchmarkable Rust multi-connection engine (HTTP Range segmentation, dynamic work-stealing, positional `.part` writer, SQLite WAL persistence) with a lightweight native GPUI + `chronophoto-ui` desktop interface and a zero-loss Manifest V3 browser extension.

## Operating Context

- **Main desktop window (`posthaze-ui`):** Transfer queue table with inline category filtering, `CommandPalette` (`Ctrl+K`), `StatusBar`, `ToastStack`, drag-and-drop (`CF_HDROP`) out of the queue, and 8 built-in themes including Windows 11 Mica (System, Dark, Light).
- **Task-specific OS windows:** Standalone **Add URL** (`Ctrl+N`, URL and `cURL` parsing), **Pre-Flight** (probe, save-folder history, category selector, worker count), **IDM-Style Progress Window** (live throughput oscilloscope, per-segment table, per-download speed limiter, completion actions, checksum verification), and 6-tab **Settings** (`Ctrl+,`: General, Downloads, Network, Appearance, Integrations, System).
- **Background & OS integration:** System Tray mode with Windows 11 EcoQoS (`0.0000 s` idle CPU, `~86 MiB` RAM with 500 queued rows), native WinRT toast notifications, and Windows Recycle Bin deletion modes.
- **Browser capture (`extensions/chrome/`):** Manifest V3 extension for Chrome, Edge, and Brave communicating via Chromium Native Messaging (`com.posthaze.host`), forwarding session/CHIPS/incognito cookies, `Referer`, and `User-Agent` headers with `Alt+Click` bypass and automatic browser fallback when Posthaze is closed.
- **Headless / CLI (`posthaze-cli`):** Standalone CLI (`download`, `list`, `resume`, `cancel`, `delete`, `bench`) and Native Messaging host, decoupled from the GUI.

## Capabilities and Constraints

- **Current Scope (`v0.3.1`):**
  - Windows 10/11 x64 (Inno Setup installer & Portable ZIP) and Linux x64 (`.deb`, `AppImage`, Portable `.tar.gz`).
  - HTTP/HTTPS multi-connection downloading with `HEAD`/`Range` fallback probing, dynamic segment splitting (work-stealing), exponential-backoff retries, and SQLite WAL crash recovery.
  - Configurable **Download Workflows** (**Pre-Flight**, **Auto-Start**, **IDM-Style Progress Window**), customizable **Download Categories** with extension and host/URL routing rules, HTTP/HTTPS/SOCKS5 proxy hot-swapping, and global/per-download bandwidth limits.
  - Single-pass multi-hash checksum verification (`BLAKE3`, `SHA-256`, `SHA-512`, `SHA-1`, `MD5`, `CRC32`) and Ed25519 + SHA-256 signed GitHub Releases auto-updates.
- **Strict architectural boundary:** `posthaze-ui` must remain completely decoupled from `posthaze-engine` and communicate only via `EngineBridge` / `EngineEvent`; the UI never directly manages HTTP connections or file segments.
- **Current Non-goals:** BitTorrent, DRM/streaming video extraction, FTP/SFTP, and cloud account synchronization.

## Brand Commitments

- **Product name:** Posthaze Download Manager (working name in early architecture doc: Velocity Download Manager / VDM).

## Evidence on Hand

- Architecture specification and ADRs in [`docs/Architecture Proposal - Windows Download Manager.md`](Architecture%20Proposal%20-%20Windows%20Download%20Manager.md) and [`docs/adr/`](adr/0001-multi-crate-cargo-workspace.md).
- Design system and domain vocabulary in [`docs/DESIGN.md`](DESIGN.md) and [`docs/GLOSSARY.md`](GLOSSARY.md).
- Shipped release history in [`CHANGELOG.md`](../CHANGELOG.md) (`v0.1.0` through `v0.3.1`).
- Real-world and loopback benchmarks in [`docs/benchmarks/ticket-04-work-stealing.md`](benchmarks/ticket-04-work-stealing.md) (`3.17×` work-stealing speedup) and [`docs/benchmarks/ram-and-performance-optimization.md`](benchmarks/ram-and-performance-optimization.md) (`85.76–86.73 MiB` tray RAM, `0.0000 s` idle CPU, `1.8–4.2 Gbps` loopback medians).
- Desktop, theme, and installer screenshots in [`assets/themes/`](../assets/themes/) and [`docs/screenshots/`](screenshots/).

## Product Principles

1. **Throughput without bloat:** Maximize sustainable bandwidth utilization while keeping CPU and RAM overhead minimal.
2. **Engine independence:** Every core download capability works and is testable headlessly in `posthaze-engine` and `posthaze-cli`, independent of `posthaze-ui`.
3. **Resilient by default:** Pause, resume, retry, and crash recovery are first-class invariants backed by SQLite WAL state and positional `.part` writes.
4. **Native desktop craft:** Respect Windows 10/11 and Linux desktop expectations for clarity, keyboard-first navigation, scanability, and responsiveness.
