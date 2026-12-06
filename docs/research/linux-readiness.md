# Linux Readiness Investigation

**Verdict:** **Partially Ready — Not Yet Ready to Ship**

An extensive Linux port is currently present as uncommitted working-tree changes across `posthaze-engine`, `posthaze-cli`, `posthaze-ui`, `extensions/chrome/install-native-host.sh`, `packaging/linux/posthaze.desktop`, `.github/workflows/ci.yml`, `.github/workflows/release.yml`, and `docs/CODING_STANDARDS.md`. The core engine, CLI, IPC bridge, tray, and notification backends are substantially implemented, **but** there are guaranteed Linux CI test failures, broken `.deb` and `AppImage` packaging scripts in `release.yml`, and several desktop integration bugs/gaps that prevent shipping as-is.

---

## Verification Scope

### Verified Locally (Windows Host)
- `scripts/check-repo.ps1`: **Passed** (`repo checks passed (version 0.3.1)`).
- `cargo check --workspace`: **Passed**.
- `cargo clippy --workspace --all-targets -- -D warnings`: **Passed**.
- `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS="-D warnings"`: **Passed**.
- `cargo test -p posthaze-cli`: **Passed** (12 unit + 35 integration tests across `cli_persistence`, `e2e_tier1_cli`, `e2e_tier2_cli_boundaries`, `e2e_tier3_cli_combinations`, `e2e_tier4_cli_scenarios`, `native_host_roundtrip`).
- `cargo test -p posthaze-ui`: **Passed** (74 unit tests).

### Not Verified (No Linux Host / Toolchain Available Locally)
- `rustup target list --installed` reports only `x86_64-pc-windows-msvc`, and `wsl --status` reports only `docker-desktop` (no Linux distribution).
- Consequently, the following were **not** executed:
  - Linux compilation (`cargo check` / `cargo clippy` / `cargo test --workspace` on `x86_64-unknown-linux-gnu`) with `gpui`, `ksni`, `notify-rust`, `trash`, and `libc`.
  - `.github/workflows/release.yml` packaging (`tar.gz`, `dpkg-deb`, `appimagetool`).
  - Live Linux runtime behavior (Wayland/X11 windowing, `ksni` StatusNotifierItem tray, `notify-rust` D-Bus notifications, `xdg-open` / `FileManager1` D-Bus calls, XDG Desktop Portal `ashpd` folder picker, and Chromium Native Messaging over Unix domain sockets).

---

## Prioritized Blockers & Gaps

### P0 — Guaranteed Linux CI, Test, and Packaging Failures

1. **Unit tests in `posthaze-ui` will fail on Linux (`cargo test --workspace`):**
   - `crates/posthaze-ui/src/updater.rs:603-618` (`parse_release_skips_draft_and_prerelease_and_enforces_url_prefix`) and `crates/posthaze-ui/src/updater.rs:668-751` (`download_and_verify_round_trips_against_local_http_server`):
     - On non-Windows (`#[cfg(not(target_os = "windows"))]`), `parse_release` (`crates/posthaze-ui/src/updater.rs:204-221`) ignores `enforce_url_prefix` (`let _ = enforce_url_prefix;`), looks for `-linux-x64.tar.gz`, and sets `setup_url`, `sig_url`, and `sums_url` to empty strings when absent.
     - `sample_release_json` (`updater.rs:561-586`) only emits `-windows-x64-setup.exe` assets. As a result, `parse_release(&untrusted, true).is_err()` (line 612), `assert_eq!(parsed.setup_name, ...)` (line 617), and `download_and_verify_update` against empty URLs (line 735) will fail on `ubuntu-latest` in `.github/workflows/ci.yml:95` and `.github/workflows/release.yml:254`.
   - `crates/posthaze-ui/src/notifications.rs:804-871` (`builds_clear_completed_and_failed_toast_xml_and_actions`, `formats_folder_label_concisely`):
     - Uses `PathBuf::from(r"D:\Downloads\Anime\Episode & Special <01>.mkv")` and `PathBuf::from(r"D:\Downloads\installer.exe")`. On Linux, `\` is not a path separator, so `Path::parent()` returns `Some("")` instead of `D:\Downloads\Anime` / `D:\Downloads`, failing the assertions at `notifications.rs:816`, `notifications.rs:856`, and `notifications.rs:870`.
   - `crates/posthaze-ui/src/modals.rs:2292-2300` (`folder_paths_equal_and_disambiguation_handle_slashes_and_duplicate_leafs`):
     - Asserts `folder_paths_equal(r"E:\Downloads\", r"e:\downloads")` (`modals.rs:2295`), which depends on `if cfg!(windows)` lowercasing (`modals.rs:1931`) and fails on Linux. Also tests `format_folder_entry_label` with Windows backslash paths (`modals.rs:2297-2300`).

2. **Broken `.deb` and `AppImage` heredocs in `.github/workflows/release.yml`:**
   - `.github/workflows/release.yml:290-301`: `cat > "$deb_root/DEBIAN/control" <<EOF` uses `<<EOF` (not `<<-EOF` with tabs), so every line in `DEBIAN/control` has 10 leading spaces (e.g., `          Package: posthaze`). `dpkg-deb --build` (line 303) rejects indented field names.
   - `.github/workflows/release.yml:320-325`: `cat > "$appdir/AppRun" <<'EOF'` also has 10 leading spaces before `#!/usr/bin/env bash`, which prevents the kernel from recognizing the `#!` shebang at byte 0.
   - `.github/workflows/release.yml:194-205` & `351-359`: `release-windows` and `release-linux` run in parallel and both invoke `softprops/action-gh-release@v2` on `v*` tags. `release-linux` lacks `body_path`, `prerelease`, and `generate_release_notes`, creating a race condition if `release-linux` finishes before `release-windows`.

---

### P1 — Functional & Desktop Integration Bugs / Gaps

1. **Close-to-Tray, Toggle-Show-Hide, and `--minimized` on Linux:**
   - `crates/posthaze-ui/src/platform_hooks.rs:127-139` (`hide_window_to_tray`): Falls back to `window.minimize_window()` on Linux, which minimizes to the taskbar/dock rather than hiding to the tray.
   - `crates/posthaze-ui/src/platform_hooks.rs:163-169` (`is_window_visible`): Hardcoded to return `true` on Linux.
   - `crates/posthaze-ui/src/platform_hooks.rs:144-160` (`show_window_from_tray`): Only calls `window.activate_window()`, which may not un-minimize or map a `show: false` (`--minimized` at `crates/posthaze-ui/src/main.rs:138`) window across X11/Wayland compositors.

2. **`open_folder_in_shell` D-Bus URI escaping and silent fallback failure:**
   - `crates/posthaze-ui/src/platform_hooks.rs:428-449`: Constructs `format!("file://{}", abs.display())` without percent-encoding spaces, `#`, `?`, or `,`. Because `dbus-send` parses `array:string:...` by splitting on commas, filenames containing `,` break the D-Bus argument, and unencoded `#`/`?`/spaces produce invalid `file://` URIs.
   - `dbus-send` is invoked without `--print-reply` (`platform_hooks.rs:430-444`), so `dbus-send` exits `0` immediately even when `org.freedesktop.FileManager1` is unavailable or returns an error. Consequently, the `xdg-open` fallback (`platform_hooks.rs:448-449`) is bypassed whenever the `dbus-send` binary exists.

3. **AppImage ephemeral mount paths break Native Messaging & Autostart:**
   - Inside an AppImage, `std::env::current_exe()` resolves to `/tmp/.mount_.../usr/bin/...`. Both `resolve_cli_executable()` (`crates/posthaze-ui/src/browser_integration.rs:116-135`) and `sync_autostart(true)` (`crates/posthaze-ui/src/platform_hooks.rs:296-305`) persist that temporary mount path, which becomes invalid as soon as the AppImage exits.
   - Unlike the `.tar.gz` and `.deb` packages (`.github/workflows/release.yml:269, 288`), the `AppImage` staging step (`.github/workflows/release.yml:306-331`) omits `extensions/`.

4. **Snap/Flatpak Chromium profiles & `.deb` runtime dependencies:**
   - `crates/posthaze-ui/src/browser_integration.rs:48-73` and `extensions/chrome/install-native-host.sh:45-50` only target `$XDG_CONFIG_HOME` / `~/.config/{google-chrome,chromium,microsoft-edge,BraveSoftware/Brave-Browser}/NativeMessagingHosts`. Sandboxed browsers (such as Ubuntu's default Chromium Snap or Flatpak Chrome/Chromium) use separate config roots (`~/snap/chromium/...`, `~/.var/app/...`) and will not discover the host manifest.
   - `.deb` `Depends` (`.github/workflows/release.yml:297`) lists `libc6, libdbus-1-3, libxkbcommon0, libwayland-client0, libvulkan1`, omitting `xdg-utils` (required by `xdg-open` in `platform_hooks.rs:82`) and X11 libraries (`libxcb1`, `libxkbcommon-x11-0`) if running on X11/XWayland.

5. **Cross-compilation `build.rs` host vs. target check:**
   - `crates/posthaze-ui/build.rs:11` uses `#[cfg(target_os = "windows")]` (which evaluates the **host** OS in a build script) rather than `CARGO_CFG_TARGET_OS`. This works on native Linux CI (`ubuntu-latest`) but would fail if cross-compiling from Windows to Linux because `tauri-winres` is only in `[target.'cfg(windows)'.build-dependencies]` (`crates/posthaze-ui/Cargo.toml:63-64`).

---

### P2 — UX Polish & Minor Platform Gaps

1. **Windows-specific UI copy and defaults visible on Linux:**
   - `crates/posthaze-ui/src/settings_modal.rs:362`: Completion command placeholder is `"C:\\Path\\To\\Program.exe"`.
   - `crates/posthaze-ui/src/settings_modal.rs:750-762, 2765-2772`: `ApplyDefenderPreset` ("Use Windows Defender" button and `C:\Program Files\Windows Defender\MpCmdRun.exe` preset) is rendered unconditionally on Linux.
   - `crates/posthaze-ui/src/settings_modal.rs:1435-1436`: Autostart toggle reads `"Launch at Windows Sign-In"` / `"Start Posthaze minimized in the System Tray when you sign in to Windows."`.
   - `crates/posthaze-ui/src/settings_modal.rs:2269`: Proxy toggle reads `"Use OS / Windows proxy settings"`.
   - `crates/posthaze-ui/src/settings_modal.rs:2898`: Logs button tooltip reads `"Open the diagnostic logs directory in Windows Explorer"`.
   - `crates/posthaze-ui/src/settings_modal.rs:3077`: About text reads `"Multi-connection HTTP/HTTPS download manager for Windows."`.
   - `crates/posthaze-cli/src/main.rs:19`: `--db` CLI help text says `(defaults to %LOCALAPPDATA%\posthaze\state.db)`.

2. **Linux tray theme detection:**
   - `crates/posthaze-ui/src/platform_hooks.rs:57-73` (`system_uses_light_theme`) only queries `gsettings get org.gnome.desktop.interface color-scheme` and returns `true` for `'default'`, which is often wrong on GNOME (dark top bar with default light scheme) and unsupported on KDE/XFCE/Sway.

3. **Linux notification thread-per-toast and body clicks:**
   - `crates/posthaze-ui/src/notifications.rs:671-683` spawns a blocking OS thread calling `handle.wait_for_action(...)` for every notification with buttons and only handles explicit action keys (`open_file`, `show_folder`, `retry`, `open_updates`), not notification body clicks.

4. **Intentional non-Windows no-ops:**
   - Outbound OS file drag-and-drop (`crates/posthaze-ui/src/drag_drop.rs:33-46`), `set_keep_system_awake` (`crates/posthaze-ui/src/platform_hooks.rs:516-521`), and `sync_taskbar_progress` (`crates/posthaze-ui/src/platform_hooks.rs:524-529`) are no-ops on Linux.

---

## Component-by-Component Assessment

| Area | Status | Notes & Primary Sources |
|---|---|---|
| **Build & Dependencies** | Good (uncompiled locally on Linux) | `chronophoto-ui` disables default `mica` feature on non-Windows (`crates/posthaze-ui/Cargo.toml:10, 24-25`); `ksni`, `libc`, `notify-rust` gated under `[target.'cfg(target_os = "linux")'.dependencies]` (`crates/posthaze-ui/Cargo.toml:58-61`); `libc` and `trash` gated under `[target.'cfg(unix)'.dependencies]` (`crates/posthaze-engine/Cargo.toml:33-35`). `ci.yml:82-92` installs GPUI/X11/Wayland/Vulkan/D-Bus dev libs. |
| **Engine (`posthaze-engine`)** | Ready | `disk.rs:181-228` uses `libc::statvfs` + `trash::delete` with `remove_file` fallback; `model.rs:1039-1053, 1240-1251` supports `POSTHAZE_DATA_DIR`, `XDG_DATA_HOME`, `XDG_DOWNLOAD_DIR`, and `HOME`; `timestamps.rs:46-49` and `lib.rs:1028-1031` handle Unix file attributes and case-sensitive paths. |
| **CLI & Native Host (`posthaze-cli`)** | Ready (minor help text) | `native_host.rs:177-205, 334-363, 398-402` implements Unix domain socket forwarding (`$XDG_RUNTIME_DIR/posthaze-browser-bridge.sock` or `/tmp/posthaze-browser-bridge-$USER.sock`) and `process_group(0)` detached UI launch. |
| **IPC & Single-Instance (`posthaze-ui`)** | Ready | `ipc.rs:120-167, 263-297` binds a `0o600` Unix domain socket, checks for live instance before unlinking stale socket, and handles `ping`/`show`/`enqueue`. |
| **UI & Desktop Integration** | Needs Fixes | Tray (`tray.rs:168-295`), notifications (`notifications.rs:545-685`), timestamps (`view_model.rs:576-595`), and autostart (`platform_hooks.rs:286-311`) are implemented, but tray hide/show, `open_folder_in_shell` D-Bus URI/fallback, and Windows copy in `settings_modal.rs` need fixes. |
| **Browser Extension & Native Host** | Mostly Ready | `extensions/chrome/install-native-host.sh` and `browser_integration.rs:48-73, 200-228` support Chrome, Chromium, Edge, and Brave under XDG config dirs; misses Snap/Flatpak paths and breaks under AppImage ephemeral mounts. |
| **CI, Packaging & Release** | Broken (`release.yml`) / Failing tests (`ci.yml`) | `ci.yml:69-103` adds `check-linux` job, which will fail on 4 `posthaze-ui` tests; `release.yml:290-325` has indented heredocs breaking `DEBIAN/control` and `AppRun`, plus a parallel release upload race. |
