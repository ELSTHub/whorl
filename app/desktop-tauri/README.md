# Whorl desktop shell (Tauri v2)

`app/desktop-tauri` is the thin native desktop shell for Whorl. It is an
independent Cargo project and is not a member of the `app/core-rs` workspace,
so the headless CLI never depends on WebView or GTK.

The shell handles local transport, lifecycle and native window integration.

| Module | Capability |
|---|---|
| `src/sidecar.rs` | Resolves the `whorl` binary, spawns `whorl serve --ipc <endpoint>`, checks `/health` over IPC, and manages restart and shutdown. |
| `src/backend_proxy.rs` | Forwards the webview HTTP requests over a Windows named pipe or Unix domain socket. |
| `src/tray.rs` | Native tray icon and menu: show main window, new control window, minimize to tray, restart core service, quit. Left click restores the main window. |
| `src/config.rs` | Persists shell UI preferences (`minimizeToTray`, `stopBackendOnExit`, `autoUpdate`) in `<app_config_dir>/shell-config.json`. Existing `port` values are retained for config compatibility. |
| `src/commands.rs` | Thin IPC commands aligned with `app/ui/src/lib/host.ts`: `ui_config`, `set_ui_config`, `backend_info`, `backend_restart`, `open_data_dir`, `host_versions`, `open_aux_window`, `check_update`, `install_update`, plus frameless title-bar commands `window_minimize`, `window_toggle_maximize`, `window_is_maximized`, `window_close`, `window_start_dragging`. |
| `src/lib.rs` | Main window, single instance lock, close-to-tray policy, exit policy, updater plugin. |

## Layout

```text
app/desktop-tauri/
  README.md
  scripts/gen-icons.mjs            # regenerates src-tauri/icons (pure Node)
  src-tauri/
    Cargo.toml                     # independent crate, AGPL-3.0-only, MSRV 1.88
    build.rs                       # exports WHORL_TARGET_TRIPLE
    tauri.conf.json                # default config (no externalBin; updater pubkey/endpoints empty)
    tauri.bundle.conf.json         # packaging overlay with externalBin + updater pubkey/endpoints
    capabilities/default.json      # core IPC permissions for main and aux-* windows
    icons/                         # 32x32, 128x128, 128x128@2x, icon.png/ico/icns
    src/
```

## Local development

Standard `tauri dev` with Vite HMR in the desktop WebView:

1. Build the backend CLI once (the shell reuses it): `cargo build --manifest-path app/core-rs/Cargo.toml --bin whorl`.
2. Install the shell dev dependencies once: `npm --prefix app/desktop-tauri install`.
3. Start Vite + desktop shell: `npm run dev --prefix app/desktop-tauri` (equivalent to `npm --prefix app/desktop-tauri run tauri -- dev`).

`tauri.conf.json` sets `build.devUrl` to `http://localhost:5173` and `beforeDevCommand`
to `npm run dev` with `cwd: "../../ui"`, so edits in `app/ui/src` hot-reload in the desktop
window. Debug builds (`cfg!(dev)`) also add `http://localhost:5173` and
`http://127.0.0.1:5173` to the sidecar's `WHORL_ALLOW_ORIGINS` for Vite cross-origin
calls; `tauri build` enables `custom-protocol`, so production builds ignore `devUrl`
and keep only Tauri protocol origins.

Plain `cargo run` (debug, `custom-protocol` off) also honors `devUrl` when Vite is
already running on port 5173; otherwise start Vite via `npm run dev` or use
`tauri dev`, which starts and supervises both.

Point at a custom binary with `WHORL_BIN=/path/to/whorl`.

Binary resolution order, first existing file that is not the shell executable itself wins:

1. `WHORL_BIN`
2. `<exe_dir>/whorl(.exe)`
3. `<exe_dir>/whorl-<target-triple>(.exe)`
4. `<exe_dir>/binaries/whorl-<target-triple>(.exe)`
5. `<repo>/app/core-rs/target/release/whorl(.exe)`
6. `<repo>/app/core-rs/target/debug/whorl(.exe)`

The shell executable is never accepted as its own sidecar. Candidates are compared by
canonical path, so on a case-insensitive volume (Windows, default macOS) a shell named
`Whorl.exe` is not mistaken for the `<exe_dir>/whorl.exe` candidate: spawning it would
start a second shell instance, which the single-instance lock ends with exit code 0
before any backend is listening. A `WHORL_BIN` that names the shell executable is
ignored with a warning.

The sidecar receives `WHORL_ALLOW_ORIGINS=tauri://localhost,http://tauri.localhost,https://tauri.localhost`,
which matches the webview origins Tauri uses on Windows, macOS, and Linux.

The desktop API uses a private named pipe on Windows and a private Unix domain
socket on Linux and macOS. The webview uses `http://whorl-api.localhost` on
Windows and `whorl-api://localhost` elsewhere. Tauri handles these addresses in
the app and sends the requests over the local stream. To give external Local API
clients access to the same desktop backend, launch the shell with
`WHORL_DESKTOP_HTTP_ADDR=127.0.0.1:52800`. The listener accepts only loopback
addresses and uses the same Bearer API key and runtime state. For headless use
without the desktop, launch `whorl serve --port 52800` directly. Chrome's
extension control channel has its own listener.

Profile bundle import still accepts up to 512 MiB, plus the multipart envelope.
The desktop buffers one bundle transfer at a time at the webview boundary. The
standalone HTTP API supports streaming when a caller needs to avoid this buffer.

The shell never attaches the sidecar to a kill-on-close Job Object and kills
only the PID it spawned. Browser windows started by the backend survive a shell
exit. `shell-config.json` field `stopBackendOnExit` decides whether a real quit
stops the tracked sidecar.

## Gates

`tauri.conf.json` sets `frontendDist` to `../../ui/dist`. `tauri::generate_context!()`
panics at compile time if `app/ui/dist` does not exist (an empty directory is
enough; `index.html` is not checked). Build the UI first (`vite build` in `app/ui`)
or create `app/ui/dist` temporarily before running `clippy` / `test`.

```sh
cd app/desktop-tauri/src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
node ../../../scripts/check-repo-hygiene.mjs
```

## Frameless window close policy

All windows are created with `.decorations(false)` and share the `BACKGROUND`
color `#F8F9FF` (`Color(248, 249, 255, 255)`). Custom title bars can call either
the built-in `core:window:*` IPC permissions in `capabilities/default.json` or the
`window_*` commands above. `window_close` calls `WebviewWindow::close()`, which
emits `WindowEvent::CloseRequested` and therefore still honors
`handle_close_request` (`minimize_to_tray` hides `main`, otherwise it quits).

## Sidecar packaging

`tauri.conf.json` intentionally omits `bundle.externalBin`. A clean clone
compiles and tests without any prebuilt `binaries/whorl-<target-triple>` file.

For a release build, place the triple-named binary next to the config and use
the overlay:

```sh
mkdir -p app/desktop-tauri/src-tauri/binaries
cp target/release/whorl app/desktop-tauri/src-tauri/binaries/whorl-<target-triple>
cargo tauri build --config app/desktop-tauri/src-tauri/tauri.bundle.conf.json
```

`binaries/` is git-ignored.

## Automatic updates (Tauri Updater)

The Tauri Updater minisign key pair is configured:

- `tauri.bundle.conf.json` sets `plugins.updater.pubkey` and
  `plugins.updater.endpoints`
  (`https://github.com/ELSTHub/whorl/releases/latest/download/latest.json`).
  Packaging with `--config app/desktop-tauri/src-tauri/tauri.bundle.conf.json`
  produces a shell that checks that endpoint and verifies update signatures.
- GitHub Repository Variable `WHORL_UPDATER_PUBKEY` holds the same public key.
- GitHub Secrets `TAURI_SIGNING_PRIVATE_KEY` and
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` hold the signing key. On tag builds,
  `.github/workflows/release.yml` sets `createUpdaterArtifacts: true` when
  `TAURI_SIGNING_PRIVATE_KEY` is present, collects `.sig` files, and publishes a
  signed `latest.json`.
- `tauri.conf.json` intentionally keeps `pubkey` and `endpoints` empty for plain
  `cargo run` / `cargo test`. Packaging via CI merges `tauri.bundle.conf.json` and
  `tauri.ci.conf.json` so release installers always carry the pubkey and endpoint.
  When an active config has an empty pubkey or empty endpoints (or the updater plugin
  cannot initialize), `check_update` returns
  `{ "available": false, "reason": "updater_not_configured" }`.

### Version numbers and dev mode

- Version source is the release tag: `.github/workflows/release.yml` strips the
  leading `v` from `v0.0.1-YYYYMMDD.<sha>` and writes it to `tauri.ci.conf.json`
  `version`. `host_versions` reads `app.package_info().version` (which Tauri derives
  from `tauri.conf` `version`, falling back to `CARGO_PKG_VERSION`), so the titlebar
  badge (`v0.0.1-YYYYMMDD.<sha>`) and the updater's `current_version` match the tag
  without hardcoded `0.1.0` values.
- In development builds (`tauri::is_dev()`, i.e. `tauri dev` / `cargo run` without
  `custom-protocol`), `host_versions.dev` is `true`. The titlebar and Settings page
  show `开发模式` instead of a version number, `check_update` and `install_update`
  return `reason: "dev_mode"`, and launch-time auto-update never runs.

### Auto-update behavior

- Manual update: in a release build, **设置 → 内核与更新 → 检查更新** queries
  `latest.json` and, when a newer tag exists, shows **下载并更新至 v...** backed by
  the `install_update` command. Progress is emitted on the Tauri event
  `whorl://update-progress` (`downloading` with `downloaded`/`total`, `installing`,
  `error` with `message`) and surfaced as in-app toasts by `UpdateProgressBridge`.
- Automatic update: **自动更新桌面客户端** toggles `autoUpdate` in
  `shell-config.json` (persisted immediately via `set_ui_config`, independent of
  the backend's `保存设置` button). When enabled, a release build checks
  `latest.json` 5 seconds after startup; if a newer signed tag is found, it
  downloads, verifies the minisign signature, installs and relaunches.
- Restart safety: Windows NSIS `Update::install` exits the process directly via
  `std::process::exit(0)` after launching the installer, bypassing Tauri's
  `RunEvent::Exit` handler. `download_and_install_inner` therefore stops the
  sidecar (`whorl serve`) explicitly before calling `install` on every platform so
  the running `whorl.exe` never blocks overwriting the installation directory.
  Non-Windows platforms call `app.restart()` after installation completes.

OS-level Windows Authenticode and Apple code signing / notarization are separate
from Updater signatures and remain deferred unless `WINDOWS_CERTIFICATE` /
`APPLE_*` secrets are configured.
