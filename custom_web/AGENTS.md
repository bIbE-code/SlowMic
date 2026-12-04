# SlowMic Custom Web Client — Functional & Protocol Specification (Agent Reference)

> **Scope & Boundary:** This document specifies **only functional requirements, DOM contracts, network/audio protocols, state machines, and non-negotiable invariants** for building custom SlowMic browser clients under `custom_web/<theme-name>/`.
> **No visual design rules are prescribed** (colors, typography, spacing, layout aesthetics, or theme styling are left entirely to the designer/user brief), except where minimal non-visual behavioral mechanisms (e.g., `[hidden]` visibility, overlay toggling, or CSP compliance) are required for features to function.

- Designer-oriented functional overview (Korean): [`README.md`](./README.md)
- Canonical reference implementation in this repository:
  - Client: [`../web/index.html`](../web/index.html), [`../web/app.js`](../web/app.js), [`../web/worklet.js`](../web/worklet.js)
  - Server: [`../src/server/mod.rs`](../src/server/mod.rs), [`../src/server/api.rs`](../src/server/api.rs), [`../src/server/assets.rs`](../src/server/assets.rs), [`../src/server/websocket.rs`](../src/server/websocket.rs), [`../src/server/webtransport.rs`](../src/server/webtransport.rs)
  - Automated client unit harness: [`../scripts/test-web.mjs`](../scripts/test-web.mjs)

---

## 1. Theme Packaging, Asset Serving & Security Constraints

### 1.1 Directory Layout & Override Precedence
- Each custom client lives in `custom_web/<theme-name>/`.
- To activate a theme, users copy its files into `<exe_dir>/web/` (or `./web/` when running via `cargo run`).
- Per `src/server/assets.rs`, every HTTP GET request resolves per file in strict order:
  1. `<exe_dir>/web/<path>`
  2. `./web/<path>`
  3. Compile-time embedded `web/<path>`
- `/` resolves to `index.html`.
- Path traversal (`..`) or non-normal path components return `404`.
- Static responses include auto-detected MIME type, content-derived `ETag`, `Cache-Control: no-cache`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and `X-Frame-Options: DENY`.

### 1.2 Content-Security-Policy (CSP) & Same-Origin Enforcement
`src/server/assets.rs` serves every static asset with this exact CSP header:

```text
default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; worker-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'
```

**Mandatory implementation rules:**
1. **Zero inline scripts/styles:** Do NOT use `<script>...</script>`, `<style>...</style>`, `style="..."` HTML attributes, `on*=` inline event attributes, or `innerHTML` injecting styles/scripts.
2. **Dynamic style mutations via CSSOM only:** Update runtime values (VU bar width, slider fill percentage) via `element.style.width = ...` or `element.style.setProperty('--fill', ...)`.
3. **Zero external network dependencies:** External CDNs, Google Fonts, external JS/CSS/images/SVGs are blocked by CSP and fail in offline LAN setups. Bundle any custom fonts, icons, or images locally inside `custom_web/<theme-name>/` (or use `data:` URIs for images/favicons).
4. **Same-origin requests only:** `reject_cross_origin` (`src/server/mod.rs`) rejects any request with an `Origin` authority different from the request `Host` / `:authority` with `403 Forbidden`. Always use relative URLs (`/api/...`, `/ws`) for HTTP/WS, and `serverInfo.lan_ip` + `serverInfo.wt_port` for WebTransport.

---

## 2. Two Supported Implementation Modes

Because SlowMic resolves static files individually (`<exe_dir>/web/` → embedded `web/`):

- **Mode A — Reuse default `web/app.js` and `web/worklet.js`:** Provide custom `index.html` and CSS files only (omit `app.js`/`worklet.js` to fall back to embedded copies, or copy them unchanged). Your HTML **MUST satisfy the complete 39-ID DOM Contract** in Section 3.
- **Mode B — Custom JS client:** Provide custom `index.html`, CSS, and `app.js` (and optionally `worklet.js`). You may restructure DOM IDs/markup freely, provided you implement **100% of the REST, WebTransport/WebSocket, AudioWorklet, Settings, Liveness, Reconnect, Eco Mode, and Recovery invariants** in Section 4.

---

## 3. Mode A Contract: Reusing Default `web/app.js`

`web/app.js` queries all 39 DOM elements eagerly at top-level load (`document.getElementById(...)`) without null guards. **Every ID below MUST exist in `index.html`.**

### 3.1 Required 39 DOM IDs

| ID | Expected Element / Attributes | Script Usage & Mutations in `web/app.js` |
| :--- | :--- | :--- |
| `pair-screen` | Container | `.classList.add('active')` / `.remove('active')` |
| `main-screen` | Container | `.classList.add('active')` / `.remove('active')` |
| `pin-input` | `<input type="tel" maxlength="6" inputmode="numeric" pattern="[0-9]{6}" required>` | `.focus()`, `.value`, `keydown` (`Enter`), `.classList.add/remove('error')`, `.disabled` |
| `pair-btn` | `<button>` | `click` listener, `.disabled`, `.textContent` (`'Connecting...'` / `'Connect'`) |
| `server-lost` | Container (`hidden` initially) | `.hidden = false` when server gone, `.hidden = true` when reachable |
| `reload-btn` | `<button>` | `click` listener calls `location.reload()` |
| `mic-btn` | `<button>` | `click` + pointer long-press (500 ms), `.classList.add/remove('active', 'muted')` |
| `mic-ring` | Element | `.classList.add/remove('active', 'muted', 'voice', 'clip')` |
| `mic-icon` | Element | `.textContent` set to `'🎙'`, `'⏹'`, or `'🔇'` |
| `mic-hint` | Text element | `.textContent` set to `'Tap to start streaming'`, `'Long press to mute'`, `'Long press to unmute'` |
| `status-badge` | Container | **Overwrites `.className`** directly to `'status-badge disconnected'`, `'status-badge connected'`, or `'status-badge muted'` |
| `status-text` | Text element | `.textContent` set to `'Idle'`, `'Streaming'`, `'Muted'`, `'Reconnecting...'` |
| `vu-bar` | Bar/fill element | `.style.width = "${level}%"` (`0%`..`100%`) |
| `vu-level` | Text element | `.textContent = "${Math.round(level)}%"` |
| `stat-transport` | Text element | `.textContent` (`'none'`, `'WebTransport'`, `'WebSocket'`) |
| `stat-ping` | Text element | `.textContent` (`"${ms} ms"` or `'—'`) |
| `stat-buffer` | Text element | `.textContent` (`"${buffer_ms} ms"` or `'—'`) |
| `stat-packets` | Text element | `.textContent` (formatted packets/s or `'0'`) |
| `stat-uptime` | Text element | `.textContent` (`MM:SS`, `HH:MM:SS`, or `'—'`) |
| `stat-loss` | Text element | `.textContent` (`"${loss_percent.toFixed(2)}%"` or `'—'`) |
| `toast` | Notification element | `.textContent = message`, `.classList.add/remove('show')` (3000 ms auto-hide) |
| `update-banner` | Container (`hidden` initially) | `.hidden = false` when `serverInfo.update_available`, `.hidden = true` on dismiss |
| `update-text` | Text element | `.textContent = "New version ${latest_version} available"` |
| `update-link` | `<a target="_blank" rel="noopener">` | `.href = serverInfo.releases_url || '#'` |
| `update-dismiss` | `<button>` | `click` listener hides banner & stores `localStorage.dismissedUpdate` |
| `power-save-btn` | `<button>` | `click` listener toggles Eco Mode |
| `power-save-overlay` | Full-screen overlay container | `.classList.add/remove('active', 'dimmed')`, `pointerdown` reveals controls |
| `exit-power-save-btn` | `<button>` | `click` listener exits Eco Mode |
| `settings-btn` | `<button>` | `click` listener toggles `settings-panel` |
| `settings-panel` | Container | `.classList.toggle('active')` |
| `ng-slider` | `<input type="range" min="-100" max="0" step="1" value="-50">` | `input`/`change` listeners, `.value`, CSSOM `--fill` (`0%`..`100%`) |
| `ng-value` | Text element | `.textContent` (`'Off'` when `-100`, else `"${db} dB"`) |
| `ng-reset` | `<button>` | `click` resets slider to `-50` (`'-50 dB'`) & syncs server |
| `gain-slider` | `<input type="range" min="25" max="300" step="5" value="100">` | `input`/`change` listeners, `.value`, CSSOM `--fill` (`0%`..`100%`) |
| `gain-value` | Text element | `.textContent` (`"${percent}%"`) |
| `gain-reset` | `<button>` | `click` resets slider to `100` (`'100%'`) & syncs server |
| `lr-slider` | `<input type="range" min="50" max="500" step="10" value="150">` | `input`/`change` listeners, `.value`, CSSOM `--fill` (`0%`..`100%`) |
| `lr-value` | Text element | `.textContent` (`"${ms} ms"`) |
| `lr-reset` | `<button>` | `click` resets slider to `150` (`'150 ms'`) & syncs server |

### 3.2 Mode A Functional CSS Pitfalls
Without prescribing any visual aesthetic, CSS used with `web/app.js` MUST honor these behavioral mechanics:
- **Preserve `[hidden]`:** Include `[hidden] { display: none !important; }` (or avoid overriding `display` on hidden elements) so `#server-lost` and `#update-banner` stay hidden when `.hidden = true`.
- **Do not rely on custom static classes on `#status-badge`:** `setConnected()` overwrites `statusBadge.className` wholesale with `'status-badge connected'`, `'status-badge disconnected'`, or `'status-badge muted'`.
- **Support state-toggle selectors:**
  - `.screen` vs `.screen.active` (only `.active` screen is shown)
  - `.settings-panel` vs `.settings-panel.active` (collapsed vs expanded)
  - `.power-save-overlay` vs `.power-save-overlay.active` vs `.power-save-overlay.dimmed` (hidden → shown → controls dimmed/non-interactive via `pointer-events: none` on content while overlay itself still receives `pointerdown`)
  - `.toast` vs `.toast.show`
  - `.pin-input.error`, `.mic-btn.active`, `.mic-btn.muted`, `.mic-ring.active`, `.mic-ring.muted`, `.mic-ring.voice`, `.mic-ring.clip`

---

## 4. Mode B Contract: Backend APIs, Audio Pipeline & Client State Machine

### 4.1 HTTP REST API Contract (`src/server/mod.rs`, `src/server/api.rs`)

All API responses carry `Cache-Control: no-store`. Once a graceful server shutdown begins (`is_shutdown == true`), `reject_during_shutdown` middleware intercepts **all** HTTP routes with `503 Service Unavailable` **before** authentication checks run.

| Method & Path | Auth | Request | Responses & Behavior |
| :--- | :--- | :--- | :--- |
| `GET /api/info` | Public | — | `200 JSON`: `{ cert_hash: string, wt_port: number, lan_ip: string, update_available: boolean, latest_version?: string, releases_url: string }`. `cert_hash` is base64-encoded SHA-256 of the ephemeral ECDSA P-256 DER cert. |
| `POST /api/pair` | Public (throttled) | `JSON { pin: string }` | `200 JSON`: `{ success: true, token: string }` (64-char hex token) or `{ success: false, token: null, error: "Incorrect PIN" }`.<br>`429 Too Many Requests`: `{ success: false, token: null, error: "Too many attempts. Try again in Ns." }` after 5 failed attempts from the same IP (30s lockout, 60s decay). |
| `POST /api/renew` | Body `token` | `JSON { token: string }` | `200 JSON`: `{ success: true, token: string }` or `{ success: false, token: null }`. Rotates token, broadcasts `cancel_tx` to drop any existing WT/WS stream, and sleeps `50 ms` for clean handover. |
| `GET /api/settings` | Public | — | `200 JSON`: `{ noise_gate: number, gain: number, latency_threshold: number }`. |
| `POST /api/settings` | Body `token` | `JSON { token: string, noise_gate?: number, gain?: number, latency_threshold?: number }` | `200 JSON`: clamped `SettingsResponse`. Server clamps `noise_gate` to `[0.0, 1.0]`, `gain` to `[0.1, 6.3]`, and `latency_threshold` via `0 -> 500` else clamp `[50, 500]`.<br>`401 Unauthorized` on missing/invalid token. |
| `GET /api/stats` | Header `X-Session-Token` | — | `200 JSON`: `{ packets_received: number, packets_lost: number, loss_percent: number, buffer_level: number, buffer_ms: number, buffer_capacity: number, connected: boolean, audio_device_ok: boolean }`.<br>`401 Unauthorized` on bad token; `503` if shutting down. |
| `POST /api/client-state` | Body `token` | `JSON { token: string, reason: string }` | `204 No Content` (or `401`). Recognized `reason` values: `'mic_lost'`, `'mic_interrupted'`, `'recovery_resume'`, `'recovery_reacquire'`, `'recovery_rebuild'`, `'audio_resumed'` (all others normalized to `'unspecified'`). Use `navigator.sendBeacon('/api/client-state', new Blob([payload], { type: 'application/json' }))` when `document.visibilityState === 'hidden'`. |
| `GET /ca` | Public | — | `200` (`application/x-x509-ca-cert`, `attachment; filename="slowmic-ca.cer"`): DER bytes of current self-signed cert. |

### 4.2 Audio Capture, AudioWorklet Protocol & Wire Format (`web/worklet.js`, `src/audio/`)

- **Capture constraints:**
  ```js
  { audio: { channelCount: 1, echoCancellation: false, noiseSuppression: false, autoGainControl: false } }
  ```
- **Audio graph:** `new AudioContext({ latencyHint: 'interactive' })` → `audioContext.audioWorklet.addModule('worklet.js')` → `new AudioWorkletNode(audioContext, 'mic-processor')`. Connect `source.connect(workletNode)` ONLY — **never** connect `workletNode` to `audioContext.destination` (avoids local echo/feedback).
- **Binary wire packet (`6..=964` bytes):**
  - Bytes `0..4`: Little-endian `u32` sequence number (wrapping at `2^32`, starting at `0` per stream start).
  - Bytes `4..`: Up to `480` little-endian `i16` mono PCM samples (`SAMPLES_PER_PACKET = 480`, `MAX_SAMPLES_PER_PACKET = 480`, `MAX_SAMPLE_RATE = 192000`).
- **Worklet `MessagePort` protocol (`worklet.js`):**
  - `main -> worklet`:
    - `{ type: 'gate', threshold }` (`threshold` = linear amplitude `0.0..1.0`, `0` disables gate)
    - `{ type: 'gain', value }` (`value` = linear multiplier `0.1..6.3`)
    - `{ type: 'mute', muted }` (boolean; resets gate onset/hold state)
  - `worklet -> main`:
    - Gate open: `{ frame: ArrayBuffer, level: number, clip?: boolean }` (`frame` transferred zero-copy; `level` is post-gain RMS scaled `Math.min(100, rms * 300)`; `clip` is `true` if any sample exceeded `[-1, 1]` after gain).
    - Gate closed (throttled every `5` packets ≈ `50 ms`): `{ level: number }`.
    - Muted heartbeat (every `100` packets ≈ `1 s`): `{ level: 0 }`. **Required** so the health monitor distinguishes "alive & muted" from "dead audio graph".
- **Worklet DSP semantics:**
  - Noise gate evaluates **pre-gain** raw energy (`sumSq >= Math.pow(linear * 32768, 2) * 480`), holds open for `0.25 s`, and prepends the previous gated packet as 1-packet onset look-ahead on `closed -> open` transitions.
  - Gain multiplies float samples before Int16 conversion and `[-1, 1]` clamping.

### 4.3 Transport Protocol (`src/server/webtransport.rs`, `src/server/websocket.rs`)

1. **Primary — WebTransport (QUIC/UDP):**
   - Check `'WebTransport' in window`.
   - URL: `https://${host}:${serverInfo.wt_port}/${sessionToken}?sr=${sampleRate}` (bracket IPv6 literal `host` with `[...]` when `serverInfo.lan_ip.includes(':')`).
   - Options: `{ serverCertificateHashes: [{ algorithm: 'sha-256', value: hashBytes.buffer }], allowPooling: false }` where `hashBytes` is `atob(serverInfo.cert_hash)`.
   - Handshake timeout: `1000 ms` against `transport.ready`. Always attach `transport.closed` handlers before awaiting `ready` to avoid unhandled rejections.
   - Writer acquisition (engine compatibility): feature-detect `typeof transport.datagrams.createWritable === 'function'` (Safari 26.4+, Firefox 155+) with fallback to `transport.datagrams.writable`, then `.getWriter()`.
   - Server rejections: `403` (invalid/missing token), `429` (single-client slot busy). Server tracks loss via 64-packet reorder-tolerant sliding window.
2. **Fallback — WebSocket (TCP):**
   - URL: `wss://${location.host}/ws?token=${sessionToken}&sr=${sampleRate}`.
   - `ws.binaryType = 'arraybuffer'`, `1000 ms` connect timeout.
   - Server rejections: `401` (invalid/missing token), `409` (single-client slot busy). Server sends Ping every `5 s` with `15 s` Pong timeout.
   - If `'WebTransport' in window` is true and fallback to WebSocket succeeded, show a one-time warning toast per stream advising the user to allow UDP on the WT port (`8443` / `serverInfo.wt_port`).

### 4.4 Settings Mapping & `localStorage` Persistence

- **Storage keys:**
  - `sessionToken`: current hex token string
  - `slowmic_settings`: JSON `{ noise_gate, gain, latency_threshold }` (fallback read from legacy key `quicmic_settings` if `slowmic_settings` absent)
  - `dismissedUpdate`: `latest_version` tag dismissed by user
- **Precedence:** Client `localStorage` is the source of truth if present (survives PC server restarts); push saved values via `POST /api/settings` after pairing, token renewal, and reconnect. Only fetch `GET /api/settings` on first run when no local settings exist.
- **Exact UI ↔ Server conversions:**
  - **Noise Gate:** UI `-100..0 dB` (step `1`, default `-50`; `-100` displays `'Off'`).
    `dbToNoiseGate(db) = db === -100 ? 0.0 : Math.pow(10, db / 20)`
    `noiseGateToDb(lin) = lin > 0 ? Math.round(20 * Math.log10(lin)) : -100`
  - **Gain (perceptual loudness):** UI `25..300%` (step `5`, default `100`).
    `GAIN_EXPONENT = Math.log2(10) / 2` (`~1.660964`)
    `percentToGain(pct) = Math.pow(pct / 100, GAIN_EXPONENT)`
    `gainToPercent(g)`: if `!(g > 0)` return `100`; else `clamp(Math.round((100 * Math.pow(g, 1 / GAIN_EXPONENT)) / 5) * 5, 25, 300)`.
  - **Latency Recovery:** UI `50..500 ms` (step `10`, default `150`, no `'Off'`). Legacy `0` maps to `500`; clamp `[50, 500]`.

### 4.5 Non-Negotiable Lifecycle, Liveness & Recovery Invariants

Any custom JS implementation **MUST** preserve these invariants:

1. **Startup & QR Pairing Priority:**
   - Fetch `GET /api/info` (`1000 ms` timeout, up to `3` attempts with `1000 ms` sleep).
   - Inspect `location.hash.slice(1)` first: if present, clear any stored `sessionToken`, strip hash via `history.replaceState(null, '', location.pathname)`, populate PIN, and auto-pair (`/^\d{6}$/`).
   - Otherwise, if `localStorage.sessionToken` exists, enter main screen immediately and call `POST /api/renew` + push settings; on failure, probe `isServerAlive()`.
2. **Never Inspect Transport Close Codes:**
   - iOS Safari frequently reports `1006` or opaque `transport.closed` rejections on graceful shutdowns. Funnel every unexpected WT/WS close into a single `onTransportClosed` → `isServerAlive()` (`GET /api/info` with `800 ms` timeout).
3. **Reload Lock on Server Exit vs In-Place Re-Pair:**
   - Because each server start generates a new self-signed TLS certificate, an unreachable/shutting-down server (`503` or `isServerAlive() === false`) makes in-page re-pairing impossible. Return to pairing screen with **PIN input and pair button disabled** and surface the **Reload** control (`location.reload()`).
   - If the server is alive (`200` on `/api/info`) and `/api/stats` or `/api/renew` returned `401`/failure (e.g., another device took the slot), return to pairing screen **unlocked** for in-place re-pairing.
4. **Stats Polling & Auto-Reconnect:**
   - Poll `GET /api/stats` (`X-Session-Token` header) every `1 s` while streaming (or every `~3 s` while idle with `sessionToken`, or in Eco Mode).
   - Measure `API RTT` around `/api/stats` using `performance.now()`.
   - Toast on `audio_device_ok` transitions only (`true -> false`: `'Audio device lost — recovering…'`; `false -> true`: `'Audio device recovered'`).
   - If streaming and `!isReconnecting && !isConnecting && !data.connected`, trigger `handleUnexpectedDisconnect()`.
   - Reconnect loop: max `5` attempts (`0, 1000, 2000, 3000, 4000 ms` delays): `renewToken()` → `connectTransport()` → verify `isAudioHealthy()` (run recovery if not) → `updateServerSettings()`. Abort early if `isServerAlive()` is false.
5. **Mic Health = `FLOW ∧ FLAGS`:**
   - `isAudioFlowing()`: `lastAudioFrameAt > 0 && Date.now() - lastAudioFrameAt < 4000` (updated on every worklet message, including silence & muted heartbeats).
   - `isAudioHealthy()`: `isAudioFlowing() && track?.readyState === 'live' && !track.muted && audioContext?.state === 'running'`.
   - **Never** treat silence / zero transmitted packets as mic failure (client noise gate suppresses silent packets).
6. **Backgrounding, OS Mute & 3-Rung Foreground Recovery Ladder:**
   - **Never** treat `visibilitychange -> hidden` as mic loss, and **never** call `navigator.mediaDevices.getUserMedia` while `document.visibilityState !== 'visible'`.
   - If `track.muted` (e.g., active phone call), report `'mic_interrupted'` once and **wait** for `track.onunmute` (which may call `audioContext.resume()` even while backgrounded).
   - On `visibilitychange -> visible`: re-acquire Wake Lock if Eco Mode active, check flags and `waitForAudioFrame(1500)`; if unhealthy, run `handleAudioInterruption('mic_interrupted')`.
   - On `track.onended`, run `handleAudioInterruption('mic_lost')`.
   - Unhealthy non-muted tracks get a `5000 ms` grace period (`UNHEALTHY_GRACE_MS`) on the 1s tick before starting recovery; foreground warning to `/api/client-state` is delayed `700 ms` (`INTERRUPTION_WARN_DELAY_MS`) so sub-700 ms recoveries stay quiet.
   - Foreground recovery ladder (each rung verified by `waitForAudioFrame(isMuted ? 1500 : 400) && isAudioHealthy()`):
     1. Rung 1 (`recovery_resume`): `audioContext.resume()` (only if `track.readyState === 'live'`).
     2. Rung 2 (`recovery_reacquire`): stop old tracks, `getUserMedia(MIC_CONSTRAINTS)`, re-attach handlers, re-wire `MediaStreamSource` into existing `workletNode`.
     3. Rung 3 (`recovery_rebuild`): `teardownAudioGraph()` + full `setupAudioGraph()`.
   - On success: report `'audio_resumed'`. If all 3 rungs fail: `stopStreaming()` + show toast (never leave user in "connected but silent" state).
7. **Concurrency & Cancellation Guards:**
   - Use a monotonic `streamGeneration` counter + `isStarting`, `isConnecting`, `isReconnecting`, `audioRecovering` flags so `stopStreaming()` or rapid double-taps immediately invalidate in-flight `getUserMedia`, `addModule`, `renewToken`, WebTransport/WebSocket handshakes, and recovery rungs, cleaning up uncommitted `MediaStream` tracks and `AudioContext` instances in `finally`.
8. **Eco Mode & Wake Lock:**
   - Acquire `navigator.wakeLock.request('screen')` on enter and re-acquire on `visibilitychange -> visible`.
   - Hide Eco overlay controls after `4000 ms` inactivity (`dimmed`); reveal on `pointerdown` and restart timer.
   - Pause VU updates and 1s stats UI updates during Eco Mode while keeping `~3 s` `GET /api/stats` liveness checks.
   - Automatically exit Eco Mode and release Wake Lock on `stopStreaming()` or `returnToPairing()`.

---

## 5. Verification Checklist for Agents

Before finishing any custom web client under `custom_web/<theme-name>/`:

1. **CSP & Offline Audit:** Confirm zero matches for inline `<script>`, `<style>`, `style=`, `on[a-z]+=`, or external `http://` / `https://` asset URLs in HTML/CSS/JS.
2. **JS Syntax Check:** Run `node --check` on every `.js` file inside `custom_web/<theme-name>/`.
3. **Mode A DOM Audit (if reusing `web/app.js`):** Verify all 39 DOM IDs from Section 3.1 exist in `index.html`, slider `min`/`max`/`step` attributes match (`-100..0 step 1`, `25..300 step 5`, `50..500 step 10`), and `[hidden]` is not overridden by CSS display rules.
4. **Functional Coverage Audit (if writing custom JS):** Verify QR hash pairing, 6-digit validation & lockout display, `503` reload lock vs `401` in-place re-pair, WebTransport → WebSocket fallback, mute + VU + voice/clip states, all 3 settings + resets + `localStorage` persistence, Eco Mode (Wake Lock + 4s dim + 3s liveness), and 3-rung mic recovery.
5. **Compatibility Check:** Confirm the main repo's `./scripts/verify.sh` remains unaffected and no unintended files outside `custom_web/` were modified.
