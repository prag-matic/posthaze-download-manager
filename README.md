<div align="center">

<img src="assets/git_banner_mica_dark.png" alt="Posthaze Download Manager" width="100%" />

<br />
<br />

**Finish large downloads faster and pick up right where they left off.**  
Posthaze is a native Rust download manager for Windows 10/11 and Linux. It splits files across parallel connections, saves progress continuously to SQLite, and captures downloads from Chrome, Edge, and Brave with your login session intact.

<p>
  <a href="https://github.com/prag-matic/posthaze-download-manager/releases/latest"><img src="https://img.shields.io/github/v/release/prag-matic/posthaze-download-manager?style=flat-square&color=E58A35" alt="Latest Release" /></a>
  <a href="https://github.com/prag-matic/posthaze-download-manager/actions/workflows/ci.yml"><img src="https://github.com/prag-matic/posthaze-download-manager/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
  <a href="https://github.com/prag-matic/posthaze-download-manager/releases/latest"><img src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20x64-0078D4?style=flat-square" alt="Platform: Windows | Linux x64" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-22C55E?style=flat-square" alt="License: MIT" /></a>
</p>

[**Download Latest Release**](https://github.com/prag-matic/posthaze-download-manager/releases/latest) · [**What It Does**](#what-it-does) · [**Install**](#install) · [**Browser Extension**](#connect-chrome-edge-or-brave) · [**Benchmarks**](#measured-performance) · [**Build from Source**](#technical-details--build-from-source) · [**Docs**](docs/README.md)

</div>

---

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/themes/posthaze-ui-chronophotographic.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/themes/posthaze-ui-archival.png">
    <img src="assets/themes/posthaze-ui-chronophotographic.png" alt="Posthaze Download Manager — Desktop Interface" width="100%">
  </picture>
</p>

<details>
<summary><b>More screenshots (Windows 11 Mica, Built-in Themes &amp; App Windows)</b></summary>

<br />

**Windows 11 Mica Dark**
![Posthaze — Windows 11 Mica Dark](assets/themes/posthaze-ui-mica-dark.png)

**Windows 11 Mica Light**
![Posthaze — Windows 11 Mica Light](assets/themes/posthaze-ui-mica-light.png)

**Built-in Themes (Blueprint Cyanotype, Phosphor Amber, Nordic Frost, Archival Paper)**
<p align="center">
  <img src="assets/themes/posthaze-ui-cyanotype.png" alt="Posthaze — Blueprint Cyanotype" width="49%" />
  <img src="assets/themes/posthaze-ui-phosphor.png" alt="Posthaze — Phosphor Amber" width="49%" />
  <img src="assets/themes/posthaze-ui-nordic.png" alt="Posthaze — Nordic Frost" width="49%" />
  <img src="assets/themes/posthaze-ui-archival.png" alt="Posthaze — Archival Paper" width="49%" />
</p>

**Progress Window, Pre-Flight, Settings & Browser Extension**
<p align="center">
  <img src="docs/screenshots/posthaze-ui-micaDark-progress-window.png" alt="Posthaze — IDM-Style Progress Window" width="48%" />
  <img src="docs/screenshots/posthaze-ui-preflight-window.png" alt="Posthaze — Pre-Flight Window" width="48%" />
  <img src="docs/screenshots/posthaze-ui-micaDark-settings.png" alt="Posthaze — Settings Window" width="48%" />
  <img src="docs/screenshots/posthaze-browser-extension.png" alt="Posthaze — Browser Extension" width="48%" />
</p>

</details>

---

## What it does

### Saturate your connection instead of stalling at 95%
Most multi-connection downloaders split a file into fixed chunks at the start. If one connection hits a slow route, the other workers sit idle while you wait on the last piece. Posthaze splits files dynamically and reassigns idle workers to help finish slow segments. In real-world testing on a 115.46 MiB GitHub MSI at 8 connections, dynamic work-stealing cut transfer time from `38.35 s` to `12.08 s` (**3.17× faster**).

### Pause, reboot, or drop Wi-Fi without losing progress
Every downloaded chunk is written directly to its position in a `.part` file and recorded in a local SQLite database. Pause a 20 GiB file mid-transfer, shut down your PC, or recover from a dropped network connection, then resume from the exact byte you left off.

### Hand off downloads straight from Chrome, Edge, or Brave
Install the bundled Manifest V3 extension and Posthaze intercepts browser downloads and right-click links along with your login cookies (including incognito and CHIPS partitioned cookies), `Referer`, and `User-Agent` headers.
- Hold **`Alt+Click`** on any link to let the browser download it normally.
- Click **Exclude Site** in the toolbar popup to skip specific domains.
- If Posthaze is closed when a download starts, the browser keeps your original transfer running untouched.

### Choose how each download runs
Pick your default workflow in **Settings → Workflows**, or override it per source ([workflow guide](docs/download-workflows.md)):
- **Pre-Flight:** Probes the URL first so you can inspect the filename, file size, and server headers, change the save folder, and adjust worker count before starting.
- **Auto-Start:** Skips the prompt, routes the file into your configured category folder, and starts downloading immediately.
- **IDM-Style Progress Window:** Opens a dedicated window per download with a live speed graph, per-connection status table, per-download speed limit, checksum verification, and completion actions (*Open file*, *Open folder*, or *Close window*).

### Stay light in the background
Posthaze is written in Rust with GPU-accelerated GPUI rendering and 8 built-in themes, including **Mica (System)**, **Mica Dark**, and **Mica Light** on Windows 11 (with automatic opaque fallback on Windows 10). When minimized to the System Tray with 500 downloads in the queue, it uses **86.73 MiB of RAM** and **0.0000 s of CPU**.

### Organize, verify, and automate
- Sort incoming files automatically into folders (`Archives`, `Video`, `Audio`, `Documents`, `Programs`, `General`, or custom categories) using file-extension and URL/host rules.
- Paste raw URLs or `cURL` commands into the standalone **Add URL** window (`Ctrl+N`), and jump to any action with the **`Ctrl+K` Command Palette**.
- Route traffic through HTTP, HTTPS, or SOCKS5 proxies, cap global or per-download bandwidth, and drag completed files straight out of the queue into Windows Explorer.
- Verify finished downloads against `BLAKE3`, `SHA-256`, `SHA-512`, `SHA-1`, `MD5`, or `CRC32` hashes in one pass, delete safely to the Windows Recycle Bin, and receive **Ed25519 + SHA-256** verified auto-updates from GitHub Releases.
- Script or schedule transfers from the terminal with `posthaze-cli`.

---

## Install

Download the latest release for **Windows 10 (1809+) / Windows 11 x64** or **Linux x64** from [**GitHub Releases**](https://github.com/prag-matic/posthaze-download-manager/releases/latest):

| Package | File | Best For |
|---|---|---|
| **Windows Installer** | `posthaze-*-windows-x64-setup.exe` | Most Windows users. Installs per-user (no admin required), creates Start Menu shortcuts, adds `posthaze-cli` to `PATH`, bundles the browser extension, and supports one-click auto-updates. |
| **Windows Portable ZIP** | `posthaze-*-windows-x64-portable.zip` | USB drives or zero-install setups. Extract anywhere and keep your database, settings, and logs inside `./data/`. |
| **Linux `.deb` Package** | `posthaze_*_amd64.deb` | Debian and Ubuntu. Installs `posthaze-ui` and `posthaze-cli` into `/usr/bin/` with a `.desktop` entry and icons. |
| **Linux `AppImage`** | `posthaze-*-x86_64.AppImage` | Any modern Linux distribution (`chmod +x` and run). |
| **Linux Portable `.tar.gz`** | `posthaze-*-linux-x64.tar.gz` | Portable Linux archive with `posthaze.portable`, `.desktop` file, icons, and the browser extension. |

> [!NOTE]
> **Windows SmartScreen:** Release binaries are not signed with a paid Authenticode certificate yet. If SmartScreen prompts on first launch, verify the file against `SHA256SUMS.txt` on the release page, then click **More info → Run anyway**:
> ```powershell
> Get-FileHash .\posthaze-0.3.2-windows-x64-setup.exe -Algorithm SHA256
> ```

---

## Connect Chrome, Edge, or Brave

The Manifest V3 browser extension lives in `extensions/chrome/` (included in the Windows Installer at `%LOCALAPPDATA%\Programs\Posthaze\extensions\chrome` and inside the Portable ZIP):

1. Open `chrome://extensions` (or `edge://extensions` / `brave://extensions`).
2. Turn on **Developer mode**, click **Load unpacked**, and select the `extensions/chrome/` folder (pinned to Extension ID `eiophahfcjidkfgdddgejjglglaopahi`).
3. In Posthaze, open **Settings → Integrations** and click **REGISTER NATIVE HOST**.
4. Click the **Posthaze** icon in your browser toolbar and confirm the badge shows **UI ONLINE** or **HOST READY**.

See [`extensions/chrome/README.md`](extensions/chrome/README.md) for capture filters, `Alt+Click` bypass behavior, and the PowerShell CLI registration fallback.

---

## Measured performance

Tested on Windows 11 Pro (Intel Core i5-11320H, 16 GiB RAM, NVMe SSD) with release builds. Full tables and methodology are in [`docs/benchmarks/`](docs/benchmarks/ram-and-performance-optimization.md).

| Metric | Measured Result | Source |
|---|---|---|
| **Work-stealing speedup** (`115.46 MiB` GitHub MSI, 8 connections) | **3.17× faster** (`38.35 s` → `12.08 s`, `80.17 Mbps` avg; `192.51 Mbps` peak at 32 conn) | [Work-Stealing Benchmark](docs/benchmarks/ticket-04-work-stealing.md) |
| **Sustained loopback throughput** (`1 GiB` transfer, `16 MiB` writer buffer) | **`1.8–4.2 Gbps`** medians (peaks up to **`7.0 Gbps`**) | [RAM & Perf Results](docs/benchmarks/ram-and-performance-optimization.md) |
| **SQLite WAL checkpoint overhead** | **~0–5%** (within loopback variance) | [SQLite Checkpoint Benchmark](docs/benchmarks/milestone-02-sqlite-checkpoint-overhead.md) |
| **Memory — Cold Idle (Tray / Visible)** | **`85.76 MiB`** (Tray) / **`97.13 MiB`** (Visible) Working Set | [RAM & Perf Results](docs/benchmarks/ram-and-performance-optimization.md) |
| **Memory & CPU — 500 Downloads Queued (Tray)** | **`86.73 MiB`** (`+0.97 MiB` delta) & **`0.0000 s` CPU** over 10 s | [RAM & Perf Results](docs/benchmarks/ram-and-performance-optimization.md) |

---

## Technical details & build from source

<details>
<summary><b>Workspace crates, tech stack, and build commands</b></summary>

### Workspace Structure (Rust Edition 2024)

| Crate | Purpose |
|---|---|
| `crates/posthaze-engine` | Decoupled HTTP/HTTPS multi-connection engine, adaptive work-stealing scheduler, positional disk writer, SQLite WAL persistence, checksum hashing |
| `crates/posthaze-ui` | Native Windows 10/11 & Linux GPUI + GPUI Kit + [`chronophoto-ui`](https://github.com/prag-matic/chronophoto-ui) desktop app, System Tray, Win32 DWM Mica themes, Ed25519 + SHA-256 auto-updater |
| `crates/posthaze-cli` | Headless CLI (`download`, `list`, `resume`, `cancel`, `delete`, `bench`) and Chromium Native Messaging Host |
| `crates/posthaze-keytool` | Internal release tool (`publish = false`) for Ed25519 signing and signature verification |

### Stack Overview
- **Engine & Async:** Tokio (bounded worker & blocking pools), `reqwest` (`rustls-tls`), `bytes` recycled chunk pool
- **Storage:** SQLite via `sqlx` (WAL mode, `synchronous = NORMAL`, automatic idle memory shrink)
- **Desktop UI:** GPUI + `gpui-kit` + `chronophoto-ui`, `tray-icon`, Win32 DWM (`windows-sys`)
- **Security & Integrity:** `ed25519-dalek` + `sha2` (auto-updater verification), `blake3` (file integrity), per-user Inno Setup 6.7+ installer

### Build & Run From Source

On Linux (Ubuntu/Debian), install the GPUI & D-Bus system dependencies first:

```bash
sudo apt-get install -y libxkbcommon-dev libwayland-dev libvulkan-dev libssl-dev pkg-config libdbus-1-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
```

```powershell
# Run full test suite
cargo test --workspace

# Launch the desktop UI (release)
cargo run --release -p posthaze-ui

# Use the headless CLI
cargo run --release -p posthaze-cli -- download "<URL>"
cargo run --release -p posthaze-cli -- list
cargo run --release -p posthaze-cli -- resume <DOWNLOAD_ID>
cargo run --release -p posthaze-cli -- bench --sizes 100M -c 1,4,8,16 --runs 3
```

</details>

---

## Documentation

- [Documentation Index](docs/README.md) — Architecture, milestones, ADRs, and API docs
- [Download Workflows & IDM-Style Progress Window](docs/download-workflows.md) — Pre-Flight, Auto-Start, and per-download progress window
- [Auto-Updater & Signature Verification](docs/auto-updater.md) — Ed25519 + SHA-256 upgrades and portable mode
- [Release Packaging & Portable Mode](docs/release-packaging-and-portable-mode.md) — Windows installer, `posthaze.portable`, System Tray, and logs
- [Creating Themes](docs/creating-themes.md) — 8 built-in themes (including Windows 11 Mica) and palette tokens
- [Settings, Custom Headers & Context Menu](docs/settings-and-context-menu.md) — 6-tab Settings, proxies, throttling, and Paste as cURL
- [Table-Grid Cell UI System & Interface Customization](docs/table-grid-ui-and-customization.md) — `CommandPalette` (`Ctrl+K`), `StatusBar`, `ToastStack`, and `chronophoto-ui` primitives
- [Independent Pre-Flight Window, Folder Picker & Extension Lock](docs/preflight-window-and-pickers.md) — Probe window, `SAVE TO` dropdown, and duplicate safeguards
- [Benchmarking & Stress-Testing Guide](docs/benchmarking.md) — How to reproduce throughput and memory results
- [Changelog](CHANGELOG.md) — Release history

---

## Credits

Posthaze is built on top of these open-source projects:

- **UI & Windows Integration:** [GPUI](https://www.gpui.rs/) (Zed Industries), [gpui-kit](https://crates.io/crates/gpui-kit), [tray-icon](https://crates.io/crates/tray-icon), [windows-sys](https://crates.io/crates/windows-sys), [image](https://crates.io/crates/image), [tauri-winres](https://crates.io/crates/tauri-winres)
- **Networking & Async Runtime:** [Tokio](https://tokio.rs/), [reqwest](https://crates.io/crates/reqwest) + [rustls](https://github.com/rustls/rustls), [futures-util](https://crates.io/crates/futures-util), [bytes](https://crates.io/crates/bytes)
- **Storage & Data:** [SQLx](https://crates.io/crates/sqlx) (SQLite), [Serde](https://serde.rs/), [uuid](https://crates.io/crates/uuid), [semver](https://crates.io/crates/semver)
- **Cryptography & Integrity:** [BLAKE3](https://github.com/BLAKE3-team/BLAKE3), [ed25519-dalek](https://crates.io/crates/ed25519-dalek), [sha2](https://crates.io/crates/sha2)
- **CLI, Diagnostics & Packaging:** [clap](https://crates.io/crates/clap), [tracing](https://crates.io/crates/tracing), [thiserror](https://crates.io/crates/thiserror), [Criterion.rs](https://crates.io/crates/criterion), [Inno Setup](https://jrsoftware.org/isinfo.php)

---

## Contributing & License

- **Contributing:** Bug reports, feature requests, and pull requests are welcome. Before opening a PR, please review [`docs/CODING_STANDARDS.md`](docs/CODING_STANDARDS.md) and run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo doc --workspace --no-deps`, and `./scripts/check-repo.ps1`.
- **License:** Released under the [MIT License](LICENSE).
