# Developer & Agent Guide: QuicMic

This document explains the architecture, design choices, key implementation details, and critical guardrails of the **QuicMic** project. 

---

## QuicMic — Mandatory Engineering Rules

### 1. Project Integrity
- This is an existing Rust project. Do not redesign or restructure it unless explicitly requested.
- Preserve existing architecture, public interfaces, behavior, and compatibility.
- Do not remove existing functionality to simplify implementation.
- Do not introduce mobile-only or unrelated features without explicit approval.

### 2. Change Control
- Before modifying multiple files or changing architecture, explain the proposed changes and wait for approval.
- Keep modifications narrowly scoped to the requested task.
- Never overwrite, revert, or discard existing user modifications.
- Never execute destructive Git commands.
- Do not commit, push, or create tags unless explicitly requested.

### 3. Regression Prevention
- Existing documented bug fixes and architectural decisions are mandatory constraints.
- Do not reintroduce previously fixed bugs.
- Preserve the SPSC ring buffer contract.
- Never hold a synchronous mutex guard across an async await.
- Preserve the ring-only cryptographic backend. Do not introduce aws-lc-rs.
- Preserve transport lifecycle, connection guards, cancellation, and graceful shutdown semantics.
- Do not infer microphone health from transport connectivity alone.
- Do not treat packet inactivity as microphone failure.

### 4. Code Quality
- Rust, JavaScript, and TOML source comments must be written in English.
- Avoid unnecessary dependencies.
- Avoid unnecessary allocations and synchronization in audio hot paths.
- Do not introduce polling loops where event-driven synchronization is appropriate.
- Preserve cross-platform compatibility across Windows and macOS.

### 5. Verification
After root/Core or web changes, run `./scripts/verify.sh` (or each command individually):
1. `cargo fmt --check`
2. `cargo test`
3. `cargo check`
4. `cargo clippy --all-targets --all-features -- -D warnings`
5. When Node.js is available: `node --check web/app.js`, `node --check web/worklet.js`, and `node --test scripts/test-web.mjs`

When changes also touch the workspace, `src-tauri/`, `desktop-ui/`, or `locales/`, also run:
6. `cargo fmt --all -- --check`
7. `node --check desktop-ui/app.js`
8. `cargo check -p quicmic-desktop`
9. `cargo clippy -p quicmic-desktop --all-targets --all-features -- -D warnings`
10. `cargo test -p quicmic-desktop`

Local pre-commit enforcement uses `.githooks/pre-commit` (which executes `scripts/verify.sh` without mutating the Git index or working tree), enabled locally via:
```bash
git config --local core.hooksPath .githooks
```

Report each result accurately, and explicitly distinguish automated checks from browser/device-only scenarios or live desktop window checks (`cargo run -p quicmic-desktop`) that require manual testing.
Never claim a check passed unless it was actually executed successfully.

### 6. Agent Behavior
- Inspect actual call flows and existing tests before proposing or applying changes.
- Explain the root cause before fixing bugs.
- Separate verified facts from assumptions, and never confuse planned roadmap features with implemented functionality.
- Do not silently expand task scope or perform unrelated refactoring.
- Evaluate necessity and zero-dependency alternatives before adding any crate or tool dependency.
- Do not change public APIs or wire protocols without explicit approval.
- If requirements conflict with existing architecture or documented constraints, stop and explain the conflict before proceeding.
- Prefer asking one focused clarification question over making an irreversible assumption.

---

## 🧭 Project Direction & Non-negotiable Invariants

### Product Purpose & Core Philosophy
QuicMic turns any browser-capable device on a LAN into a low-latency wireless PC microphone using a **native Rust server** and a **browser-based client** (retaining the browser client model rather than converting into a native mobile app).

Core engineering priorities:
1. **Stability over new features.**
2. **Low latency and minimal allocations/synchronization** on the real-time audio path.
3. **Resilience** against network drops, browser backgrounding, OS microphone interruptions, and audio output device removal.
4. **Cancellation, re-entry, and late-completion safety** for every async operation.
5. **Bounded, predictable server shutdown** within explicit deadlines.
6. **Protocol and session parity** between WebTransport (primary) and WebSocket (fallback), with LAN IPv4/IPv6 and zero-config QR/PIN pairing.
7. **Minimal dependencies and narrow, surgical changes** that preserve compatibility.

### Long-Term Fork Roadmap *(Status Explicitly Marked)*
The following items define the finalized fork architecture and distinguish **already implemented** foundations from **remaining planned** milestones:
- **Project & repository rebranding (`SlowMic`) *(Planned — Release 1 / Milestone 1)*:** Rename the project and repository name from `QuicMic` to **`SlowMic`** while preserving the existing GitHub fork relationship with upstream `Fix3dll/QuicMic`, the `GPL-3.0-or-later` license, and upstream attribution (`LICENSE.md`).
- **Platform focus, CLI removal & Lite-first release strategy *(Linux removal implemented; Release 1 Lite-only CLI-free Tauri releases & Release 3 Standard/Lite dual editions planned)*:** Windows and macOS only (Linux support, ALSA CI dependencies, and Linux release targets have been removed; unsupported OS targets fail at compile time in `src/audio/output.rs`). Future desktop app releases will be distributed directly via GitHub Releases (`.app`/`.dmg` on macOS, standalone `.exe` / portable `.zip` on Windows — no installer and no `.msi`) rather than the Mac App Store, since full macOS WebView transparency requires `macOSPrivateApi: true`. Planned changes to the entry point and release matrix:
  - **Complete CLI & argument removal *(Planned — Milestone 1, highest priority)*:** Remove the terminal CLI binary/adapter (`src/main.rs` / `src/app/mod.rs`), `clap`, `qr2term`, `CliOverrides`, `CoreConfig.dump_certs`, env-var CLI overrides (`QUICMIC_*`), and the legacy CLI `cargo-dist` / `publish-crates.yml` pipeline (`publish = false`), making SlowMic a single-process desktop-GUI-only (Tauri v2) application.
  - **Lite-first Release 1 (`v0.1.0`) → USB Tethering (`v0.1.5`) → Standard/Lite dual editions (`v0.2.5`):** **Release 1 (`v0.1.0`)** ships **exclusively as `SlowMic Lite`** (using the lightweight zero-DSP single-SPSC passthrough), followed by **Release 2 (`v0.1.5`)** for USB tethering & network interface selection, and **Release 3 (`v0.2.5`)** adding the **SLOW** audio pipeline with separate **Standard** (`SlowMic`, `slow` feature enabled) and **Lite** (`SlowMic Lite`, `slow` feature disabled) builds (keeping Lite free of ML/DSP/loopback dependencies). **Option A naming & single-UI policy:** `productName`, release artifact names, and app/tray titles display `SlowMic Lite` for Lite builds and switch automatically via a compile-time Cargo feature capability flag (`cfg!(feature = "slow")` exposed to the frontend as runtime `edition` / `capabilities.slow_dsp`) to `SlowMic` for Standard builds, keeping a **single `desktop-ui/`** codebase where Lite only hides SLOW audio-preprocessing controls/buttons via CSS/DOM gating with zero UI duplication.
- **USB connectivity via USB tethering & routing priority helpers *(Planned — Milestone 2 / Release 2, explicitly excluded from Release 1)*:** Add USB connection support using **USB tethering** alongside `0.0.0.0` binding, network interface enumeration/selection UI (`Wi-Fi` / `Ethernet` / `USB Tethering`), TLS SAN/QR regeneration on interface switch, and runtime IP handling for users in poor/congested Wi-Fi environments (higher transport latency is explicitly acceptable in favor of wired stability). Because disabling cellular data breaks USB tethering on many phones, display a warning that PC traffic may route over mobile data unless the USB adapter route priority is lowered, and **never execute OS routing/firewall modifications automatically inside the app**:
  - **Optional interactive helper scripts hosted in-repo and linked from `README.md`:** Windows uses a **`.bat`** batch script (explicitly **not** `.ps1` due to PowerShell execution/reliability issues) and macOS uses a `.sh` (`networksetup`) script; both scripts enumerate active adapters, let the user select an adapter by number, apply low priority (e.g., Windows `InterfaceMetric 9999` / macOS bottom of Service Order), and restore automatic/default priority.
  - **Manual Markdown guides:** Provide step-by-step manual instructions in Markdown for both Windows and macOS so users can configure and revert the exact routing priority themselves without running any script.
- **Desktop UI architecture (Tauri v2, superseding the earlier TUI plan) *(Phases 1, 2 & 3 implemented; macOS verified on 27.2.1; Windows Acrylic/Mica awaits Windows hardware test)*:**
  - **Implemented (Phases 1, 2 & 3):** Mixed Cargo workspace (`Cargo.toml` `members = [".", "src-tauri"]`, `default-members = ["."]`) running a single-process **Tauri v2** desktop shell (`src-tauri/`) with static Core linking (`quicmic` path dependency, `ring`-only crypto, zero `aws-lc`/`alsa`), a Direction B restartable `CoreController` lifecycle (`start_core`/`stop_core`/`restart_core`/`exit_app`), live event bridge, dynamic localized system tray (`tray-icon`), frameless transparent WebView (`decorations: false`, `transparent: true`, `macOSPrivateApi: true`), native OS glassmorphism (`window-vibrancy`: macOS 26+ `NSGlassEffectView` Liquid Glass / `NSVisualEffectView` fallback; Windows `Acrylic` via `DWMSBT_TRANSIENTWINDOW` / `Mica` fallback) driven live by `appearance.glass_transparency`, macOS menu bar accessory mode (`ActivationPolicy::Accessory`, anchored popover via `tauri-nspanel` + `tauri-plugin-positioner` with resign-key dismissal and 250 ms click debounce, plus macOS-only status-only enlarged header, 90% max glass cap without `%`/hint, and higher inner-card opacity), Windows floating compact UX, and the full CSP-compliant HTML/CSS/JS frontend in `desktop-ui/` (`Audio → Network → Appearance` Settings order, QR SVG, 20 Hz VU meter, Start/Stop/Restart controls, persistent Settings with restart-required banner, instant EN/KO switching, and 200-entry Log viewer) — keeping the `web/` mobile browser client completely separate.
- **Core / UI lifecycle separation *(Implemented)*:** Independent Core (`src/lib.rs` exposing `pub mod core` with `CoreRuntime`, `CoreHandle`, `CoreSnapshot`, `CoreEvent`, and `CoreLogBuffer`) owns servers, audio output supervision, networking, settings, and bounded graceful shutdown cleanly decoupled from UI adapters (`src/app/mod.rs` terminal CLI — scheduled for removal — and `src-tauri/` desktop shell).
- **System tray persistence *(Direction B + Phase 3 tray implemented)*:** Persistent tray keeps Core alive when the window is closed/hidden (`CloseRequested` -> `prevent_close()` + `hide()`), toggles the anchored popover/floating window on left-click, opens the context menu (`Show QuicMic` / `Hide UI` / dynamic `Start Server` / `Stop Server` / `Restart Server` / `Exit QuicMic`) on right-click, localizes labels live on `EN`/`KO` switches, routes `Exit QuicMic` to bounded graceful Core shutdown before exit, and does not include autostart.
- **Configuration & i18n *(Core YAML persistence + Korean/English i18n implemented; Windows-only portable `/user` option, network interface selection & runtime IP change reflection planned)*:** Persistent YAML config (`src/core/config.rs`, including glass transparency `0..=100`, language, audio, and network settings, plus `deserialize_double_option` for JSON `null` patch resets) and extensible domain-split JSON localization (`locales/{en,ko}/*.json`, `src/core/i18n.rs`). **Planned config storage policy:** keep OS standard app-data paths for standard Windows installations (`%APPDATA%\SlowMic\config.yaml`) and macOS (`~/Library/Application Support/SlowMic/config.yaml`), and add a **Windows-only portable mode & portable `.zip` release** containing a sibling `user/` directory next to the executable (when `<exe_dir>/user/` exists on Windows at runtime, automatically read/write `<exe_dir>/user/config.yaml` with zero `%APPDATA%` writes). Network interface selection and automatic runtime IP change reflection remain planned for Release 2.
- **SLOW audio processing pipeline (`Signal Leveling & Optimize Waveform`) *(Planned — Milestone 3; excluded from Lite release)*:** Compile-time gated behind the `slow` Cargo feature using a **2-stage SPSC architecture** (`Network → SPSC Ring 1 → dedicated SLOW DSP worker thread (48 kHz / 480-sample 10 ms frames) → SPSC Ring 2 → cpal output thread`) so heavy DSP never blocks `cpal` real-time callbacks or the Tokio async runtime (while **Lite** retains the existing lightweight single-SPSC passthrough). Processing order & implementation rules:
  1. **`High-Pass Filter`** (pure Rust via `sonora-common-audio`, `BSD-3-Clause`)
  2. **`sonora/aec3`** (`BSD-3-Clause`, acoustic echo cancellation using far-end speaker loopback reference: Windows WASAPI loopback; macOS 14.2+ CoreAudio Process Tap `AudioHardwareCreateProcessTap` with OS permission dialog, cleanly disabling AEC3 on older macOS or denied permission)
  3. **Noise Suppression (user-selectable: `Off` / `RNNoise` via pure-Rust `nnnoiseless` `BSD-3-Clause` / `DeepFilterNet3 LL` via `tract` `MIT OR Apache-2.0` initialized lazily on background thread with model-weight license attribution)**
  4. **Post-stage `VAD` & Smart Idling** (optional on/off toggle — reuses `nnnoiseless`'s zero-cost built-in `f32` VAD probability in RNNoise mode and pure-Rust `sonora-agc2` RNN-VAD otherwise, avoiding C-FFI `webrtc-vad`; smooth fade to `0` output volume on silence; when noise gate closes or prolonged silence occurs, flush `300–500 ms` of zero tail frames then idle DSP inference to ~0% CPU while keeping AEC3 active whenever far-end speaker audio is playing, resuming with a short pre-roll/crossfade; surface **yellow gated/idle status** in both web client and desktop UI)
  5. **`EQ`** (equalizer)
  - **Initial silent warmup frames (server-side):** While **Lite** already fills silence during `PREBUFFER_MS` in `src/audio/output.rs`, **Standard (SLOW)** must internally inject **1–2 silent 10 ms warmup frames (10–20 ms)** plus a short 5–10 ms fade-in inside the SLOW DSP worker on every new session start and DSP idle resume to stabilize STFT/GRU/IIR/AEC3 state without changing the browser client wire protocol.
  Optional multi-microphone input support also remains planned.

#### Planned Release Milestones (Structure & Packaging Blueprint)
- **Release 1 (`v0.1.0`, Milestone 1 — First `SlowMic Lite` Release, highest priority):** Complete CLI/arg removal (`src/main.rs`, `src/app/mod.rs`, `clap`, `qr2term`, `CliOverrides`, `dump_certs`, `cargo-dist` / `publish-crates.yml`), full internal `QuicMic` → `SlowMic` rebranding, Windows-only portable `user/` mode, and explicitly **Lite-only** desktop release artifacts across all 4 native targets (`x86_64`/`aarch64` × Windows/macOS): Windows standalone `.exe` (no installer / no `.msi`) + Windows portable `.zip` with sibling `user/` + macOS `.dmg` + `THIRD-PARTY-LICENSES.html`. Multi-resolution source `.ico` assets live in `assets/icons/` (`slowmic.ico`, `slowmic_lite.ico`, 7 resolutions 16–256px) and Tauri v2 build-time bundle icons live in `src-tauri/icons/` (`icon.ico`, `icon.icns`, PNG set). For web client backward compatibility, `web/app.js` writes `slowmic_settings` with a read fallback to upstream `quicmic_settings` (originated in upstream `Fix3dll/QuicMic` commit `643d4fe`), and `src/server/assets.rs` preserves the local `web/` directory override (`<exe_dir>/web/` → `./web/` → embedded `web/`) so QuicMic-compatible `web/` folders work directly with SlowMic.
- **Release 2 (`v0.1.5`, Milestone 2 — USB Tethering Release):** Network interface discovery & selection UI (`Wi-Fi` / `Ethernet` / `USB Tethering` adapters in `src/core/network.rs` + desktop Settings), `0.0.0.0` binding + runtime IP change handling + TLS SAN/cert & QR regeneration, mobile-data warning UI, in-repo optional interactive routing-priority helper scripts (`.bat` for Windows, `.sh` for macOS — select adapter by number, apply low priority, restore default) linked from `README.md` (never auto-executed by the app) plus step-by-step manual Markdown guides for both OSes.
- **Release 3 (`v0.2.5`, Milestone 3 — SLOW Pipeline & Standard/Lite Dual Releases):** `slow` Cargo feature gate, 2-stage SPSC DSP worker thread with server-side silent warmup frames, loopback capture (WASAPI + macOS Process Tap), `High-Pass Filter → sonora/aec3 → [Off / RNNoise / DeepFilterNet3 LL] → Post-VAD + Idling → EQ`, yellow gated/idle status UI, lazy model warmup, model attribution in `THIRD-PARTY-LICENSES.html`, and Standard + Lite dual release matrix.

### Non-negotiable Invariants
Future changes must preserve every contract below unless explicitly approved with full call-flow and impact analysis:
- **Wire format & frame cap:** 4-byte LE `u32` sequence number + LE `i16` PCM, max `480` samples (`964` bytes) per packet/frame (`audio::MAX_SAMPLES_PER_PACKET`).
- **SPSC ring buffer contract:** Single producer (guarded by `is_connected` CAS + RAII `ConnectionGuard`) and single consumer (`cpal` callback on the dedicated `"audio-output"` thread); no second producer/consumer.
- **Hot-path efficiency:** No unnecessary heap allocations, mutex locks, or per-packet timer-wheel churn on the audio receive/output hot paths.
- **Async mutex safety:** Never hold a synchronous mutex guard (`parking_lot::MutexGuard` / `std::sync::MutexGuard`) across an `.await`.
- **Ring-only crypto:** Keep `rustls` and `tokio-rustls` pinned to `ring` (`default-features = false`); never introduce `aws-lc-rs`/`aws-lc-sys`.
- **Transport auth & lifecycle:** Single-connection CAS/RAII slot protection, `cancel_tx` broadcast handover/shutdown, WebTransport primary + WebSocket fallback.
- **Bounded graceful shutdown:** Preserve `SHUTDOWN_GRACE_PERIOD` (1200 ms HTTP `503` window), `SERVER_SHUTDOWN_TIMEOUT` (3 s), error/panic preservation across timeouts, and synchronous `OutputSupervisorHandle::shutdown()`.
- **Single-process desktop shell & separation:** `src-tauri` links `quicmic` statically in one process (no sidecar or IPC daemon), `desktop-ui/` and `web/` stay strictly separate, and `desktop-ui/` adheres to strict CSP (`default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'` — no inline scripts/styles or `innerHTML`).
- **Direction B desktop lifecycle & safe exit:** Window close hides to tray; `Stop Server` leaves the desktop app and tray alive; Core start/stop/restart serialize through `tokio::sync::Mutex<CoreSlot>` with one joined `BridgeTask`; `RunEvent::ExitRequested` and `exit_app` coordinate via `ExitPhase` atomic CAS so async Core shutdown runs at most once without blocking the main thread or causing exit-event reentrancy.
- **Browser audio lifecycle & cancellation safety:** `AudioContext` and `MediaStream` local cleanup on failure/cancellation, shared `streamGeneration` guarding `startStreaming`/`setupAudioGraph`/`recoverAudio`/transport handshakes against late completions, 3-rung verified mic recovery, muted worklet heartbeat, and iOS Safari background/interruption guardrails.

---

## 🎙️ Project Overview

**QuicMic** turns a mobile or desktop device's web browser (iOS Safari, Android Chrome, desktop browsers, etc.) into a low-latency wireless PC microphone over a Local Area Network (LAN). 

It consists of:
1. **Frontend (Client):** An HTML5/JS web page that captures mic input via `getUserMedia`, processes it in an `AudioWorklet`, and streams it.
2. **Backend (Server):** A Rust server (using Axum and WTransport) that hosts the web assets, validates client pairing, receives raw audio packets, and plays them into a virtual audio device (such as VB-Cable).

---

## 🛠️ System Architecture & Audio Pipeline

```mermaid
flowchart TD
    subgraph CLIENT["Client (mobile / desktop browser)"]
        MIC["Microphone<br/>mono, native rate (~48 kHz)"] --> WORKLET["AudioWorklet (worklet.js)<br/>noise gate · gain · Int16 frames"]
        WORKLET --> WRITER["Network writer (app.js)<br/>sequence number + PCM"]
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
        DECODE["Decode i16 PCM + peak/RMS<br/>(audio::decode_into_ring_with_level)"] --> RING["Lock-free SPSC ring buffer<br/>600 ms at 192 kHz"]
        RING --> CPAL["cpal output thread<br/>latency recovery (50–500 ms)"]
        CPAL --> RESAMPLE["Catmull-Rom cubic resampler"]
        RESAMPLE --> DUP["Channel duplication<br/>mono → all channels"]
    end

    WT --> WTC
    WS -.-> WSC
    DUP --> DEVICE["Virtual audio device / speakers"]
```

### 1. The Audio Path
- **Client Side:** Capture is mono at the browser's native sample rate (typically 48kHz; the actual rate is reported to the server via the `sr` parameter so the output resampler can match it). The `AudioWorklet` (`web/worklet.js`) buffers samples cleanly and sends them to the main thread.
- **Network Packet Format:** Each packet has a 4-byte little-endian sequence number followed by raw `i16` PCM samples (up to 480 samples = 10ms at 48kHz).
- **Server-Side Audio Handling (`audio::decode_into_ring_with_level`):** Both transports parse the little-endian i16 samples and push them into the ring while computing `(peak, rms)` in the same pass for lock-free Core VU metering — a pure passthrough on the hot path, with **no per-sample DSP, allocations, or locks**. The **noise gate** (250ms hold) and **gain** now run client-side in the AudioWorklet (`web/worklet.js`): the gate decides on the raw signal and gain is applied in the float domain before Int16 conversion (no double quantization). So the server never even receives gated-out silence (the phone's radio idles instead). The `noise_gate` / `gain` settings are still stored server-side, only for persistence and cross-device sync (and `latency_threshold`, which is genuinely server-side, still drives the output stage).
- **Ring Buffer (`src/audio/ring_buffer.rs`):** A lock-free, SPSC (Single Producer Single Consumer) ring buffer using `UnsafeCell<i16>` for interior mutability and batch `ptr::copy_nonoverlapping` for efficient memcpy. Uses `Acquire`/`Release` atomic ordering on head/tail pointers for cross-core memory visibility (safe on ARM and x86).
- **Resampling & Channel Mapping:** The `cpal` audio output thread reads from the ring buffer. The output thread:
  - Performs **Catmull-Rom cubic** fractional resampling on the fly to match the target device's native rate (upgraded from linear interpolation, which itself replaced nearest-neighbor/zero-order-hold). The cubic kernel gives a flatter passband and better image/alias rejection on non-48k devices for a few extra multiplies per output sample; it carries a 2-sample group delay from its one-sample look-ahead window.
  - Supports **dynamic source sample rate** via `Arc<AtomicU32>`: the client reports its actual capture rate, and the resampler adjusts the ratio in real-time.
  - Performs **Latency Recovery (Hard Skip)**: If the buffer size exceeds the configurable threshold (converted to samples based on the active client sample rate), the consumer discards the oldest samples down to the prebuffer low-water mark (`PREBUFFER_MS`, ~30ms) to reset the lag instantly. Both the prebuffer mark and this trim target are derived from `PREBUFFER_MS` and the active sample rate, so they stay ~30ms in real time at any source rate (44.1k–192k). A 3-second cooldown prevents stuttering. The limit comes from `recovery_limit_samples` (unit-tested) and is always armed: the threshold is a **50–500 ms range with no "Off"** (`audio::LATENCY_THRESHOLD_{MIN,MAX}_MS`, normalized by `normalize_latency_threshold` on the API, the CLI, the client, and again in the output stage). A finite ring must shed audio once full, so "Off" could only ever be a hidden, rate-dependent ceiling enforced by dropping audio (the old behaviour); 500 ms is its explicit, clean form. The 50 ms floor keeps the limit above the steady buffer depth (30 ms prebuffer + jitter, ~30–45 ms), where a lower threshold would trim a few ms every cooldown (an audible periodic tick). Legacy values map: `0` (old Off) → 500, 10–40 → 50. The ring itself is allocated once for the worst case — `audio::RING_CAPACITY_MS` (600ms) at `MAX_SAMPLE_RATE` (192 kHz), ~230 KB — and must stay **strictly larger** than the maximum threshold (a `const` assert guards it), because recovery fires on `len > limit`. The old ring was sized at 48 kHz (500ms there, but only 125ms at 192 kHz), so at high source rates a threshold could exceed what the ring can hold and recovery silently never fired (at 192 kHz even the 150ms default); audio was dropped by overflow instead.
  - Duplicates the mono audio channel to all available channels of the virtual audio device.
  - Drains source samples from the ring in small batches (`RESAMPLE_CHUNK`, 64) carried in `ResamplerState`, amortizing the per-sample atomic synchronization. This is a measurable win on weak-memory-model CPUs (ARM / Apple Silicon); on x86 the Acquire/Release loads are already plain `mov`s, so it is behaviour-neutral there. Leftover batch samples persist across callbacks, so none are dropped.
- **Output Supervisor (`spawn_output_supervisor`):** The cpal stream is `!Send`, so a dedicated thread owns its whole lifecycle. If the device fails mid-stream (e.g. the virtual cable is disabled — on Windows this surfaces as WASAPI `AUDCLNT_E_DEVICE_INVALIDATED`), the stream's error callback signals the supervisor over an `mpsc` channel; the supervisor drops the dead stream and rebuilds it, retrying once per second until the device is back, so playback resumes **with no restart**. While the device is down, `StreamState.device_ok` is cleared and reported via `/api/stats` (`audio_device_ok`) so the web UI can warn. The initial build result is reported back to the caller, so a bad `--device` name stays a fatal startup error exactly as before. The caller owns the returned `OutputSupervisorHandle`: `shutdown()` sends an explicit stop command and joins the thread, and dropping the handle provides the same best-effort cleanup on early-return paths. Shutdown is checked both while idle and during the one-second device-retry wait.

---

## 🔐 TLS & Trust Bypassing on LAN

WebTransport requires a secure HTTPS/QUIC connection. Normally, local IP addresses (like `192.168.1.X`) cannot easily get signed SSL certificates from public authorities (like Let's Encrypt).

To solve this:
1. The server generates a self-signed ECDSA P-256 certificate on-the-fly (`src/tls.rs`) using `wtransport`'s internal builder in memory.
2. The server computes the **SHA-256 hash** of the DER-encoded certificate using `ring`.
3. The client fetches the hash via `/api/info` and configures its `WebTransport` connection with the `serverCertificateHashes` option:
   ```javascript
   new WebTransport(url, {
       serverCertificateHashes: [{ algorithm: 'sha-256', value: hashBytes }],
   });
   ```
4. This allows modern web browsers to establish a secure UDP connection to the local IP without throwing certificate trust errors.
5. Certificate lifetime is 14 days (WebTransport spec maximum for `serverCertificateHashes`).
6. All operations are performed 100% in-memory with zero disk-writes by default. Use `--dump-certs` to export PEM and DER files to `certs/` for debugging.

---

## 🔄 Concurrency & F5 Refresh Handover (Critical Guardrail)

To prevent resource exhaustion and conflicting streams, the server enforces a **single-connection limit** via `AtomicBool` CAS (Compare-And-Swap). Only one active stream is permitted.

### The Handover Challenge
When a user refreshes the browser page (F5):
1. The browser initiates page unloading, and audio datagrams stop.
2. The server's socket loop (`receive_datagram` or `socket.recv()`) is blocked, waiting for network data or a timeout (which can take seconds to detect).
3. The client immediately tries to establish a *new* connection.
4. If the server does not immediately clear the old session, the new connection is rejected with `"another client is already connected"`.

### The Solution Implementation
We resolved this using a token renewal workflow, CAS-based connection guard, and an event-driven broadcast cancellation channel:

- **Token Renewal (`/api/renew`):** Before initiating a new stream, the client hits `/api/renew`. The server generates a new token, stores it in `session_token`, broadcasts a cancellation signal over `cancel_tx`, and sleeps for 50ms.
- **Broadcast Cancellation (`tokio::select!`):** The session loops listen to `cancel_rx.recv()`. When a cancellation is broadcasted, the old connection instantly breaks its loop and terminates. This eliminates high-frequency timer-wheel allocations on the hot path (which occurred when using a 50ms polling loop) and operates at **0% CPU** during active streaming.
  ```rust
  tokio::select! {
      _ = cancel_rx.recv() => {
          // Terminate session immediately!
      }
      res = receive_datagram() => { ... }
  }
  ```
- **Graceful Shutdown (Explicit Request, Ctrl+C, or Unexpected Server Exit):** Clients detect a server shutdown deterministically via HTTP `503` (the `reject_during_shutdown` middleware) — not from transport close frames, which arrive seconds late on iOS Safari. On `CoreHandle::request_shutdown()` / `CoreRuntime::shutdown()` (triggered by `Ctrl+C` in the terminal adapter, desktop shell Stop/Restart/Exit, or if either server task exits unexpectedly in `src/core/runtime.rs`), the Core supervisor:
  1. Transitions lifecycle to `CoreLifecycle::ShuttingDown`, records `had_client`, sets `is_shutdown` to `true` (so all new HTTP requests immediately return `503 Service Unavailable`), and broadcasts on `cancel_tx` to terminate any active WebTransport/WebSocket session loop immediately.
  2. Aborts any in-flight background update check task and stops the optional VU emitter task so no orphan tasks remain.
  3. If a client was connected and HTTPS is still up, waits `SHUTDOWN_GRACE_PERIOD` (1200 ms) so the client's ~1s `/api/stats` poll reliably receives `503`.
  4. Signals WebTransport via the `shutdown_tx`/`shutdown_rx` `watch` channel (breaking its `biased` accept loop, then calling `endpoint.close(0, ...)` and `endpoint.wait_idle().await`) and triggers `axum_handle.graceful_shutdown(Some(200ms))` for HTTPS.
  5. Waits up to `SERVER_SHUTDOWN_TIMEOUT` (3 s) in `collect_server_shutdown` for any remaining server task(s), storing each task's result immediately upon completion so a timeout aborts only unfinished task(s) without discarding already-collected `anyhow` error chains, `JoinError`s, or `unexpected_exit` diagnostics.
  6. Always runs `audio_supervisor.shutdown()` to stop the `cpal` stream and join the `"audio-output"` thread, combining server and audio shutdown errors if both fail, and finally transitions lifecycle to `CoreLifecycle::Stopped`.
- **Startup Readiness Synchronization (`src/core/runtime.rs`):** Inputs (`--pin`, LAN IP) are validated before initializing audio. The HTTPS `TcpListener` is bound before launching server tasks, and both `run_https_server` and `run_webtransport_server` report readiness via `oneshot` channels (`https_ready_tx`/`wt_ready_tx`) only after their TCP/UDP listeners are prepared. `CoreRuntime::start` resolves with a `CoreLifecycle::Running` runtime only after both succeed (so the terminal adapter prints the pairing banner/QR — or a future GUI displays ready state — only when actually ready); if any step fails, whichever task started is shut down cleanly along with `audio_supervisor` before returning the error.
- **WebSocket Heartbeat & Frame Bounds (`src/server/websocket.rs`):** WebSocket upgrades enforce `max_message_size` and `max_frame_size` equal to `WS_MAX_MESSAGE_SIZE` (964 bytes = 4-byte header + 480 `i16` samples). Active WebSocket sessions run a server-initiated Ping/Pong heartbeat (`WS_PING_INTERVAL = 5s`, `WS_PONG_TIMEOUT = 15s`, at most one outstanding `u64` big-endian ID at a time) so dead/half-open TCP connections release the single-connection slot. The Pong timeout uses a **single pinned `tokio::time::Sleep` outside the receive loop**, gated by `if pending_ping.is_some()` and `.reset(sent_at + WS_PONG_TIMEOUT)` once per sent Ping, avoiding per-packet timer-wheel churn on the audio hot path.
- **CAS Connection Guard:** New connections use `compare_exchange(false, true, SeqCst, SeqCst)` with retries (10 attempts × 20ms) to atomically acquire the connection slot, eliminating TOCTOU races.
- **RAII ConnectionGuard:** A `Drop`-implementing struct resets `is_connected` to `false` when the active connection task terminates (on completion, cancellation, or panic), freeing the single-connection slot.

---

## 🔋 Client UI & CPU Optimization (Eco Mode)

Mobile screens (especially during persistent real-time streaming) can heat up or experience battery drain during persistent WebGL/DOM updates.
- **Eco Mode:** A solid black fullscreen overlay shuts off OLED pixels to prevent screen burn-in and save power. The `🔋 Eco` toolbar button (`web/index.html`, `web/style.css`) includes a CSP-compliant CSS hover/focus tooltip (`data-tooltip` + `aria-description`, appearing after a 350 ms hover delay under `@media (hover: hover)` or immediately on `:focus-visible`) explaining its screen-blackout and battery-saving behavior.
- **Screen Wake Lock:** On entering Eco Mode the client acquires a `navigator.wakeLock('screen')` (and re-acquires it on `visibilitychange`, since the lock is auto-released when the page hides). This keeps JavaScript and the audio/transport sockets alive behind the black overlay — the screen stays on but its OLED pixels are off. Without it, iOS could auto-lock, suspend JS, and never deliver the shutdown signal.
- **Throttled VU Updates:** DOM updates for the VU level and VU bar style are throttled to execute at most once every 100ms (instead of every frame) in `web/app.js`.
- **Suspended Stats UI + Low-Frequency Liveness Check:** When Eco Mode is active, the full per-second stats UI (`updateStats()` body) is suspended — no JSON parsing, DOM updates, or layout while the screen is black. A lightweight liveness check still runs roughly every 3 seconds so a server shutdown is detected (and the user is returned to the pairing screen) without keeping the screen lit. This is the deliberate trade-off that fixed Eco Mode being unresponsive to shutdowns.

---

## 🎛️ Dynamic Audio Settings (Noise Gate, Gain & Latency Recovery)

Noise gate, gain, and latency recovery threshold can be adjusted at runtime via the web UI or CLI:

- **CLI Defaults:** `--noise-gate -50 --gain 1.0 --latency-threshold 150` sets initial values at startup. `--noise-gate` is specified in **dB** (-100 = Off, 0 = max), matching the web UI slider; `core::noise_gate_db_to_linear` (`src/core/events.rs`) converts it to the linear amplitude the audio thread and HTTP API use (so the stored/synced value stays linear).
- **Web UI:** The ⚙️ Settings panel provides:
  - A single decibel-based slider for the noise gate (range -100 dB [Off] to 0 dB [Muted], default -50 dB).
  - A slider for gain shown as **perceived loudness** (25%–300%, step 5%, default 100%). The stored/synced value stays a **linear** multiplier; `percentToGain` / `gainToPercent` in `web/app.js` map it with `amplitude = (percent/100)^(log2(10)/2)` (≈ ^1.66, from the rule of thumb that +10 dB is heard as a doubling), so 200% ≈ 3.16x (+10 dB) and 300% ≈ 6.2x (+16 dB). This makes every step an equal audible change (the old linear 0.2x–3.0x slider spent most of its travel on the top few dB). Values saved by older versions map straight onto it (3.0x → 195%). Past 100% the track fill turns yellow → red (media-player style), and since there is **no limiter**, the worklet flags hard clipping (`clip`) and the mic ring flashes red (`.clip`, held ~1s) so the user can back off. `--gain` stays a linear multiplier.
  - A slider for Latency Recovery (range 50–500 ms, default 150 ms; no "Off", see Latency Recovery above). Lower = less delay but more frequent skips, higher = fewer skips.
  - Individual reset buttons (🔄) next to each value to restore their factory defaults.
- **API Endpoints:**
  - `GET /api/settings` — returns current `{ noise_gate, gain, latency_threshold }` as JSON (open; read-only).
  - `POST /api/settings` — updates one or more values (all fields optional). **Requires the session token** in the body (constant-time compared) or returns `401`. Incoming values are clamped to the shared bounds in `server/mod.rs` (`NOISE_GATE_*`, `GAIN_*`) and, for the latency threshold, by `audio::normalize_latency_threshold` (50–500 ms; legacy `0` → 500) — the same ranges the `--gain` / `--latency-threshold` CLI flags are normalized to at startup (the `--noise-gate` flag is given in dB and converted to a linear value inside these bounds).
- **Storage:** Float values (noise_gate, gain) are stored as `Arc<AtomicU32>` (using `f32::to_bits()` / `f32::from_bits()`). Latency threshold is stored as `Arc<AtomicU32>` directly representing milliseconds.
- **Persistence & Auto-Sync:** The client (`localStorage`) is the **source of truth**. On page load it restores its saved settings to the UI and pushes them to the server on successful pairing, token renewal, or reconnection — so they survive a server restart. `loadSettings` only adopts the server's values on a true first run (nothing saved yet); when `localStorage` already has settings it does **not** fetch-and-overwrite them, otherwise a freshly restarted server (CLI defaults) would clobber the user's choices.

---

## 📱 QR Code Pairing

At startup, the server prints a QR code to the terminal containing the URL with the pairing PIN in the hash fragment:
```
https://192.168.1.42:8443#123456
```
- The PIN is in the URL **hash** (not a query parameter), so it is never sent to the server in HTTP requests.
- The client reads `location.hash`, auto-fills the PIN input, and initiates pairing automatically.
- The `qr2term` crate renders the QR code directly in the terminal.
- **IPv6 & Bind Address:** server URLs bracket IPv6 literals per RFC 3986 (`https://[fe80::1]:8443#…`) via `url_host` on the server and a matching check in the client's WebTransport URL builder; the WebSocket fallback already gets this right through `location.host`. Both HTTPS (`TcpListener::bind(https_addr)`) and WebTransport (`with_bind_address(https_addr)`) bind to the resolved `lan_ip:port` (`SocketAddr::new(lan_ip, cli.port)`), and the self-signed cert registers the IP literal as an IP SAN, so a global/ULA IPv6 client works when `lan_ip` is IPv6. `--ip` accepts either the bare or the bracketed form (`fe80::1` or `[fe80::1]`) via `parse_ip_arg`. Link-local addresses (with a `%zone` suffix) are **out of scope** — they don't round-trip through `IpAddr` or browser URLs.
- **Proxy-TUN fake-ip filtering (`detect_lan_ip` in `src/core/network.rs`):** `local_ip_address::local_ip()` returns the first IPv4 unicast address among the adapters that own a *default route*, which is wrong when a proxy TUN in fake-ip mode (mihomo/Clash, sing-box, Surge, etc. — e.g. `device: sekai` holding `198.18.0.1`) owns a default route with a lower metric: the TUN's fake address wins even though nothing on the LAN can route to it. So the default-route pick is trusted only when it is a **usable LAN address** (`is_unusable_lan_addr` rejects `0.0.0.0/8`, loopback, link-local, multicast/reserved `240/4`, and the RFC 2544 benchmark range `198.18.0.0/15` — the de-facto fake-ip default for mihomo/Clash, sing-box and Surge); otherwise `list_afinet_netifas()` is scanned and the best-ranked candidate is picked (`pick_lan_ip` + `lan_addr_rank`: RFC 1918 (2) > CGNAT `100.64/10` and IPv6 (1) > public IPv4 (0), IPv4 over IPv6 on rank ties). Same-rank same-family ties (e.g. Wi-Fi `192.168.x` vs a Hyper-V/VPN `172.x`) break in favour of physical adapters — virtual ones (`vEthernet`/`wsl`/`docker`/`vmnet`/`tun` etc., see `is_virtual_adapter`) are deprioritized, and any remaining tie resolves by OS enumeration order (`max_by_key`'s last maximum); `--ip` is the manual override. The pure functions are unit-tested.

---

## 🔁 Disconnect Detection & Auto-Reconnect

Disconnect handling is **transport-agnostic and does not inspect the close code.** This is a deliberate response to how iOS Safari behaves:

- On iOS Safari (the primary mobile target, using WebTransport), `transport.closed` surfaces **seconds late** and carries no useful code — it resolved as `{clean: true, code: 0}` even back when the server still sent an explicit `1001`. Datagram `write()` errors are similarly delayed. So neither the transport close event nor its code is a reliable, timely signal there. (Earlier the client branched on `1000`/`1001`/`0` and string-matched error messages, and the server sent close frames; both were removed in favour of the HTTP signal below.)
- The reliable, fast signal is instead the **HTTP layer**: the client already polls `/api/stats` every second while streaming, and the server replies `503` while shutting down. A `503` (or an unreachable server) is treated as a definitive "server gone".

How it works now:
1. **Unified close handler:** Both `ws.onclose` and `transport.closed` (resolve *and* reject paths, any code) funnel into a single handler. It ignores events that are stale (from a transport already replaced) or self-initiated (user stopped, or a reconnect handover is in progress), then runs one fast liveness probe (`/api/info`).
2. **Probe decides intent:** probe fails / `503` → server is gone → return to the pairing screen. Probe succeeds → it was a transient drop → reconnect. A `401` from `/api/stats` is handled separately: the server is alive but our session was taken over, so we re-pair **in place** (no reload).
3. **Server-gone locks the pairing screen (reload required):** the self-signed certificate is **regenerated on every server start**, so a server that went away and came back has a *new* cert hash — the loaded page's pinned hash and already-accepted cert are stale, in-page re-pairing would silently fail on the cert mismatch, and the stale page cannot even probe for the server's return (the mismatch fails the fetch). So on a confirmed "server gone" the client **locks the PIN input and shows a Reload button** (`location.reload()`); a full reload is the only reliable way back. Each "server gone" verdict is confirmed first (a `503` is definitive; a network error or a single idle-check failure triggers one confirming `/api/info` probe), so a transient blip doesn't needlessly force a reload.
4. **Stats poll is the fast path on iOS:** a streaming `/api/stats` poll that returns `503` triggers an immediate return to pairing. This catches a shutdown within ~1s without waiting on the late transport event. In Eco Mode, the lighter ~3s liveness check plays the same role.
5. **Reconnect (transient drops):** the first attempt is immediate (0s), then exponential backoff (1s → 2s → 3s → 4s, max 5 attempts). Each attempt renews the session token via `/api/renew` first; the loop bails out early once a probe confirms the server is gone.
6. The AudioContext and Worklet stay alive during reconnection to minimize resume latency.

All of these paths are idempotent: the `isStreaming` / `isReconnecting` / `isConnecting` flags ensure a shutdown observed by several detectors at once still results in a single, clean transition.

---

## 🎤 Microphone Interruption & Recovery (Critical Guardrail)

The **OS owns the microphone, not us.** An incoming call or another app grabbing the mic kills capture, and the browser does not necessarily hand it back on its own.

> ⚠️ **Backgrounding the page does NOT, by itself, stop capture.** Verified on-device: streaming keeps working with the browser in the background — the main thread keeps running, events keep firing, packets keep flowing. **The only thing that actually kills capture is another app taking the microphone.** Do **not** "optimise" by treating a hidden page as a dead page: that assumption caused two separate shipped bugs — a mic lost in the background was never reported to the server at all, and audio stayed dead after a phone call because the AudioContext was only un-parked when the page became visible again. The rule is narrower than it looks: **never call `getUserMedia` while hidden** (that would fight whatever app took the mic), but *do* keep detecting, reporting, and resuming our own context there.

This previously surfaced as the worst kind of bug: the transport reconnected fine, the client toasted **"Reconnected!"**, and no audio ever reached the server — because the reconnect path only rebuilt the *transport*, and nothing ever checked whether the *microphone* was still alive.

- **Health = FLOW ∧ FLAGS. Never infer it from the flags alone.** This is the central lesson, learned the hard way through three separate shipped bugs. `isAudioHealthy()` requires **both**:
  - **flow** — `isAudioFlowing()`: did the worklet post within `AUDIO_STALL_MS` (4s)?
  - **flags** — `track.readyState === 'live'`, `!track.muted`, `audioContext.state === 'running'`.

  Each term catches exactly what the other misses. **Flow alone is insufficient:** an OS-muted track still pumps (silence). **Flags alone are insufficient:** after a long freeze iOS leaves a **zombie graph** — every flag reads healthy, the context says `'running'`, the track says `'live'`, and yet *nothing is ever pumped*. Trusting the flags is precisely what made the client toast **"Reconnected!"** over dead silence. If you add a new health signal, add it as a *term*, never as a replacement for flow.
- **The worklet heartbeats even while muted.** `MUTED_HEARTBEAT_EVERY` (~1/s) makes it post a bare `{ level: 0 }` while muted — it still skips all DSP, so the battery win is intact. Without this, muting posted **nothing**, which blinded the health check completely: a graph that died while muted stayed undetected until the user unmuted and found silence. **Never make the muted path fully silent again.**
- **One decision point: `checkAudioHealth()`**, on the 1s tick that **already exists** — no new timer, and it now runs while muted too. Events (`onended`, `onmute`, `onstatechange`) are **diagnostic**; they do not each act. Letting them act independently produced duplicate `WARN` spam on the server (several detectors firing for one interruption).
- **An OS-muted track means WAIT, not recover.** `track.muted` means a call or another app owns the mic *right now*, and the OS returns it via `onunmute` however long that takes. `checkAudioHealth` deliberately does nothing there — recovering would mean **fighting an active phone call for the microphone**. The one exception is `visibilitychange → visible`: the user returning to the page is an explicit signal they are done with the other app, so that path *does* reclaim.
- **Never watch packets.** A watchdog on packet flow would false-positive on every silence, because the noise gate deliberately sends nothing then. The worklet's message stream — not the packet stream — is the only safe liveness signal.
- **Recovery is an escalating ladder, and every rung is VERIFIED** by `waitForAudioFrame()` (the worklet actually posting again) and `isAudioHealthy()`, never by the flags alone: `resume()` → re-acquire the mic → **full graph rebuild** (`teardownAudioGraph()` + `setupAudioGraph()`). Each `waitForAudioFrame()` call registers an independent entry in `audioFrameWaiters` (`Set`) with its own `settled` flag and timer, so concurrent waits (e.g. `onPageVisible` vs `recoverAudio`) never clobber one another; `onPageVisible()` still re-acquires the Eco Mode Wake Lock first, then returns early if `audioRecovering` is already active. One pass, foreground only.
- **Session generation & cancellation safety (`streamGeneration`, `isStarting`):** Both `startStreaming()` and `stopStreaming()` advance a shared monotonic `streamGeneration` counter (`stopStreaming()` also calls `cancelAudioFrameWaiters()`, which `teardownAudioGraph()` deliberately does **not** call so rung 3 can reuse `teardownAudioGraph()`). `isStarting` blocks accidental double-taps during `/api/renew` and `setupAudioGraph()`, while tapping during `connectTransport()` or calling `returnToPairing()` cancels the in-flight attempt via `stopStreaming()`. `setupAudioGraph()` prepares `MediaStream`, `AudioContext`, `MediaStreamSource`, and `AudioWorkletNode` in local variables and cleans up all uncommitted local resources in `finally` on any exception or generation mismatch; `recoverAudio()` checks `isStreaming && streamGeneration === expectedGen` across every `await` (stopping any late-resolved `getUserMedia` stream immediately and never advancing to later rungs after stop); and `connectWebTransport()`/`connectWebSocket()` distinguish explicit cancellation (`StreamCancelledError`) from transport errors so cancelled connections settle cleanly, detach handlers, close only their local object, and never fall back to WebSocket.
- **One WARN per interruption episode** (`interruptionNotified`), cleared only once audio is flowing again.
- **Being backgrounded is NOT a microphone event.** `visibilitychange → hidden` only means the page lost focus — capture very often keeps running, and whether it stops varies by browser/OS. Treating "hidden" as "mic lost" produced false `WARN`s on the server while audio was flowing perfectly. Only actual track/health interruptions may raise an alarm.
- **`onmute` → diagnostic only.** `track.onmute` logs and `checkAudioHealth()` waits on an OS-muted track (`track.muted`) while sending one `mic_interrupted` notice, letting the OS hand the mic back via `onunmute` without fighting an active call. iOS can still leave the `AudioContext` parked in **`'interrupted'`** — a Safari-only state that is *not* `'suspended'` — so `onunmute` nudges `resume()`.
- **Never grab the mic in the background.** `recoverAudio()` returns immediately unless the page is visible, and makes exactly **one** attempt — never a loop. We only ask the OS for the microphone while the user is actually looking at the page (or on an explicit tap), so another app is never fought for it. Do not "fix" this by retrying harder.
- **Fail honestly, never hang.** If the single recovery attempt fails (and streaming was not explicitly stopped), `stopForAudioLoss()` performs a clean full stop (transport + audio torn down, server slot released) with a clear message — instead of leaving the user in a "connected but silent" limbo.
- **"Transport connected" ≠ "microphone live".** `reconnectLoop` verifies `isAudioHealthy()` (and tries one recovery via `handleAudioInterruption`) before it is allowed to toast "Reconnected!".
- **`POST /api/client-state`** tells the server *why* the audio went quiet and narrates recovery progress (`mic_lost`, `mic_interrupted`, `recovery_resume`, `recovery_reacquire`, `recovery_rebuild`, `audio_resumed`). Sent with `navigator.sendBeacon` when the page is already hidden (the browser flushes it even as JS freezes), otherwise a normal `fetch`. The server logs it and emits `CoreEvent::ClientAudioState` with the normalized reason (`src/server/api.rs`).

---

## 🔇 Mute

- **Activation:** Long-press (500ms) on the mic button toggles mute (with support for 50ms vibration haptic feedback). An accidental connection closure guard ensures that releasing the button after a long-press does not toggle the stream off.
- **Behavior:** When muted, the client stops sending audio packets (the AudioWorklet continues running to keep the AudioContext alive). The ring buffer naturally underruns, producing silence.
- **UI:** The status badge shows "Muted" in yellow, the VU meter resets to 0%, the mic button and ring turn yellow with a matching glow, and the helper text updates to "Long press to unmute".

---

## 📊 Statistics & Monitoring

- **Client-side stats:** Packets/s (windowed per-second send rate `packetsInWindow` sampled on the existing 1s `updateStats` tick and reset on stop/idle/Eco Mode so it never accumulates unboundedly), uptime, transport type, network RTT (Ping), and server buffer depth are displayed in real-time.
  - **RTT (Ping):** Calculated on-the-fly by measuring the client-side request round-trip time of the `/api/stats` polling request (reusing HTTP persistent keep-alive connections).
  - **Buffer Depth:** The server reports `buffer_ms` directly in `/api/stats`, computed from `buffer_level` and the active source sample rate (`buffer_level * 1000 / source_sample_rate`), so it is accurate for non-48 kHz sources. (The client previously derived this as `buffer_level / 48`, which only held at 48 kHz.)
- **Server-side stats:** `GET /api/stats` **requires the session token** in the `X-Session-Token` header (only the already-paired client polls it, so this keeps connection/buffer telemetry off open access) and returns:
  ```json
  {
    "packets_received": 12345,
    "packets_lost": 2,
    "loss_percent": 0.016,
    "buffer_level": 480,
    "buffer_ms": 10,
    "buffer_capacity": 115200,
    "connected": true,
    "audio_device_ok": true
  }
  ```
  The shutdown `503` still takes precedence over this token gate — the `reject_during_shutdown` middleware runs **before** the handler, so a shutting-down server answers `503` regardless of the token and the liveness/shutdown detection is unaffected (a `401` instead means the session was taken over while the server is still alive). `audio_device_ok` is `false` while the output device is lost and the supervisor is rebuilding (see the Output Supervisor).
- **Packet loss detection:** The WebTransport handler tracks loss with a reorder-tolerant sliding window (`LossTracker`): received sequence numbers fill a 64-packet (`REORDER_WINDOW`) received-bitmap, and a seq is only counted as lost once it is **evicted from the window unseen**. So Wi-Fi reordering (a higher seq arriving before a lower one) is absorbed instead of miscounted — the earlier forward-gap approach emitted a false `warn!` every time a reordered packet arrived late, which this design eliminates. Duplicates are ignored, u32 sequence wrap-around is handled via wrapping arithmetic, and an anomalous forward jump (> `MAX_FORWARD_GAP`) re-baselines the tracker rather than fabricating a huge count. Confirmed losses surface live via `/api/stats` (`packets_lost`) and through a **rate-limited** `warn!("Packet loss detected")` — at most once per second, aggregating that interval's losses — so the user can react to deteriorating Wi-Fi in real time without log spam or false positives. A per-session summary is also logged on disconnect. `LossTracker` has its own `#[cfg(test)]` unit tests (reordering, confirmed-after-window, duplicates, wrap-around).
- **Per-session counters:** `packets_received` and `packets_lost` are reset when a new connection is acquired (both transports), so `/api/stats` reflects the **current** stream rather than the whole process lifetime. The WebSocket fallback runs over reliable TCP, so it only counts received packets (never loss).
- `buffer_capacity` is reported directly from the ring buffer (`ring.capacity()`) rather than a hard-coded constant, so it stays in sync if the buffer size changes.
- The client polls `/api/stats` every second during streaming, updating the loss percentage, RTT, and buffer depth with zero additional server overhead. This same poll doubles as the **primary shutdown detector** (see Disconnect Detection): a `503` response returns the user to pairing immediately, which is why it is the fast path on iOS Safari.

---

## 🛡️ Brute-Force Protection

The `/api/pair` endpoint includes **per-IP** rate limiting:
- After **5 consecutive failed PIN attempts from the same client IP**, the endpoint returns `429 Too Many Requests` and locks out **that IP** for **30 seconds**. Keying by IP means one misbehaving host cannot lock everyone else out (an earlier version used a single global counter that did).
- State lives in a single `Arc<parking_lot::Mutex<PairingThrottle>>`, where `PairingThrottle` holds a `HashMap<IpAddr, ThrottleEntry>`. Each IP's failure count and lockout deadline are read and updated together (the whole `handle_pair` bookkeeping runs in one synchronous critical section — no guard held across an `.await`). The attempted PIN is never logged.
- The client IP comes from `ConnectInfo<SocketAddr>` (the HTTPS server is served with `into_make_service_with_connect_info`). A completed pair request requires a real TCP+TLS handshake, so the key cannot be spoofed to flood the map.
- Idle entries are **pruned** on every check: an entry is dropped once it is neither actively locked out nor seen within the `FAILURE_DECAY` window (60s), so the map stays bounded and a legitimate user's stray mistype decays away. Successful pairing clears that IP's entry. `PairingThrottle` has `#[cfg(test)]` unit tests (per-IP isolation, lockout, idle pruning).

---

## 🔔 Update Check

A best-effort, opt-out check for a newer GitHub release (`src/update_check.rs`):
- Runs once at startup as a tracked task owned by `CoreRuntime` (aborted cleanly on shutdown — no detached orphan task), **never blocks startup**, and is **silent on any failure** (offline, DNS/TLS error, unknown repo, malformed response). It only ever reports a *strictly newer* version (`parse_version` tuple comparison against `CARGO_PKG_VERSION`), so it can't produce a false positive. When a newer release is found, Core updates `update_status`, logs a one-line `info!`, and emits `CoreEvent::UpdateAvailable`.
- Opt out with `--no-update-check` or `QUICMIC_NO_UPDATE_CHECK`.
- **No HTTP-client crate.** It reuses the existing TLS stack (`rustls` + the process-default `ring` provider + `tokio-rustls`, all already in the tree) and the OS trust store (`rustls-native-certs`) to validate GitHub's public cert, and hits the `releases/latest` **redirect** — reading only the `Location` header (no response body or JSON to parse). The repo is `REPO` in the module. `tokio-rustls` is pinned `default-features = false` (+`ring`) so it never drags `aws-lc-rs` back in.
- The result is surfaced two ways: a one-line `info!` in the terminal, and `update_available` / `latest_version` / `releases_url` on `/api/info`. The web UI turns that into a small **dismissible top banner** linking to the releases page; the dismissal is remembered per version in `localStorage`. The browser never contacts GitHub (the server does), so the strict CSP (`connect-src 'self'`) is unchanged — an external `<a href>` navigation is not subject to CSP.

---

## 📂 Hybrid Static File Serving

The server implements a hybrid asset-serving strategy to allow easy customization without sacrificing standalone portability:
1. **Embedded Assets (`rust-embed`):** During compilation, all files in the `web/` directory are embedded directly into the binary.
2. **Local Disk Overrides:** The custom fallback handler checks if a requested file exists under a local `web/` directory, in precedence order: **(1) next to the executable** (the documented customization location), then **(2) the current working directory** (a fallback that also covers `cargo run`, where the binary lives under `target/`). Only the directory *paths* are cached (`override_dirs`, via `OnceLock` — the executable's location is fixed for the process); file existence and contents are re-checked on **every request**, so a `web/` directory or file added/edited while the server is running is served **immediately, with no restart**.
   - If found on disk, the local file is read and served (allowing users to customize the HTML/CSS/JS without recompiling the executable).
   - If not found on disk, the server falls back to serving the embedded file from binary memory.
   - **Path-traversal guard (`is_safe_asset_path`):** the request path is validated before any filesystem access — any path containing a `..`/parent or absolute component is rejected with `404`, so a raw client cannot escape `web/` (e.g. `GET /../Cargo.toml`). Browsers normalise `..` away, but a hand-crafted request would not, so this guard is required.
3. **MIME Guessing (`mime-guess`):** Correct `Content-Type` headers are dynamically resolved for both local and embedded files.
4. **Cache Validation (`ETag` + `Cache-Control: no-cache`):** Every asset is served with an `ETag` and `no-cache`, so the browser revalidates on each load (`If-None-Match` → `304 Not Modified` when unchanged) and picks up a rebuilt/edited asset — HTML, favicon, JS — **immediately** instead of serving a stale copy. The ETag source differs by origin: **disk** overrides use a **content-derived** hash recomputed per request, so even a same-length edit is reliably detected for live editing; **embedded** assets use rust-embed's **compile-time SHA-256**, so there is no per-request hashing and the body is never materialized on a `304`. Previously no cache/validation headers were sent at all, so browsers (especially iOS Safari, for the HTML and favicons) cached assets heuristically and never learned they had changed.
5. **Security & cache headers:** Every served document carries a strict **Content-Security-Policy** (`default-src 'self'`; `img-src 'self' data:` for the inline favicon; `frame-ancestors 'none'`), plus `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, and `Referrer-Policy: no-referrer`. `style-src` is plain `'self'` with **no** `'unsafe-inline'`: all styling lives in `style.css` (there are no inline `<style>` blocks or `style="..."` attributes), and the JS-driven styling — e.g. the VU bar width — goes through the CSSOM (`element.style`), which CSP does not gate — the app is fully self-contained, so anything cross-origin is blocked. (If you ever load an external resource, or the WebTransport/WebSocket streams break on iOS Safari, widen `connect-src`/the relevant directive.) Separately, a router-wide middleware (`apply_no_store`) adds `Cache-Control: no-store` to any response that did **not** set its own caching policy, so dynamic API / `/ca` responses are never heuristically cached — the static assets keep their `no-cache` + ETag revalidation untouched (the same heuristic-caching lesson as item 4, applied to the dynamic responses the liveness/shutdown detection depends on).

---

## 🏗️ Core Boundary & Shared State Architecture

The crate is split into a library target (`src/lib.rs`) and host UI adapters (`src/main.rs` -> `src/app/mod.rs` for CLI, plus the workspace Tauri 2 crate under `src-tauri/`) to enforce the Core/UI boundary at compile time:

- **Public Core API (`src/lib.rs` → `pub mod core`):** `audio`, `server`, `tls`, and `update_check` remain crate-private implementation modules. All UI adapters (`src/app/mod.rs` and `src-tauri/`) interact exclusively through `quicmic::core`:
  - `src/core/runtime.rs`: `CoreConfig`, `CoreRuntime` (`start`, `handle`, `wait`, `shutdown`), and cloneable `CoreHandle` (`lifecycle`, `snapshot`, `subscribe_events`, `subscribe_lifecycle`, `update_settings`, `set_audio_level_enabled`, `recent_logs`, `request_shutdown`).
  - `src/core/events.rs`: UI-agnostic `Serialize` DTOs (`CoreLifecycle`, `ClientTransport`, `CoreSettings`, `CoreSettingsUpdate`, `CoreStats`, `AudioLevel`, `UpdateInfo`, `CoreLogLevel`, `CoreLogEntry`, `CoreSnapshot`, `CoreEvent`) and `noise_gate_db_to_linear` / `noise_gate_linear_to_db`.
  - `src/core/log_buffer.rs`: Bounded in-memory log ring buffer (`CoreLogBuffer`) and `tracing_subscriber::Layer` (`CoreLogLayer`) that forwards captured log entries as `CoreEvent::Log` while allowing a reopened UI to fetch recent history via `recent_logs`.
  - `src/core/network.rs`: LAN IP detection (`detect_lan_ip`, `parse_ip_arg`, `url_host`) and fake-ip / virtual-adapter filtering.
  - `src/core/config.rs`: Persistent YAML config (`ConfigStore`, `PersistentConfig`, `PersistentConfigPatch`, `CliOverrides`, `resolve_core_config`).
  - `src/core/i18n.rs`: Embedded domain-split localization (`I18nCatalog`, `Localizer`, `global_catalog`, `normalize_language_code`).
- **UI-independent lifecycle & optional VU metering:** Dropping UI event subscribers never affects `CoreRuntime`. Reopening a UI fetches a full point-in-time `CoreSnapshot` + `recent_logs(...)` and re-subscribes to `CoreEvent`. The 20 Hz `CoreEvent::AudioLevel` emitter sleeps on a `tokio::sync::Notify` at 0% CPU when disabled (`set_audio_level_enabled(false)`), allowing a hidden Tauri window/popover to pause VU updates with zero hot-path overhead.

### Persistent YAML Configuration (`src/core/config.rs`)
- **File Location:** Currently `%APPDATA%\QuicMic\config.yaml` on Windows (`resolve_windows_config_dir`) and `~/Library/Application Support/QuicMic/config.yaml` on macOS (`resolve_macos_config_dir`), overridable in CLI via `--config <PATH>` (`QUICMIC_CONFIG`). Parent directories are created automatically on `save()`. *(Planned Windows-only portable option: keep standard OS app-data paths for macOS and standard Windows installs, and auto-enable portable `<exe_dir>/user/config.yaml` on Windows when a sibling `user/` folder exists in the portable `.zip` distribution.)*
- **Schema (`schema_version: 1`):**
  - `appearance.glass_transparency` (`u8`, default `30`, valid `0..=100`): `0` = fully opaque, `100` = fully transparent (clears native backdrop in future Tauri shell). Stored and validated in Core without Tauri dependencies.
  - `appearance.language` (`String`, default `"en"`): normalized language code (`"en"` or `"ko"`, checked against `I18nCatalog`).
  - `audio.device` (`Option<String>`, default `None` -> platform default `"CABLE Input"` / `"BlackHole"`, rejects empty/whitespace strings).
  - `audio.noise_gate_db` (`f32`, default `-50.0`, valid `-100.0..=0.0`).
  - `audio.gain` (`f32`, default `1.0`, valid `0.1..=6.3` / `server::GAIN_MIN..=GAIN_MAX`).
  - `audio.latency_threshold_ms` (`u32`, default `150`, valid `50..=500` / `audio::LATENCY_THRESHOLD_{MIN,MAX}_MS`).
  - `network.port` (`u16`, default `8443`, valid `1..=65535`).
  - `network.bind_ip` (`Option<String>`, default `None` -> auto-detect LAN IP, validated via `parse_ip_arg`).
  - `network.enable_update_check` (`bool`, default `true`).
  - **Never persisted:** pairing PINs, session tokens, TLS private keys/certs, or `dump_certs`.
- **Precedence & Runtime Boundaries:** Built-in defaults < YAML (`config.yaml`) < explicit CLI flags (`CliOverrides` via `resolve_core_config`). All filesystem I/O stays in `ConfigStore` outside `run_core_supervisor` and audio/network hot paths.
- **Corruption Safety, Unknown Fields & Migration:** Missing `config.yaml` yields in-memory defaults without creating an unexpected file. Malformed YAML, invalid values, or unsupported `schema_version` (`0` or `> 1`) return explicit errors and **preserve the original file untouched**. Unknown keys are tolerated and logged (`unknown_fields`) for forward compatibility; `migrate_yaml_value_to` provides the loop for future step-by-step schema migrations. `ConfigStore::save()` writes to a unique sibling temp file, calls `sync_all()`, and atomically replaces `config.yaml` (`std::fs::rename` on macOS, `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH` on Windows).
- **Desktop Shell Access:** Call `ConfigStore::update_and_save(&current, &patch, Some(&core_handle))` (wired through Tauri's `update_config` command in `src-tauri/src/core_bridge.rs`). It validates the patch atomically, saves YAML first, updates runtime-mutable fields live (`glass_transparency`, `language`, `noise_gate_db`, `gain`, `latency_threshold_ms`), and returns `ConfigUpdateResult { config, restart_required, restart_fields }` flagging restart-only changes (`AudioDevice`, `NetworkPort`, `NetworkBindIp`, `UpdateCheck`). In `PersistentConfigPatch`, `device` and `bind_ip` use `deserialize_double_option` so omitted keys remain `None` (unchanged) while explicit JSON `null` values deserialize to `Some(None)` (reset to platform default / auto-detect LAN IP).

### Internationalization (`locales/` + `src/core/i18n.rs`)
- **Resource Layout:** Embedded domain-split flat JSON files under `locales/<lang>/<domain>.json` (`common`, `app`, `connection`, `audio`, `network`, `settings`, `errors`, `notifications`), loaded at runtime as `<domain>.<key>` via `rust-embed`. JSON avoids parser duplication (reuses `serde_json`), enforces strict key-value cleanliness, and exposes merged flat bundles cleanly to Tauri's `get_i18n_bundle` command.
- **Supported Languages & Fallback:** English (`en`, also `FALLBACK_LANGUAGE`) and Korean (`ko`). Missing keys in an active locale fall back to `en`, then safely to the key string itself without panicking. Subtags normalize cleanly (`ko-KR` -> `ko`). Key and `{placeholder}` parity between `en` and `ko` is enforced by unit tests.
- **Adding Another Language:** Create `locales/<code>/` containing matching `<domain>.json` files — `I18nCatalog` discovers it automatically via `LocaleAssets::iter()` without modifying Rust logic.
- **Runtime Switching:** `Localizer` holds the active language separately from disk storage (`CoreHandle::set_language`, `translate`, `translate_with`, `translation_bundle`), emitting `CoreEvent::LanguageChanged` + `AppearanceChanged` immediately without restarting Core. In `quicmic-desktop`, `CoreController::update_config` also updates the shell `Localizer` and notifies `TrayController::sync_language` so tray menu items re-translate live even when Core is stopped.

### Desktop Shell Architecture (Tauri v2, Direction B + Phase 3 Native UX)
- **Mixed Cargo Workspace:** Root `Cargo.toml` defines `[workspace]` with `members = [".", "src-tauri"]` and `default-members = ["."]`, keeping `cargo check`/`test`/`clippy` on root untouched while sharing one workspace `Cargo.lock`. Root `[package].exclude` excludes `src-tauri/` and `desktop-ui/` from `crates.io` publication, and `src-tauri/Cargo.toml` sets `publish = false` and `[package.metadata.dist] dist = false` so the CLI release pipeline stays isolated.
- **CoreController (`src-tauri/src/core_bridge.rs`):** Owns the restartable Direction B lifecycle (`CoreSlot::{Stopped, Running { core, bridge_cancel, bridge_task }, Failed}`) serialized by `tokio::sync::Mutex` (zero sync mutexes held across `.await`), `CoreHandle` read handle, persistent `ConfigStore`/`PersistentConfig`, `Localizer`, shared `CoreLogBuffer`, `window_visible` state, and atomic `ExitPhase` exit guard. When an active `CoreSlot::Running` exits unexpectedly on its own (`ManagedCore::is_stopped()`), subsequent `start_core` reaps the dead bridge task/Core cleanly before launching a new generation. `render_qr_svg` generates inline pairing QR SVGs via `qrcode` (already in the dependency tree; strips `<?xml ...?>` prolog).
- **Native Glassmorphism & OS Popover (`src-tauri/src/appearance.rs`):**
  - `apply_glass_transparency` dispatches onto the main thread (`run_on_main_thread`) and always clears prior vibrancy/backdrop layers before applying the target mode (`Opaque` / `RegularGlass` 1–69% / `ClearGlass` 70–99% / `FullyTransparent` 100%) so live slider previews never stack duplicate subviews. On macOS, `MACOS_MAX_GLASS_TRANSPARENCY = 90` (`effective_macos_transparency`) caps glass transparency at 90% so Liquid Glass (`apply_liquid_glass` with `apply_vibrancy` fallback) stays legible; on Windows, `apply_acrylic` (`DWMSBT_TRANSIENTWINDOW` on Win11 22523+, SWCA alpha on Win10) falls back to `apply_mica`.
  - On macOS (`ActivationPolicy::Accessory` in `main.rs`), `setup_macos_panel` converts `main` into `QuicMicPanel` (`NonactivatingPanel`, `PanelLevel::Status`, `CanJoinAllSpaces | FullScreenAuxiliary | Transient`) with `QuicMicPanelDelegate` hiding cleanly on `window_did_resign_key` and `window_should_close`. `anchor_popover_below_rect` / `tauri_plugin_positioner` (`Position::TrayBottomCenter`, constrained to monitor bounds) anchors beneath the menu bar tray icon, and `should_suppress_reopen_after_resign` (250 ms debounce) prevents tray-click reopen bounce right after resign-key dismissal.
- **Commands & Event Bridge (`src-tauri/src/{commands.rs,main.rs}`):**
  - **15 Tauri commands:** `start_core`, `stop_core`, `restart_core`, `exit_app`, `request_core_shutdown` (legacy alias for `stop_core`), `get_core_snapshot`, `get_recent_logs`, `list_audio_devices`, `get_qr_svg`, `get_config`, `update_config`, `get_i18n_bundle`, `set_vu_active`, `preview_glass_transparency`, `hide_window`.
  - **3 Shell events:** `quicmic://core-event` (`CoreEvent` stream; `LifecycleChanged` also updates `TrayController::sync_status`), `quicmic://status-changed` (`DesktopSnapshotResponse` on lifecycle transitions), and `quicmic://resync` (broadcast lag recovery). `ShellEventSink::on_appearance_changed` applies persisted glass updates live.
  - **Window & Exit Behavior:** Closing `main` intercepts `WindowEvent::CloseRequested`, hides the window to the tray via `appearance::hide_popover_window`, and pauses 20 Hz VU emission (`set_window_visible(false)`). `RunEvent::ExitRequested` and `exit_app` trigger `begin_exit_transition()` -> async `shutdown_for_exit()` -> `mark_ready_to_exit()` -> `app.exit(...)`, draining Core without blocking the main thread or looping.
- **Dynamic Tray (`src-tauri/src/tray.rs`):** Forwards every `TrayIconEvent` to `tauri_plugin_positioner::on_tray_event`, toggles the popover/floating window on left-click (`show_menu_on_left_click(false)`), and opens the localized context menu (`Show QuicMic`, `Hide UI`, dynamic `Start Server` / `Stop Server` toggle, `Restart Server`, `Exit QuicMic`) on right-click, updating enabled states and `en`/`ko` labels via `MenuItem::set_text` without recreating the tray icon.
- **Desktop Frontend (`desktop-ui/{index.html,style.css,app.js}`):** Compact frameless transparent `420×540` UI (`tauri.conf.json` `withGlobalTauri: true`, `decorations: false`, `transparent: true`, `macOSPrivateApi: true`, strict CSP without inline scripts/styles or `innerHTML`), kept completely separate from `web/`. Features a draggable top header (`data-tauri-drag-region`) with a Hide (`×`) button and instant `EN`/`KO` toggle, QR SVG (`DOMParser` + `document.importNode`), 20 Hz VU meter (`CSSOM`), Start/Stop/Restart buttons + restart-required banner (cleared once restarted), Settings form ordered **`Audio → Network → Appearance`** with live glass slider preview (`preview_glass_transparency`) and Reset restore, and a 200-entry Log viewer. Under `html.platform-macos`, the title/tagline are hidden and replaced by an enlarged status badge (`#core-status`), the glass slider caps at 90% with the `%` readout and hint hidden, and nested cards/boxes use higher background opacity for crisp Liquid Glass legibility.

Internally, server state is split into two layers to keep the transport layer decoupled from HTTP concerns:

```rust
StreamState {          // Shared between WebTransport + WebSocket + API + CoreHandle
    ring,              // Arc<RingBuffer>
    is_connected,      // Arc<AtomicBool>
    session_token,     // Arc<parking_lot::Mutex<Option<String>>>
    noise_gate,        // Arc<AtomicU32> (f32 bits)
    gain,              // Arc<AtomicU32> (f32 bits)
    latency_threshold, // Arc<AtomicU32> (milliseconds)
    packets_received,  // Arc<AtomicU64>
    packets_lost,      // Arc<AtomicU64>
    source_sample_rate,// Arc<AtomicU32>
    cancel_tx,         // tokio::sync::broadcast::Sender<()> (F5 handover + shutdown)
    is_shutdown,       // Arc<AtomicBool> (makes the HTTP API reply 503 while shutting down)
    device_ok,         // Arc<AtomicBool> (cleared while the output device is lost / rebuilding)
    audio_peak,        // Arc<AtomicU32> (lock-free peak accumulator for optional VU metering)
    audio_rms,         // Arc<AtomicU32> (lock-free f32 RMS bits for optional VU metering)
    active_transport,  // Arc<AtomicU8>  (0 = None, 1 = WebTransport, 2 = WebSocket)
    event_tx,          // Option<tokio::sync::broadcast::Sender<CoreEvent>>
}

AppState {             // HTTP-layer only (extends StreamState)
    stream: StreamState,
    tls_identity,
    pairing_pin,
    wt_port, lan_ip,
    pairing_throttle,  // Arc<Mutex<PairingThrottle>> (per-IP failed-attempt count + lockout deadline, auto-pruned)
    update_status,     // Arc<Mutex<Option<String>>> (latest newer GitHub release tag, if found)
}
```

- `parking_lot::Mutex` is used instead of `std::sync::Mutex` to avoid mutex poisoning panics and provide faster lock acquisition.
- All hot-path state (`noise_gate`, `gain`, stats counters, `audio_peak`, `audio_rms`, `active_transport`) uses lock-free atomics.

---

## ⚠️ Notes for Future Agents

1. **Compilation Environment (w64devkit / gnu).** The local toolchain is `x86_64-pc-windows-gnu` (w64devkit-style, not MSVC). Recent w64devkit builds (GCC 16.x) merge the unwinder into `libgcc.a` and no longer ship a separate `libgcc_eh.a`, yet Rust's `x86_64-pc-windows-gnu` target still passes `-lgcc_eh` to the linker — so a stock `cargo build` fails with `cannot find -lgcc_eh`. The fix is **local to the toolchain and intentionally not committed**: drop an *empty* `libgcc_eh.a` archive into one of the toolchain's own linker search directories (alongside the real `libgcc.a`; run `gcc -print-libgcc-file-name` to locate it). An empty archive — the 8-byte `!<arch>\n` header, e.g. `ar rcs "$(dirname "$(gcc -print-libgcc-file-name)")/libgcc_eh.a"` — is sufficient, because the actual unwinder symbols already resolve from `libgcc.a`; the stub exists only to satisfy the `-lgcc_eh` lookup and has **zero effect on the produced binary** (an empty archive cannot mask a genuinely missing symbol — the final link would still fail with `undefined reference`). Because the fix lives in the toolchain, the repository carries no machine-specific linker paths: there is deliberately **no in-repo `lib/` stub and no `.cargo/config.toml` rustflags block**, so the MSVC (Windows CI + release) and macOS targets never see any of this. Background: <https://github.com/skeeto/w64devkit/issues/52>. The README's "Build from source" section has the contributor-facing version. **Crypto backend:** the whole tree is pinned to the **`ring`** provider — `rustls` is pulled with `default-features = false, features = ["ring", ...]` and `axum-server` with `tls-rustls-no-provider` (we install the ring provider ourselves idempotently in `CoreRuntime::start`). This deliberately keeps `aws-lc-rs`/`aws-lc-sys` (which need a C compiler + NASM) out of the dependency graph, which matters most for this gnu toolchain. Do **not** re-add a default-featured `rustls`/`axum-server` (`tls-rustls`) — it would silently pull aws-lc-sys back in and reintroduce the C/NASM build burden. The trade-off is no post-quantum key exchange, which `ring` does not implement and a LAN self-signed setup does not need.
2. **Comment Style:** All code comments and documentation inside source code files (`.rs`, `.js`, `.toml`) must be written in **English**.
3. **Mutex Across Await Points:** In Rust async code, never hold a `std::sync::MutexGuard` (or `parking_lot::MutexGuard`) across an `.await` boundary. It makes the returned Future `!Send` and causes Axum's `Handler` compiler errors (`E0277`). Always drop the guard or run lock-dependent operations inside independent blocks.
4. **RingBuffer Safety:** The SPSC ring buffer uses `UnsafeCell` with `Acquire`/`Release` ordering. Only one producer and one consumer are allowed. Adding a second producer or consumer will cause data races. The `unsafe impl Send + Sync` is only valid under the SPSC contract.
5. **Atomic f32 Pattern:** Noise gate and gain are stored as `AtomicU32` using `f32::to_bits()` / `f32::from_bits()`. This avoids the need for `AtomicF32` (which doesn't exist in std). Always use this pattern for lock-free float sharing.
6. **Fetch Timeout Guard:** All client HTTP fetch requests use the `fetchWithTimeout` helper with a default 1000ms timeout. This prevents connection attempts from remaining "pending" indefinitely when the server is offline or unreachable on LAN.
7. **Liveness Detection Cadences:** The client watches for a vanished server at three rates, all driven by the 1s `updateStats` interval (see Disconnect Detection): every second while streaming (full `/api/stats` poll), every ~3 seconds while paired-but-idle on the main screen (lightweight `/api/stats` health check), and every ~3 seconds while in Eco Mode (lightweight check behind the black overlay). Any of them returns the user to the pairing screen when the server is gone. Do **not** rely on the WebTransport/WebSocket close event for this on iOS Safari — it arrives seconds late.
8. **Audio Module (`src/audio/`):** The audio subsystem is split by concern — `ring_buffer.rs` (lock-free SPSC ring), `processor.rs` (packet decode into the ring + lock-free peak/RMS via `decode_into_ring_with_level`; the noise gate and gain now live client-side), `output.rs` (device selection + resampler + cpal stream + the device-loss supervisor `spawn_output_supervisor`, which owns the `!Send` stream on its own thread, rebuilds it if the device drops, and notifies Core via an optional deduped `on_status_change` callback), and `mod.rs` (re-exports + `MAX_SAMPLE_RATE`). Each file keeps its own `#[cfg(test)]` unit tests next to the code (the idiomatic Rust layout): ring buffer (push/pop, wrap-around, overflow, underrun), the PCM decoder + peak/RMS calculation, and the resampler (unity-ratio passthrough, downsampling at a non-unity ratio, prebuffering, channel duplication). The resampler tests are an exact-behaviour safety net — keep them green when touching `write_data`/`ResamplerState`. `cargo test` runs them; CI gates on `cargo fmt --all -- --check`, `cargo check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, and the web JS syntax/unit checks (`scripts/test-web.mjs`), matching `scripts/verify.sh`. CI (`ci.yml`) **skips docs-only changes** via `paths-ignore` (markdown, `assets/`, issue templates, `.gitignore`) — a commit that also touches code still runs, and `web/` is intentionally not ignored (it's embedded). A `concurrency` group cancels superseded in-progress runs on the same ref.
9. **Server Module (`src/server/`):** All server-side networking lives here, split by concern — `state.rs` (`StreamState`, `AppState`, `PairingThrottle`, and the single-connection lifecycle: `acquire_connection_slot` + `ConnectionGuard`), `api.rs` (REST handlers + their request/response types), `websocket.rs` (the WebSocket fallback, which rides on the HTTP server, with 964-byte frame bounds and a 5s/15s Ping/Pong heartbeat using a pinned reusable timer), `webtransport.rs` (the WebTransport QUIC server — a *separate* server, not routed through Axum, bound to `lan_ip:port` with readiness reporting and `watch`-driven graceful close), `assets.rs` (hybrid static serving), and `mod.rs` (router, the 503-on-shutdown / same-origin / `no-store` middleware, HTTPS server using a pre-bound `TcpListener`, and re-exports). Both transports share `state.rs`. Public re-exports are `StreamState`, `AppState`, `PairingThrottle`, `build_router`, `run_https_server`, and `run_webtransport_server`; everything else is `pub(super)`/private to the module. **Auth surfaces:** `/api/pair` (PIN), then the session token on `/api/renew`, `/api/settings` POST, `/api/client-state`, `/ws`, and `/api/stats` (`/api/stats` reads it from the `X-Session-Token` header; the others from the body/query — `/api/client-state` *must* take it in the body, because `navigator.sendBeacon` cannot set headers), plus the WebTransport session path. A WebTransport session with an invalid/missing token is **explicitly rejected** (`session_request.forbidden()` → 403) and a slot-busy one with `too_many_requests()` → 429, tearing the connection down immediately instead of letting it linger to the QUIC idle timeout — there is intentionally **no per-IP accept rate-limiting** (the LAN trust model + QUIC address validation + the single-connection CAS are deemed sufficient).
10. **Startup Errors & the `core`/`app`/`main` Split:** `src/lib.rs` exposes only `pub mod core`, keeping `audio`, `server`, `tls`, and `update_check` crate-private. `src/main.rs` is a thin wrapper that calls `app::run()` (`src/app/mod.rs`); on any `Err` it prints the full error chain and, **if the app was launched by double-clicking** (`launched_by_double_click`, detected on Windows via `GetConsoleProcessList`), waits for Enter before exiting — so a freshly created console window doesn't vanish before the error can be read. `src/app/mod.rs` is the CLI terminal adapter (`clap`, `qr2term`, `println!`, `ctrl_c()`), while `src-tauri/` is the single-process Tauri 2 desktop shell adapter driving the same `quicmic::core` API (`CoreRuntime`, `CoreHandle`, `ConfigStore`, `Localizer`, `CoreLogBuffer`). Core itself has zero terminal/CLI/UI dependencies. Server startup failures (e.g. the HTTPS/WebTransport port already being in use) are detected via startup readiness channels inside `CoreRuntime::start` before returning `Ok`, cleaned up along with `audio_supervisor`, and propagated as fatal errors (CLI exits non-zero; desktop `CoreController` records `DesktopCoreStatus::Failed` + error message so the user can fix port/device settings and retry). Inputs are validated/clamped inside Core (`pin` must be exactly 6 digits, `glass_transparency` in `0..=100`, `language` supported by `I18nCatalog`, `noise_gate_db` is clamped to `[-100, 0]` and converted to linear, and `gain` / `latency_threshold_ms` are clamped/normalized to `server::GAIN_*` and `audio::normalize_latency_threshold`).
11. **Client-side Noise Gate (`web/worklet.js`):** The noise gate **and gain** run **client-side** on the audio thread (the AudioWorklet); the server applies no per-sample DSP (it just decodes packets into the ring and computes lock-free peak/RMS via `decode_into_ring_with_level`). The worklet's gate (same per-sample² threshold, 250ms hold) and only `postMessage`s packets that pass it, so during silence the client sends **nothing** (the phone's Wi-Fi radio idles — a real battery/heat win) and the main thread isn't woken; a throttled `{ level }` message still drives the VU meter to zero. Crucially, the sequence number is **only incremented for sent packets**, so the server's `LossTracker` sees a contiguous stream and never reports false loss. The threshold is pushed to the worklet via a `{ type: 'gate', threshold }` port message on stream start and whenever the dB slider changes (`sendGateToWorklet`). The server keeps no gate at all; it just decodes packets into the ring. An **onset look-ahead** prepends the last gated packet on a closed→open edge so a word's soft attack isn't clipped (the prepended packet takes the next sequence number, keeping the stream contiguous). The main thread also signals the worklet on mute (`{ type: 'mute' }`) so it skips all processing while muted, and drives a `.voice` glow on the mic ring from the packet flow as a gate-activity indicator. The gate decides on the **raw (pre-gain)** energy, so its threshold is independent of gain, while the VU `level` is measured **post-gain** (what is actually sent), so the meter follows the gain slider; each sent frame also carries a `clip` flag (any sample the gain pushed past full scale) that drives the red `.clip` flash on the mic ring. The structured port protocol (`gate` / `gain` / `mute` / `frame+level+clip` / `level`) is the extension point for any future audio-thread feature. Note: the worklet emits the **full wire frame** — a 4-byte header gap (`HEADER_BYTES`, kept 2-byte aligned for the PCM `Int16Array` view) followed by the Int16 PCM — and transfers it; the main thread only stamps the sequence number into the gap and sends the buffer as-is, so there is **no per-packet allocation or copy on the main thread** (the one unavoidable allocation is the worklet's frame buffer, which transfer detaches).
12. **Release pipeline (`cargo-dist`).** Multi-platform CLI release builds are managed by **`dist`** (cargo-dist), with `src-tauri/` marked `[package.metadata.dist] dist = false` and `Cargo.toml` excluding `src-tauri/` and `desktop-ui/` from the root crate tarball so the CLI release pipeline stays unaffected. `.github/workflows/release.yml` is **generated** — do **not** hand-edit it; change `dist-workspace.toml` and run `dist generate` (it will be clobbered otherwise). Config highlights: `installers = []` (we ship plain archives, no install scripts), `targets` covers **x86_64 + arm64 for Windows and macOS** — each built natively (cargo-dist picks current runners: `macos-15-intel` for x86_64-apple-darwin, and `[dist.github-custom-runners]` overrides pin arm64 Windows to `windows-11-arm` so it builds natively instead of cross-compiling via xwin, and arm64 macOS to `macos-15`, because dist 0.32's default `macos-14` was retired by GitHub — that job then never gets a runner ("The configuration 'macos-14-arm64-us-default' is not supported") and the whole release is skipped, as happened on the first v0.2.5 attempt). Runners are computed by `dist plan` at release time, so a runner override needs no `dist generate`; check the planned runners locally with `dist plan --output-format=json`. If a build job ever shows as *cancelled* with no runner and no steps, suspect a retired runner image first, and releases trigger on **pushing a `vX.Y.Z` git tag** (plus a `pull_request` plan-only check; no `workflow_dispatch`). The third-party license file is wired as a `[[dist.extra-artifacts]]` that runs `cargo about generate` (so it's attached to every release). Releasing: bump `version` in `Cargo.toml`, commit/push, then push the matching tag (`git tag v0.2.0 && git push origin v0.2.0`) — the tag, not the Cargo.toml commit, is what fires the release. **Changelog & release notes (`git-cliff`):** `CHANGELOG.md` is generated by git-cliff (`cliff.toml`) and **fully regenerated** each release (`git cliff --tag vX.Y.Z -o CHANGELOG.md`), so never hand-edit it — edits are wiped on the next run. The GitHub Release body is not written separately: dist copies the matching version section of `CHANGELOG.md`. Notes that commits can't express (e.g. `### Upgrade notes` for users who override `web/`) live in the **annotated tag's message**, which the `cliff.toml` body template renders under the version heading and git-cliff re-reads from the tag on every regeneration, so they persist. For a release with notes, write them to a scratch file **outside the repo**, then: `git cliff --tag vX.Y.Z --with-tag-message "$(cat notes.md)" -o CHANGELOG.md`, commit, and tag with the **same** text via `git tag -a vX.Y.Z --cleanup=verbatim -F notes.md` (`--cleanup=verbatim` is required: Git's default cleanup strips lines starting with `#`, i.e. every Markdown heading). Releases without notes keep using plain **lightweight** tags (`git tag vX.Y.Z`) — an annotated tag with any message (even `-m vX.Y.Z`) would show up in the changelog. The template emits nothing when there is no message, so output for note-less releases is byte-identical to the pre-notes template. It uses the built-in `GITHUB_TOKEN` (no PAT). The separate `ci.yml` still gates `fmt`/`clippy`/`test` on push/PR. `[profile.dist]` in `Cargo.toml` (added by `dist init`, `lto = "thin"`) is the release build profile cargo-dist uses. **crates.io:** dist has **no built-in crates.io publisher** (it ships binaries, not source packages), so the crate is published by a **custom publish job** — `.github/workflows/publish-crates.yml`, wired in via `publish-jobs = ["./publish-crates"]`. dist runs it at the publish stage with `needs: [plan, host]`, i.e. **after** the binaries are built and the GitHub Release exists, so a failed build never burns an immutable crates.io version (a published version can only be yanked, never replaced). It needs a `CARGO_REGISTRY_TOKEN` repo secret; dist passes `secrets: inherit` automatically. Adding or changing a publish job means re-running `dist generate`.
13. **Client WebTransport datagrams API (`web/app.js`):** Safari/iOS 26.4+ only implements the modern `transport.datagrams.createWritable()`; the legacy `writable` property is **never exposed** there and accessing it throws a `TypeError`, which made WebTransport silently fall back to WebSocket ~4ms after connecting (server log: `WebTransport client connected` → `connection closed by peer: 0`). Always feature-detect when acquiring the datagram writer — `createWritable()` first, legacy `writable` fallback (MDN BCD: `createWritable()` Safari 26.4+/Firefox 155+, legacy `writable` Chromium 97+/Firefox 114+).
