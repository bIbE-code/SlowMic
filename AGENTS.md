# SlowMic — Codebase Structure & Architecture

Architectural reference for **SlowMic** (forked from `Fix3dll/QuicMic`, `GPL-3.0-or-later`). Supported platforms: **Windows and macOS** only. Update this document whenever modules, public APIs, Tauri IPC contracts, configuration schemas, or data flows change.

---

## 1. Repository & Workspace Layout

Mixed Cargo workspace (`Cargo.toml` defines `members = [".", "src-tauri"]`, `default-members = ["."]`, `publish = false`):

```text
SlowMic/
├── Cargo.toml                  # Root library crate `slowmic` (v0.1.0, `[features] slow = []`)
├── src/
│   ├── lib.rs                  # Exposes `pub mod core` only; keeps internal modules crate-private
│   ├── tls.rs                  # In-memory ECDSA P-256 self-signed cert + ring SHA-256 fingerprint
│   ├── update_check.rs         # Bounded GitHub `releases/latest` redirect check (`ring` + `tokio-rustls`)
│   ├── audio/
│   │   ├── mod.rs              # Re-exports + `MAX_SAMPLE_RATE` (192 kHz), `MAX_SAMPLES_PER_PACKET` (480)
│   │   ├── ring_buffer.rs      # Lock-free SPSC `RingBuffer` (`UnsafeCell<i16>`, Acquire/Release)
│   │   ├── processor.rs        # LE i16 PCM decode into ring + lock-free `(peak, rms)` calculation
│   │   └── output.rs           # `cpal` device lookup, Catmull-Rom cubic resampler, recovery, supervisor
│   ├── core/
│   │   ├── mod.rs              # Public `slowmic::core` API re-exports + `list_output_devices`
│   │   ├── runtime.rs          # `CoreConfig`, `CoreRuntime`, `CoreHandle`, bounded shutdown
│   │   ├── events.rs           # `BuildInfo`, `AppEdition`, `AppCapabilities`, `CoreSnapshot`, `CoreEvent`
│   │   ├── config.rs           # Persistent YAML v1 (`ConfigStore`), Windows portable `user/` resolution
│   │   ├── i18n.rs             # Embedded `locales/` catalog (`I18nCatalog`, `Localizer`)
│   │   ├── log_buffer.rs       # Bounded `CoreLogBuffer` + `tracing_subscriber::Layer`
│   │   └── network.rs          # LAN IP detection, RFC 2544 fake-ip / virtual-adapter filtering, IPv6
│   └── server/
│       ├── mod.rs              # Axum router, 503 shutdown / same-origin / `no-store` middleware, HTTPS
│       ├── state.rs            # `StreamState`, `AppState`, `PairingThrottle`, CAS `ConnectionGuard`
│       ├── api.rs              # REST handlers (`/api/{info,pair,renew,settings,stats,client-state}`, `/ca`)
│       ├── websocket.rs        # WebSocket fallback (`/ws`, 964B frame limit, pinned 5s/15s Ping/Pong)
│       ├── webtransport.rs     # QUIC WebTransport endpoint + 64-packet reorder-tolerant `LossTracker`
│       └── assets.rs           # Hybrid static server (`<exe_dir>/web/` → `./web/` → embedded `web/`)
├── src-tauri/                  # Workspace desktop shell crate `slowmic-desktop` (Tauri v2, `slow` feature)
│   ├── Cargo.toml
│   ├── tauri.conf.json         # `SlowMic Lite`, `0.1.0`, `com.slowmic.lite`, `420x540` frameless opaque black
│   ├── capabilities/default.json
│   ├── icons/                  # Active Tauri bundle (`icon.*`, PNGs) & theme tray icons (`tray-{dark,light,macos}.png`)
│   └── src/
│       ├── main.rs             # Single-process Tauri entry, `ActivationPolicy::Accessory`, theme sync, `RunEvent` exit
│       ├── core_bridge.rs      # `CoreController`, `CoreSlot`, `ExitTransition` (`exit_phase`), `ShellEventSink`, QR SVG
│       ├── commands.rs         # 16 `#[tauri::command]` handlers
│       ├── appearance.rs       # Opaque square `#000000` window (`DwmSetWindowAttribute` on Win) & macOS `SlowMicPanel` (`NSPanel`)
│       └── tray.rs             # `TrayController` (`slowmic-tray`), theme-aware tray icons, Option A & localized labels
├── desktop-ui/                 # Desktop shell frontend (`index.html`, `style.css`, `app.js`; strict CSP)
├── web/                        # Mobile/desktop browser client (`index.html`, `style.css`, `app.js`, `worklet.js`, `slowmic-logo.svg`)
├── custom_web/                 # Optional custom web UI themes & authoring guidelines (`README.md`, `AGENTS.md`)
├── locales/{en,ko}/*.json      # Domain-split translations (`app`, `audio`, `common`, `connection`, `errors`, `network`, `notifications`, `settings`)
├── assets/icons/               # Source icons (`slowmic.ico`, `slowmic_lite.ico`, `slowmic*_icon.png`, `slowmic_just.svg`)
├── .github/workflows/          # `ci.yml` + `release.yml` (4-target macOS DMG & Windows EXE/portable ZIP)
├── about.{toml,hbs}            # `cargo-about` third-party license template & config
└── scripts/                    # `verify.sh` (fmt/test/check/clippy/desktop/ring-only/JS), `test-web.mjs`
```

---

## 2. Audio Pipeline & Real-Time Data Flow

```mermaid
flowchart TD
    subgraph CLIENT["Client (mobile / desktop browser)"]
        MIC["Microphone<br/>mono, native rate (~48 kHz)"] --> WORKLET["AudioWorklet (worklet.js)<br/>noise gate · gain · Int16 frames"]
        WORKLET --> WRITER["Network writer (app.js)<br/>4B seq + PCM (max 480 samples)"]
    end

    subgraph LAN["Local network (LAN)"]
        WT["WebTransport<br/>UDP / QUIC datagrams · primary"]
        WS["WebSocket<br/>TCP · fallback"]
    end

    WRITER --> WT
    WRITER -.-> WS

    subgraph SERVER["Server (Windows / macOS)"]
        WTC["wtransport session"] --> DECODE
        WSC["axum WebSocket"] --> DECODE
        DECODE["Decode LE i16 + peak/RMS<br/>(audio::decode_into_ring_with_level)"] --> RING["Lock-free SPSC RingBuffer<br/>600 ms at 192 kHz (~230 KB)"]
        RING --> CPAL["cpal output thread<br/>latency recovery (50–500 ms)"]
        CPAL --> RESAMPLE["Catmull-Rom cubic resampler"]
        RESAMPLE --> DUP["Channel duplication<br/>mono → all channels"]
    end

    WT --> WTC
    WS -.-> WSC
    DUP --> DEVICE["Virtual audio device / speakers"]
```

- **Wire Packet Format:** `4`-byte little-endian `u32` sequence number + up to `480` little-endian `i16` PCM samples (`964` bytes max, `MAX_SAMPLES_PER_PACKET`).
- **Ring Buffer (`src/audio/ring_buffer.rs`):** Single-producer (network task under CAS `ConnectionGuard`), single-consumer (`"audio-output"` thread). Uses `UnsafeCell<i16>`, batch `ptr::copy_nonoverlapping`, and `Acquire`/`Release` head/tail atomics. Capacity is sized for `RING_CAPACITY_MS` (`600 ms`) at `MAX_SAMPLE_RATE` (`192 kHz`).
- **Output Resampler & Supervisor (`src/audio/output.rs`):**
  - Dynamic source rate via `Arc<AtomicU32>`; Catmull-Rom 4-point cubic interpolation (2-sample group delay) with `RESAMPLE_CHUNK` (`64`) batch draining and mono-to-all-channel duplication.
  - **Latency Recovery:** Always armed in `50..=500 ms` (`LATENCY_THRESHOLD_{MIN,MAX}_MS`, default `150 ms`; legacy `0` maps to `500 ms`). Exceeding the rate-scaled limit trims oldest samples down to `PREBUFFER_MS` (`~30 ms`) with a 3s cooldown.
  - **Device Supervision (`spawn_output_supervisor`):** Owns the `!Send` `cpal::Stream` on its thread (defaulting to `"CABLE Input"` on Windows / `"BlackHole"` on macOS); enters standby (`device_ok = false`, polling every 1s) instead of failing startup if no initial matching output device is present so the server still launches and Settings can choose another output device, supports live hot-swapping via `SwitchDevice(Option<String>)` with stream-generation gating against stale `DeviceError` callbacks, and rebuilds on stream error while toggling `StreamState.device_ok` and notifying Core. `OutputSupervisorHandle::shutdown()` joins synchronously.

---

## 3. Core Boundary (`src/lib.rs` → `pub mod core`)

`CoreRuntime` and `CoreHandle` encapsulate lifecycle, networking, audio supervision, config, i18n, and logs independently of any UI:

- **`runtime.rs`:** Pre-validates PIN (`6` digits) and bind IP, initializes audio output, generates in-memory TLS identity, pre-binds HTTPS `TcpListener`, and waits on `https_ready_tx` / `wt_ready_tx` before entering `CoreLifecycle::Running`. `CoreHandle::set_output_device` hot-swaps the audio output device without restarting Core. Optional 20 Hz `CoreEvent::AudioLevel` task sleeps on `tokio::sync::Notify` at 0% CPU when disabled (`set_audio_level_enabled(false)`).
- **`events.rs`:** Exposes `BuildInfo` (`edition: AppEdition::{Lite, Standard}`, `display_name: "SlowMic Lite" | "SlowMic"`, `version`, `capabilities: AppCapabilities { slow_dsp }`) derived from `cfg!(feature = "slow")`, plus `CoreSnapshot`, `CoreEvent`, `CoreSettings`, `CoreStats`, `AudioLevel`, `UpdateInfo`, `CoreLogEntry`, and dB/linear helpers.
- **`config.rs` (`ConfigStore`, `PersistentConfig` schema v1):**
  - **Config paths:**
    - Windows (portable): `<exe_dir>\user\config.yaml` automatically when a sibling `user/` directory exists (`detect_windows_portable_dir`, `resolve_windows_config_dir_with_exe`, `is_portable_mode`; zero `%APPDATA%` reads/writes).
    - Windows (standard): `%APPDATA%\SlowMic\config.yaml` (`resolve_windows_config_dir`).
    - macOS: `~/Library/Application Support/SlowMic/config.yaml` (`resolve_macos_config_dir`; never portable).
  - **Persisted fields:** `appearance.{glass_transparency (0..=100), language}`, `audio.{device, noise_gate_db (-100..=0), gain (0.1..=6.3), latency_threshold_ms (50..=500)}`, `network.{port (1..=65535), bind_ip, enable_update_check}`. Ephemeral PINs, tokens, and TLS keys are never persisted.
  - **Atomic persistence & patching:** Unique sibling temp file + `sync_all()` + `fs::rename` (macOS) / `MoveFileExW` (Windows). Malformed or unsupported-version YAML returns an error without touching disk; unknown keys are tolerated. `PersistentConfigPatch` uses `deserialize_double_option` (`null` clears `device`/`bind_ip`), applies `audio.device` live via `CoreHandle::set_output_device`, and classifies runtime-live vs `RestartRequiredField`.
- **`i18n.rs`:** Embeds `locales/<lang>/<domain>.json` via `rust-embed` as `<domain>.<key>` with `"en"` fallback and runtime `Localizer` switching.
- **`network.rs`:** `detect_lan_ip` filters `0.0.0.0/8`, loopback, link-local, multicast/reserved, and RFC 2544 `198.18.0.0/15` (fake-ip proxy TUNs), then ranks RFC 1918 > CGNAT/IPv6 > public IPv4 while deprioritizing virtual adapters (`is_virtual_adapter`). `url_host` brackets IPv6 literals.
- **`log_buffer.rs`:** Bounded `VecDeque<CoreLogEntry>` (`DEFAULT_LOG_CAPACITY = 256`) fed by `CoreLogLayer` (`tracing_subscriber::Layer`).
- **`update_check.rs`:** Non-blocking HTTPS `GET /bIbE-code/SlowMic/releases/latest` via `rustls` (`ring`) + `rustls-native-certs`; parses `Location` header only (`TIMEOUT = 5s`).

---

## 4. Server, Transport, TLS & Static Assets

```rust
StreamState {          // Shared across WebTransport + WebSocket + HTTP API + CoreHandle
    ring,              // Arc<RingBuffer>
    is_connected,      // Arc<AtomicBool> (CAS single-connection slot)
    session_token,     // Arc<parking_lot::Mutex<Option<String>>>
    noise_gate,        // Arc<AtomicU32> (f32 bits)
    gain,              // Arc<AtomicU32> (f32 bits)
    latency_threshold, // Arc<AtomicU32> (ms)
    packets_received,  // Arc<AtomicU64> (reset per session)
    packets_lost,      // Arc<AtomicU64> (reset per session)
    source_sample_rate,// Arc<AtomicU32>
    cancel_tx,         // tokio::sync::broadcast::Sender<()> (F5 handover + shutdown)
    is_shutdown,       // Arc<AtomicBool> (triggers 503 middleware)
    device_ok,         // Arc<AtomicBool>
    audio_peak,        // Arc<AtomicU32> (lock-free VU peak)
    audio_rms,         // Arc<AtomicU32> (f32 bits VU RMS)
    active_transport,  // Arc<AtomicU8> (0 = None, 1 = WebTransport, 2 = WebSocket)
    event_tx,          // Option<tokio::sync::broadcast::Sender<CoreEvent>>
}

AppState {             // HTTP-layer state (wraps StreamState)
    stream: StreamState,
    tls_identity, pairing_pin, wt_port, lan_ip,
    pairing_throttle,  // Arc<Mutex<PairingThrottle>> (per-IP 5-fail / 30s lockout, 60s decay)
    update_status,     // Arc<Mutex<Option<String>>>
}
```

- **TLS (`src/tls.rs`):** Ephemeral ECDSA P-256 cert (14-day validity, SANs `["localhost", lan_ip]`), SHA-256 DER hash exposed on `/api/info` for browser `serverCertificateHashes`; `/ca` serves `slowmic-ca.cer`.
- **Endpoints & Auth (`src/server/api.rs`, `mod.rs`):**
  - Public read-only: `GET /api/info`, `GET /api/settings`, `GET /ca`, static assets.
  - `POST /api/pair` validates 6-digit PIN (`PairingThrottle`) and issues session token.
  - Token-authenticated: JSON body (`POST /api/renew` rotating token + broadcasting `cancel_tx` + sleeping `50 ms` for F5 handover, `POST /api/settings`, `POST /api/client-state`), `X-Session-Token` header (`GET /api/stats`), query parameter (`GET /ws`), and URL path segment (WebTransport, `403` invalid token / `429` slot busy).
- **Transports & Shutdown:** Both WebTransport (`wtransport`, `LossTracker` 64-packet sliding window) and WebSocket (`axum` WS, `964`-byte limit, pinned `5s`/`15s` Ping/Pong) select on `cancel_rx.recv()` and hold an RAII `ConnectionGuard`. Shutdown sets `is_shutdown`, waits `SHUTDOWN_GRACE_PERIOD` (`1200 ms`) when a client was connected so `/api/stats` sees `503`, closes WT/HTTPS within `SERVER_SHUTDOWN_TIMEOUT` (`3 s`), and joins `audio_supervisor`.
- **Static Asset Serving (`src/server/assets.rs`):** Resolves `<exe_dir>/web/` → `./web/` → embedded `web/` per request with `is_safe_asset_path` traversal guard, content/SHA-256 `ETag` + `Cache-Control: no-cache`, strict CSP, and `no-store` on API responses.

---

## 5. Desktop Shell (`src-tauri/` & `desktop-ui/`)

- **Lifecycle Bridge (`src-tauri/src/core_bridge.rs`):** `CoreController` runs in-process on Tauri's Tokio runtime (`tokio::sync::Mutex<CoreSlot>`), manages one `BridgeTask` per Core generation, forwards `network.enable_update_check` to `CoreConfig` alongside manual `check_for_updates`, embeds `BuildInfo::current()` in `DesktopSnapshotResponse.build`, and coordinates `ExitRequested`/`exit_app` via atomic `exit_phase` / `ExitTransition`.
- **Native Window & OS UX (`src-tauri/src/appearance.rs`):**
  - Both platforms enforce an opaque `#000000` webview background with `0px` square corners (native glass/vibrancy and `Glass Transparency` preview are removed; `preview_glass_transparency` remains a no-op IPC stub for compatibility).
  - macOS: `ActivationPolicy::Accessory`, `SlowMicPanel` (`tauri-nspanel` `NonactivatingPanel`, `set_transparent(false)`, `set_corner_radius(0.0)`), tray-anchored positioning (`tauri-plugin-positioner`), and `250 ms` resign-key reopen debounce.
  - Windows: opaque `#000000` frameless floating window with `DwmSetWindowAttribute` (`DWMWCP_DONOTROUND` + `DWMWA_COLOR_NONE`).
- **Tray (`src-tauri/src/tray.rs`):** `slowmic-tray` embeds high-res cropped monochrome PNGs (`tray-macos.png` 256×190 template on macOS; `tray-dark.png` / `tray-light.png` 256×256 on Windows, derived from `assets/icons/slowmic_just.svg`) for both editions — macOS uses `icon_as_template(true)`, Windows reads `HKCU\...\Personalize\SystemUsesLightTheme` and refreshes on `WindowEvent::ThemeChanged` — toggles window visibility on left-click, and shows localized `Show {app}` / `Hide UI` / `Start|Stop Server` / `Restart Server` / `Exit {app}` (formatted with `BuildInfo::current().display_name`) on right-click.
- **IPC Surface (`commands.rs`, `main.rs`):**
  - **16 Commands:** `start_core`, `stop_core`, `restart_core`, `exit_app`, `request_core_shutdown`, `get_core_snapshot`, `get_recent_logs`, `list_audio_devices`, `get_qr_svg`, `get_config`, `update_config`, `get_i18n_bundle`, `set_vu_active`, `preview_glass_transparency` (no-op), `hide_window`, `check_for_updates`.
  - **3 Events:** `slowmic://core-event`, `slowmic://status-changed`, `slowmic://resync`.
- **Frontend (`desktop-ui/{index.html,style.css,app.js}`):** `420×540` pure `#000000` monotone CSP-compliant UI unified across Windows and macOS (`Connection` / `Settings` [`Audio → Network (incl. startup update-check toggle + manual check) → Appearance (Language)`] / `Logs` with `200`-entry `MAX_LOG_ENTRIES` viewer and clipboard copy), inverted white-on-black QR SVG (`DOMParser` + `document.importNode`), click-expandable 30s buffer canvas graph and loss-elapsed readout, 20 Hz monochrome VU meter with red clip indicator (paused via `set_vu_active(false)` when hidden), and `applyBuildInfo` toggling `html.edition-lite` (`.slow-only { display: none !important; }`).

---

## 6. Browser Client (`web/`)

- **Audio Capture (`web/worklet.js`, `web/app.js`):** Mono capture → AudioWorklet noise gate (pre-gain RMS², `250 ms` hold, 1-packet onset look-ahead) + perceptual-loudness gain slider (`25%..=300%` mapped to linear multiplier, clip indicator) → wire frame (`4`-byte header + Int16 PCM transferred zero-copy). Emits `{ level: 0 }` muted heartbeat (`MUTED_HEARTBEAT_EVERY`).
- **Settings Persistence:** Stores to `localStorage` key `slowmic_settings` with read fallback to legacy `quicmic_settings`; client pushes saved settings to `/api/settings` on pair/renew/reconnect.
- **Liveness, Recovery & Eco Mode:** Polls `/api/stats` (`1s` streaming, `~3s` idle/Eco) for RTT, `buffer_ms`, loss, and `503` shutdown detection (`location.reload()` lock on server loss). Health checks combine `FLOW ∧ FLAGS` with a 3-rung verified recovery ladder (`resume()` → `getUserMedia` → full rebuild) guarded by `streamGeneration` and `isStarting`. Eco Mode blanks OLED pixels with `navigator.wakeLock('screen')` and 100 ms throttled VU. Long-press (500 ms) toggles mute.
