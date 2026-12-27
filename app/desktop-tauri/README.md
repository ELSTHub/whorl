# Whorl unified executable (Tauri v2 desktop + embedded backend/CLI)

`app/desktop-tauri` builds the single `Whorl` executable (Windows: `Whorl.exe`).
It contains the Tauri v2 desktop host, the embedded React frontend and the Rust
backend/CLI (`whorl-cli` + `whorl-server`), so there is **no separate `whorl`
sidecar binary**.

The project is an independent Cargo project outside the `app/core-rs` workspace
(the backend workspace still builds a standalone `whorl` binary for headless /
CI use, which also accepts the `CLI` marker).

## Modes

| Invocation | Mode | Behaviour |
|---|---|---|
| `Whorl` (no arguments) | **Desktop (default)** | Opens the native window, tray and updater. The shell re-launches *its own image* with `CLI` as child process: `Whorl.exe CLI serve --ipc \\.\pipe\whorl-<hash>` (Unix: `Whorl CLI serve --ipc /tmp/whorl-<uid>/<hash>.sock`). |
| `Whorl CLI <command> [args...]` (marker case-insensitive) | **CLI** | Runs the backend CLI in-process and exits with its exit code. Examples: `Whorl CLI --help`, `Whorl CLI version`, `Whorl CLI list --json`, `Whorl CLI create --name demo`, `Whorl CLI serve --port 52800`, `Whorl CLI kernel install 159.0.8154.34`. |
| `Whorl __miniblink-host --config <json>` | internal CLI | Hidden launcher subcommand, routed to CLI without the `CLI` marker. |

Anything other than `CLI` in `argv[1]` (or the hidden internal subcommands) is
treated as a desktop launch.

On Windows the image uses the console subsystem so CLI output behaves natively
in cmd/PowerShell (the shell waits, pipes receive stdout/stderr, exit codes
propagate). Desktop mode releases its console immediately via `FreeConsole`, so
no console window remains while the GUI runs.

## Modules

| Module | Capability |
|---|---|
| `src/main.rs` | Thin entry: collects argv and calls `whorl_desktop_lib::run_unified`. |
| `src/lib.rs` | Mode dispatch (`wants_cli` → `whorl_cli::run_main_blocking`, otherwise `run()`), desktop startup, single instance lock, close-to-tray policy, exit policy, updater plugin. |
| `src/sidecar.rs` | Starts the embedded backend by re-launching the current executable in CLI mode, checks `/health` over IPC, fetches the API key through `Whorl CLI apikey --json`, redacts logs, and manages restart and shutdown. |
| `src/backend_proxy.rs` | Forwards the webview HTTP requests over a Windows named pipe or Unix domain socket. |
| `src/tray.rs` | Native tray icon and menu: show main window, new control window, minimize to tray, restart core service, quit. Left click restores the main window. |
| `src/config.rs` | Persists shell UI preferences (`minimizeToTray`, `stopBackendOnExit`, `autoUpdate`) in `<app_config_dir>/shell-config.json`. Existing `port` values are retained for config compatibility. |
| `src/commands.rs` | Thin IPC commands aligned with `app/ui/src/lib/host.ts`: `ui_config`, `set_ui_config`, `backend_info`, `backend_restart`, `open_data_dir`, `host_versions`, `open_aux_window`, `check_update`, `install_update`, plus frameless title-bar commands `window_minimize`, `window_toggle_maximize`, `window_is_maximized`, `window_close`, `window_start_dragging`. |
| `tests/unified_cli.rs` | End-to-end checks of the built `Whorl` image in CLI mode: version/help/exit codes, `apikey`/`create`/`list`, `CLI serve` loopback HTTP, hidden MiniBlink routing. |

## Layout

```text
app/desktop-tauri/
  README.md
  scripts/gen-icons.mjs            # regenerates src-tauri/icons (pure Node)
  src-tauri/
    Cargo.toml                     # independent crate, AGPL-3.0-only, MSRV 1.88; depends on whorl-cli
    build.rs                       # tauri-build metadata (icons, app manifest, ACL)
    tauri.conf.json                # default config: mainBinaryName=Whorl, no externalBin
    tauri.bundle.conf.json         # packaging overlay: updater pubkey/endpoints (+ createUpdaterArtifacts)
    capabilities/default.json      # core IPC permissions for main and aux-* windows
    icons/                         # 32x32, 128x128, 128x128@2x, icon.png/ico/icns
    src/
    tests/unified_cli.rs
```

## Building

The frontend must be built first: `tauri::generate_context!()` embeds
`app/ui/dist` at compile time.

```sh
npm --prefix app/ui ci && npm --prefix app/ui run build
# Production image: embeds the frontend, ignores devUrl, enables the custom protocol.
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --release --locked --features tauri/custom-protocol
# Output: app/desktop-tauri/src-tauri/target/release/Whorl.exe  (macOS/Linux: Whorl)
```

`cargo build` without `--features tauri/custom-protocol` produces a debug/dev
build that uses Tauri's dev behaviour (`devUrl` when present); `tauri dev` and
`tauri build` add the `custom-protocol` feature automatically. `tauri build`
renames the Cargo output to the `mainBinaryName` (`Whorl`).

## Local development (Vite HMR)

1. Install the dev dependencies once: `npm --prefix app/desktop-tauri install` and `npm --prefix app/ui ci`.
2. Start Vite + desktop shell: `npm run dev --prefix app/desktop-tauri` (equivalent to `npm --prefix app/desktop-tauri run tauri -- dev`).

No backend binary has to be built or copied first — the unified executable
already contains it and spawns itself in CLI mode.

`tauri.conf.json` sets `build.devUrl` to `http://localhost:5173` and `beforeDevCommand`
to `npm run dev` with `cwd: "../../ui"`, so edits in `app/ui/src` hot-reload in the desktop
window. Debug builds (`cfg!(dev)`) also add `http://localhost:5173` and
`http://127.0.0.1:5173` to the backend's `WHORL_ALLOW_ORIGINS` for Vite
cross-origin calls; production builds (`custom-protocol`) ignore `devUrl` and
keep only Tauri protocol origins.

## Desktop transport and data directory

The backend child receives `WHORL_ALLOW_ORIGINS=tauri://localhost,http://tauri.localhost,https://tauri.localhost`,
which matches the webview origins Tauri uses on Windows, macOS, and Linux.

The desktop API uses a private named pipe on Windows and a private Unix domain
socket on Linux and macOS. The webview uses `http://whorl-api.localhost` on
Windows and `whorl-api://localhost` elsewhere. Tauri handles these addresses in
the app and sends the requests over the local stream. To give external Local API
clients access to the same desktop backend, launch the shell with
`WHORL_DESKTOP_HTTP_ADDR=127.0.0.1:52800`; the child is then started as
`Whorl CLI serve --ipc <endpoint> --ipc-http-addr 127.0.0.1:52800`. The listener
accepts only loopback addresses and uses the same Bearer API key and runtime
state. For headless use without the desktop, run `Whorl CLI serve --port 52800`
directly (or the standalone `whorl` binary).

Data directory precedence: `WHORL_HOME` > `<exe_dir>/whorl.portable` → `<exe_dir>/data`
> dev repo `data/` > OS standard (`%LOCALAPPDATA%\Whorl`, macOS Application
Support, `$XDG_DATA_HOME/whorl`). `WHORL_BIN` is a legacy variable only; the
unified executable never spawns an external backend.

Profile bundle import still accepts up to 512 MiB, plus the multipart envelope.
The desktop buffers one bundle transfer at a time at the webview boundary. The
standalone HTTP API supports streaming when a caller needs to avoid this buffer.

The shell never attaches the backend child to a kill-on-close Job Object and kills
only the PID it spawned. Browser windows started by the backend survive a shell
exit. `shell-config.json` field `stopBackendOnExit` decides whether a real quit
stops the tracked child.

## Gates

`tauri.conf.json` sets `frontendDist` to `../../ui/dist`. `tauri::generate_context!()`
panics at compile time if `app/ui/dist` does not exist (an empty directory is
enough; `index.html` is not checked). Build the UI first (`npm --prefix app/ui run build`)
or create `app/ui/dist` temporarily before running `clippy` / `test`.

```sh
cd app/desktop-tauri/src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets --features tauri/custom-protocol -- -D warnings
cargo test --features tauri/custom-protocol
node ../../../scripts/check-repo-hygiene.mjs
```

`cargo test` also runs the `unified_cli` integration suite, which executes the
built `Whorl` image in CLI mode against a temporary `WHORL_HOME`.

## Frameless window close policy

All windows are created with `.decorations(false)` and share the `BACKGROUND`
color `#F8F9FF` (`Color(248, 249, 255, 255)`). Custom title bars can call either
the built-in `core:window:*` IPC permissions in `capabilities/default.json` or the
`window_*` commands above. `window_close` calls `WebviewWindow::close()`, which
emits `WindowEvent::CloseRequested` and therefore still honors
`handle_close_request` (`minimize_to_tray` hides `main`, otherwise it quits).

## Packaging

`tauri.conf.json` and `tauri.bundle.conf.json` no longer declare
`bundle.externalBin`: the single `Whorl` executable is the whole application.
The release workflow `.github/workflows/release.yml` builds it once per target
with `--features tauri/custom-protocol` and reuses the same image for:

- the CLI slim package (`Whorl_<ver>_<time>_cli_<platform>`): single `Whorl(.exe)` + `LICENSE` + `README.md`;
- the desktop installers (Windows NSIS `.exe`, Linux AppImage / `.deb`), produced by `tauri build` with `tauri.bundle.conf.json` (macOS `.dmg` / `.app.tar.gz` package builds were removed; the release pipeline only targets Windows and Linux);
- the Windows portable zip (`Whorl_<ver>_<time>_desktop_windows-x64.zip`): single `Whorl.exe` + `LICENSE` + `README.md`.

A local packaging run mirrors CI:

```sh
npm --prefix app/ui ci && npm --prefix app/ui run build
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --release --locked --features tauri/custom-protocol
```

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
  embedded backend child (`Whorl CLI serve`) explicitly before calling `install`
  on every platform. Non-Windows platforms call `app.restart()` after installation
  completes.

OS-level Windows Authenticode and Apple code signing / notarization are separate
from Updater signatures and remain deferred unless `WINDOWS_CERTIFICATE` /
`APPLE_*` secrets are configured.
