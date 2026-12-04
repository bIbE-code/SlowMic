/**
 * SlowMic Monoton Client — Streams microphone audio to the PC server.
 *
 * Transport priority:
 *   1. WebTransport (unreliable datagrams over QUIC/UDP)
 *   2. WebSocket   (reliable binary frames over TCP — fallback)
 *
 * Audio pipeline:
 *   getUserMedia -> AudioWorklet -> PCM Int16 -> Transport -> Server
 *                \-> AnalyserNode -> Dot-Matrix Spectrum Canvas
 */

// ── State ─────────────────────────────────────────────────────────────
let serverInfo = null;
let sessionToken = null;
let transport = null;
let ws = null;
let datagramWriter = null;
let audioContext = null;
let micStream = null;
let micSource = null;
let workletNode = null;
let analyserNode = null;
let sequenceNumber = 0;
let isStarting = false;
let streamGeneration = 0;
let isStreaming = false;
let isMuted = false;
let isReconnecting = false;
let isConnecting = false;
let wasLongPressed = false;
let transportType = 'none';
let wtFallbackNotified = false;
let isPowerSaveActive = false;
let lastVuUpdateTime = 0;
let wakeLock = null;
let ecoDimTimer = null;
let voiceTimeout = null;
let clipTimeout = null;
let toastTimer = null;
let isClipping = false;

// Auto-reconnect
let reconnectAttempts = 0;
const MAX_RECONNECT_ATTEMPTS = 5;

const AUDIO_STALL_MS = 4000;
const UNHEALTHY_GRACE_MS = 5000;
const INTERRUPTION_WARN_DELAY_MS = 700;

// Stats & audio health
let packetsInWindow = 0;
let lastPacketRateAt = 0;
let startTime = 0;
let healthCheckTicks = 0;
let ecoHealthTicks = 0;
let lastAudioOk = true;
let lastAudioFrameAt = 0;
const audioFrameWaiters = new Set();
let audioRecovering = false;
let interruptionNotified = false;
let unhealthySince = 0;

// Scroll-docking layout metrics & detent state
let layoutHeroH = 480;
let layoutDockH = 108;
let layoutStageDelta = 372;
let layoutTravel = 744;
let scrollRafPending = false;
let isCompactStage = false;
let isTelemetryExpanded = false;
let settledZone = 'hero';
let scrollSettleTimer = null;
let scrollUnlockTimer = null;
let isProgrammaticScroll = false;
let isPointerTouching = false;

// Dot-matrix spectrum & VU state (zero per-frame heap allocation)
const SPECTRUM_MAX_COLS = 160;
const SPECTRUM_FPS_MS = 33; // ~30 fps cap
const spectrumFreqData = new Uint8Array(1024);
const spectrumEnergy = new Float32Array(SPECTRUM_MAX_COLS);
const spectrumPeaks = new Float32Array(SPECTRUM_MAX_COLS);
const spectrumHoldTicks = new Uint8Array(SPECTRUM_MAX_COLS);
let spectrumRafId = 0;
let lastSpectrumDrawAt = 0;
let spectrumPhase = 0;
let spectrumCtx = null;
let vuCtx = null;
let currentVuLevel = 0;
let smoothedVuLevel = 0;

// ── DOM References ────────────────────────────────────────────────────
const pairScreen = document.getElementById('pair-screen');
const mainScreen = document.getElementById('main-screen');
const pinInput = document.getElementById('pin-input');
const pairBtn = document.getElementById('pair-btn');
const serverLost = document.getElementById('server-lost');
const reloadBtn = document.getElementById('reload-btn');

const topBar = document.getElementById('top-bar');
const liveStage = document.getElementById('live-stage');
const micBtn = document.getElementById('mic-btn');

const vuViewport = document.getElementById('vu-viewport');
const vuCanvas = document.getElementById('vu-canvas');
const vuLevel = document.getElementById('vu-level');
const spectrumViewport = document.getElementById('spectrum-viewport');
const spectrumCanvas = document.getElementById('spectrum-canvas');

const telemetrySection = document.getElementById('telemetry-section');
const telemetryPrimary = document.getElementById('telemetry-primary');
const statTransport = document.getElementById('stat-transport');
const statPing = document.getElementById('stat-ping');
const statBuffer = document.getElementById('stat-buffer');
const statPackets = document.getElementById('stat-packets');
const statUptime = document.getElementById('stat-uptime');
const statLoss = document.getElementById('stat-loss');

const toast = document.getElementById('toast');
const updateBanner = document.getElementById('update-banner');
const updateText = document.getElementById('update-text');
const updateLink = document.getElementById('update-link');
const updateDismiss = document.getElementById('update-dismiss');
const powerSaveBtn = document.getElementById('power-save-btn');
const powerSaveOverlay = document.getElementById('power-save-overlay');
const exitPowerSaveBtn = document.getElementById('exit-power-save-btn');
const fullscreenBtn = document.getElementById('fullscreen-btn');

// Settings UI
const ngSlider = document.getElementById('ng-slider');
const ngValue = document.getElementById('ng-value');
const ngReset = document.getElementById('ng-reset');
const gainSlider = document.getElementById('gain-slider');
const gainValue = document.getElementById('gain-value');
const gainReset = document.getElementById('gain-reset');
const lrSlider = document.getElementById('lr-slider');
const lrValue = document.getElementById('lr-value');
const lrReset = document.getElementById('lr-reset');

// ── Generic Helpers ───────────────────────────────────────────────────

const STREAM_CANCELLED = Symbol('stream-cancelled');

function createStreamCancelledError() {
    const err = new Error('Stream cancelled');
    err[STREAM_CANCELLED] = true;
    return err;
}

function isStreamCancelledError(err) {
    return !!(err && err[STREAM_CANCELLED]);
}

function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
}

async function fetchWithTimeout(url, options = {}, timeout = 1000) {
    const controller = new AbortController();
    const timeoutId = setTimeout(() => controller.abort(), timeout);
    try {
        return await fetch(url, { ...options, signal: controller.signal });
    } finally {
        clearTimeout(timeoutId);
    }
}

async function isServerAlive() {
    try {
        const resp = await fetchWithTimeout('/api/info', {}, 800);
        return resp.ok;
    } catch (e) {
        return false;
    }
}

// ── Initialization ────────────────────────────────────────────────────

const INFO_FETCH_ATTEMPTS = 3;

async function init() {
    spectrumCtx = spectrumCanvas.getContext('2d', { alpha: false });
    vuCtx = vuCanvas.getContext('2d', { alpha: false });
    initFullscreenController();
    initScrollDocking();

    for (let attempt = 1; ; attempt++) {
        try {
            const resp = await fetchWithTimeout('/api/info');
            serverInfo = await resp.json();
            break;
        } catch (e) {
            if (attempt >= INFO_FETCH_ATTEMPTS) {
                showToast('Cannot reach server');
                return;
            }
            showToast(`Cannot reach server (${attempt}/${INFO_FETCH_ATTEMPTS})`);
            await sleep(1000);
        }
    }

    pinInput.focus();

    pinInput.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') doPair();
        pinInput.classList.remove('error');
    });

    pairBtn.addEventListener('click', doPair);
    reloadBtn.addEventListener('click', () => location.reload());
    updateDismiss.addEventListener('click', () => {
        updateBanner.hidden = true;
        if (serverInfo && serverInfo.latest_version) {
            localStorage.setItem('dismissedUpdate', serverInfo.latest_version);
        }
    });
    maybeShowUpdateBanner();

    micBtn.addEventListener('click', toggleMic);
    powerSaveBtn.addEventListener('click', togglePowerSave);
    exitPowerSaveBtn.addEventListener('click', togglePowerSave);
    powerSaveOverlay.addEventListener('pointerdown', () => {
        if (isPowerSaveActive) revealEcoControls();
    });

    // Long-press mic button for mute toggle (500ms)
    let muteTimer = null;
    micBtn.addEventListener('pointerdown', () => {
        wasLongPressed = false;
        muteTimer = setTimeout(() => {
            if (isStreaming) {
                toggleMute();
                wasLongPressed = true;
                if (navigator.vibrate) {
                    navigator.vibrate(50);
                }
            }
            muteTimer = null;
        }, 500);
    });
    const cancelMuteTimer = () => {
        if (muteTimer) {
            clearTimeout(muteTimer);
            muteTimer = null;
        }
    };
    micBtn.addEventListener('pointerup', cancelMuteTimer);
    micBtn.addEventListener('pointerleave', cancelMuteTimer);
    micBtn.addEventListener('pointercancel', cancelMuteTimer);

    // Settings controls
    ngSlider.addEventListener('input', () => {
        const dbVal = parseInt(ngSlider.value, 10);
        ngValue.textContent = dbVal === -100 ? 'Off' : `${dbVal} dB`;
    });
    ngSlider.addEventListener('change', updateServerSettings);
    ngReset.addEventListener('click', () => {
        ngSlider.value = -50;
        ngValue.textContent = '-50 dB';
        updateSliderFill(ngSlider);
        updateServerSettings();
    });

    gainSlider.addEventListener('input', () => {
        gainValue.textContent = `${parseInt(gainSlider.value, 10)}%`;
    });
    gainSlider.addEventListener('change', updateServerSettings);
    gainReset.addEventListener('click', () => {
        gainSlider.value = GAIN_PERCENT_DEFAULT;
        gainValue.textContent = `${GAIN_PERCENT_DEFAULT}%`;
        updateSliderFill(gainSlider);
        updateServerSettings();
    });

    lrSlider.addEventListener('input', () => {
        lrValue.textContent = `${parseInt(lrSlider.value, 10)} ms`;
    });
    lrSlider.addEventListener('change', updateServerSettings);
    lrReset.addEventListener('click', () => {
        lrSlider.value = LATENCY_THRESHOLD_DEFAULT_MS;
        lrValue.textContent = `${LATENCY_THRESHOLD_DEFAULT_MS} ms`;
        updateSliderFill(lrSlider);
        updateServerSettings();
    });

    for (const slider of [ngSlider, gainSlider, lrSlider]) {
        slider.addEventListener('input', () => updateSliderFill(slider));
        updateSliderFill(slider);
    }

    // Desktop keyboard shortcuts on main screen
    document.addEventListener('keydown', (e) => {
        if (!mainScreen.classList.contains('active')) return;
        const tag = document.activeElement && document.activeElement.tagName;
        if (tag === 'INPUT' || tag === 'TEXTAREA') return;

        if (e.code === 'Space') {
            e.preventDefault();
            toggleMic();
        } else if ((e.key === 'm' || e.key === 'M') && isStreaming) {
            e.preventDefault();
            toggleMute();
        } else if (e.key === 'e' || e.key === 'E') {
            e.preventDefault();
            togglePowerSave();
        } else if (e.key === 'f' || e.key === 'F') {
            e.preventDefault();
            toggleFullscreen();
        }
    });

    loadSettings();
    setInterval(updateStats, 1000);

    // QR code pairing: URL hash takes priority
    const hash = location.hash.slice(1);
    if (hash && hash.length >= 1) {
        localStorage.removeItem('sessionToken');
        sessionToken = null;
        pinInput.value = hash;
        history.replaceState(null, '', location.pathname);
        setTimeout(doPair, 300);
    } else {
        const storedToken = localStorage.getItem('sessionToken');
        if (storedToken) {
            sessionToken = storedToken;
            enterMainScreen();
            renewSessionToken();
        }
    }

    document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible') {
            onPageVisible();
            if (mainScreen.classList.contains('active') && !isPowerSaveActive) {
                startSpectrumLoop();
            }
        } else {
            stopSpectrumLoop();
        }
    });
}

function enterMainScreen() {
    pairScreen.classList.remove('active');
    mainScreen.classList.add('active');
    settledZone = 'hero';
    if (typeof window.scrollTo === 'function') window.scrollTo(0, 0);
    syncVisualState();
    requestAnimationFrame(() => {
        updateLayoutMetrics();
        resizeSpectrumCanvas();
        drawSpectrumStatic();
    });
}

async function onPageVisible() {
    if (isPowerSaveActive && !wakeLock) acquireWakeLock();
    if (!isStreaming || audioRecovering) return;

    const visibleGen = streamGeneration;
    const track = micStream && micStream.getAudioTracks()[0];
    const flagsOk = !!track && track.readyState === 'live' && !track.muted
        && !!audioContext && audioContext.state === 'running';

    if (!flagsOk) {
        await handleAudioInterruption('mic_interrupted');
        return;
    }

    const gotFrame = await waitForAudioFrame(1500);
    if (!isStreaming || audioRecovering || visibleGen !== streamGeneration) return;
    if (!gotFrame) {
        await handleAudioInterruption('mic_interrupted');
        return;
    }

    if (!isReconnecting) fetchServerStats();
}

async function renewSessionToken() {
    if (!sessionToken) return;
    try {
        const renewed = await renewToken();
        if (renewed) {
            updateServerSettings();
        } else {
            const gone = !(await isServerAlive());
            returnToPairing(gone ? 'Server closed' : 'Session expired. Pair again.', gone);
        }
    } catch (e) {
        console.warn('[init] failed to renew session token:', e);
        returnToPairing('Server closed', true);
    }
}

function returnToPairing(reason, serverGone = false) {
    console.warn('[pairing] returning to pairing screen:', reason, serverGone ? '(server gone)' : '');
    if (isStreaming || isStarting) {
        stopStreaming();
    }
    if (isPowerSaveActive) {
        isPowerSaveActive = false;
        if (ecoDimTimer) {
            clearTimeout(ecoDimTimer);
            ecoDimTimer = null;
        }
        powerSaveOverlay.classList.remove('active');
        powerSaveOverlay.classList.remove('dimmed');
        if (powerSaveOverlay.setAttribute) powerSaveOverlay.setAttribute('aria-hidden', 'true');
        releaseWakeLock();
    }
    stopSpectrumLoop();
    localStorage.removeItem('sessionToken');
    sessionToken = null;
    mainScreen.classList.remove('active');
    pairScreen.classList.add('active');
    if (typeof window.scrollTo === 'function') window.scrollTo(0, 0);

    if (serverGone) {
        pinInput.value = '';
        pinInput.disabled = true;
        pairBtn.disabled = true;
        serverLost.hidden = false;
    } else {
        pinInput.disabled = false;
        pairBtn.disabled = false;
        serverLost.hidden = true;
        pinInput.value = '';
        pinInput.focus();
    }

    if (reason) {
        showToast(reason);
    }
}

// ── Fullscreen Controller ─────────────────────────────────────────────

function getFullscreenElement() {
    return document.fullscreenElement || document.webkitFullscreenElement || null;
}

function isFullscreenSupported() {
    const el = document.documentElement;
    return !!(el.requestFullscreen || el.webkitRequestFullscreen);
}

function syncFullscreenButton() {
    const active = !!getFullscreenElement();
    fullscreenBtn.classList.toggle('is-fullscreen', active);
    fullscreenBtn.setAttribute('aria-pressed', active ? 'true' : 'false');
    const label = fullscreenBtn.querySelector('.fs-label');
    if (label) {
        label.textContent = active ? 'Exit' : 'Fullscreen';
    }
}

async function toggleFullscreen() {
    if (!isFullscreenSupported()) return;
    try {
        if (getFullscreenElement()) {
            if (document.exitFullscreen) {
                await document.exitFullscreen();
            } else if (document.webkitExitFullscreen) {
                document.webkitExitFullscreen();
            }
        } else {
            const el = document.documentElement;
            if (el.requestFullscreen) {
                await el.requestFullscreen();
            } else if (el.webkitRequestFullscreen) {
                el.webkitRequestFullscreen();
            }
        }
    } catch (e) {
        showToast('Fullscreen unavailable');
    }
}

function initFullscreenController() {
    if (!isFullscreenSupported()) {
        fullscreenBtn.hidden = true;
        return;
    }
    fullscreenBtn.addEventListener('click', toggleFullscreen);
    document.addEventListener('fullscreenchange', () => {
        syncFullscreenButton();
        requestAnimationFrame(() => {
            updateLayoutMetrics();
            resizeSpectrumCanvas();
        });
    });
    document.addEventListener('webkitfullscreenchange', () => {
        syncFullscreenButton();
        requestAnimationFrame(() => {
            updateLayoutMetrics();
            resizeSpectrumCanvas();
        });
    });
    syncFullscreenButton();
}

// ── Scroll-Synced Layout & Docking ────────────────────────────────────

function updateLayoutMetrics() {
    if (!mainScreen.classList.contains('active')) return;
    const topH = topBar ? topBar.offsetHeight : 56;
    const stripH = telemetryPrimary ? telemetryPrimary.offsetHeight + 32 : 76;
    const narrow = window.innerWidth <= 767;
    layoutDockH = narrow ? 88 : 108;
    layoutHeroH = Math.max(narrow ? 280 : 300, window.innerHeight - topH - stripH);
    layoutStageDelta = Math.max(100, layoutHeroH - layoutDockH);
    layoutTravel = layoutStageDelta * 2;

    mainScreen.style.setProperty('--top-bar-total-h', `${topH}px`);
    mainScreen.style.setProperty('--hero-h', `${layoutHeroH}px`);
    mainScreen.style.setProperty('--dock-h', `${layoutDockH}px`);
    mainScreen.style.setProperty('--spacer-h', `${layoutDockH + layoutTravel}px`);

    syncScrollDock();
}

function syncScrollDock() {
    const scrollY = Math.max(0, window.scrollY || window.pageYOffset || 0);
    const p = layoutTravel > 0 ? Math.min(1, scrollY / layoutTravel) : 0;
    const stageH = layoutHeroH - layoutStageDelta * p;
    const deckOffset = -layoutStageDelta * (1 - p);

    mainScreen.style.setProperty('--stage-h', `${stageH.toFixed(1)}px`);
    mainScreen.style.setProperty('--deck-offset', `${deckOffset.toFixed(1)}px`);
    mainScreen.style.setProperty('--dock-p', p.toFixed(3));

    if (!isCompactStage && p >= 0.48) {
        isCompactStage = true;
        liveStage.classList.add('is-compact');
    } else if (isCompactStage && p <= 0.40) {
        isCompactStage = false;
        liveStage.classList.remove('is-compact');
    }

    if (!isTelemetryExpanded && p >= 0.34) {
        isTelemetryExpanded = true;
        telemetrySection.classList.add('is-expanded');
    } else if (isTelemetryExpanded && p <= 0.26) {
        isTelemetryExpanded = false;
        telemetrySection.classList.remove('is-expanded');
    }

    if (!spectrumRafId && mainScreen.classList.contains('active') && !isPowerSaveActive) {
        drawSpectrumStatic();
    }
}

function smoothSnapTo(targetY) {
    if (scrollUnlockTimer) clearTimeout(scrollUnlockTimer);
    isProgrammaticScroll = true;
    if (typeof window.scrollTo === 'function') {
        window.scrollTo({ top: targetY, behavior: 'smooth' });
    }
    scrollUnlockTimer = setTimeout(() => {
        isProgrammaticScroll = false;
        scrollUnlockTimer = null;
    }, 680);
}

function settleScrollDetent() {
    if (!mainScreen.classList.contains('active') || isPointerTouching || isProgrammaticScroll) return;
    const scrollY = Math.max(0, window.scrollY || window.pageYOffset || 0);
    if (scrollY <= 2) {
        settledZone = 'hero';
        return;
    }
    if (scrollY >= layoutTravel - 2) {
        settledZone = 'settings';
        return;
    }

    const p = layoutTravel > 0 ? scrollY / layoutTravel : 0;
    if (settledZone === 'hero') {
        if (p >= 0.34) {
            settledZone = 'settings';
            smoothSnapTo(layoutTravel);
        } else {
            smoothSnapTo(0);
        }
    } else {
        if (p <= 0.66) {
            settledZone = 'hero';
            smoothSnapTo(0);
        } else {
            smoothSnapTo(layoutTravel);
        }
    }
}

function scheduleScrollSettle() {
    if (scrollSettleTimer) clearTimeout(scrollSettleTimer);
    scrollSettleTimer = setTimeout(() => {
        scrollSettleTimer = null;
        settleScrollDetent();
    }, 135);
}

function initScrollDocking() {
    let resizeTimer = null;

    window.addEventListener('touchstart', () => {
        isPointerTouching = true;
        isProgrammaticScroll = false;
        if (scrollSettleTimer) {
            clearTimeout(scrollSettleTimer);
            scrollSettleTimer = null;
        }
    }, { passive: true });

    const endTouch = () => {
        isPointerTouching = false;
        scheduleScrollSettle();
    };
    window.addEventListener('touchend', endTouch, { passive: true });
    window.addEventListener('touchcancel', endTouch, { passive: true });

    window.addEventListener('wheel', () => {
        isProgrammaticScroll = false;
        if (scrollUnlockTimer) {
            clearTimeout(scrollUnlockTimer);
            scrollUnlockTimer = null;
        }
    }, { passive: true });

    window.addEventListener('scroll', () => {
        if (!mainScreen.classList.contains('active')) return;
        if (!isProgrammaticScroll && !isPointerTouching) {
            scheduleScrollSettle();
        }
        if (scrollRafPending) return;
        scrollRafPending = true;
        requestAnimationFrame(() => {
            scrollRafPending = false;
            syncScrollDock();
        });
    }, { passive: true });

    const handleResize = () => {
        if (resizeTimer) clearTimeout(resizeTimer);
        resizeTimer = setTimeout(() => {
            resizeTimer = null;
            updateLayoutMetrics();
            resizeSpectrumCanvas();
            drawSpectrumStatic();
        }, 90);
    };
    window.addEventListener('resize', handleResize);
    window.addEventListener('orientationchange', handleResize);
}

// ── Dot-Noise Matrix Audio Spectrum & Dotted VU ───────────────────────

function resizeSpectrumCanvas() {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);

    if (spectrumCanvas && spectrumViewport) {
        const cssW = Math.max(120, spectrumViewport.clientWidth);
        const cssH = Math.max(120, Math.round(layoutHeroH - 68));

        spectrumCanvas.style.setProperty('--canvas-h', `${cssH}px`);
        const targetW = Math.round(cssW * dpr);
        const targetH = Math.round(cssH * dpr);
        if (spectrumCanvas.width !== targetW || spectrumCanvas.height !== targetH) {
            spectrumCanvas.width = targetW;
            spectrumCanvas.height = targetH;
        }
        if (spectrumCtx) {
            spectrumCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
        }
    }

    if (vuCanvas && vuViewport) {
        const vuW = Math.max(80, vuViewport.clientWidth);
        const vuH = Math.max(10, vuViewport.clientHeight || 12);
        const targetVuW = Math.round(vuW * dpr);
        const targetVuH = Math.round(vuH * dpr);
        if (vuCanvas.width !== targetVuW || vuCanvas.height !== targetVuH) {
            vuCanvas.width = targetVuW;
            vuCanvas.height = targetVuH;
        }
        if (vuCtx) {
            vuCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
        }
    }
}

function startSpectrumLoop() {
    if (spectrumRafId || isPowerSaveActive || document.visibilityState !== 'visible') return;
    if (!mainScreen.classList.contains('active')) return;
    lastSpectrumDrawAt = 0;
    spectrumRafId = requestAnimationFrame(spectrumTick);
}

function stopSpectrumLoop() {
    if (spectrumRafId) {
        cancelAnimationFrame(spectrumRafId);
        spectrumRafId = 0;
    }
}

function spectrumTick(now) {
    spectrumRafId = 0;
    if (!mainScreen.classList.contains('active') || isPowerSaveActive || document.visibilityState !== 'visible') {
        return;
    }
    if (now - lastSpectrumDrawAt >= SPECTRUM_FPS_MS) {
        lastSpectrumDrawAt = now;
        const stillAnimating = drawSpectrumFrame();
        if (!stillAnimating && (!isStreaming || isMuted || isReconnecting)) {
            return;
        }
    }
    spectrumRafId = requestAnimationFrame(spectrumTick);
}

function drawSpectrumStatic() {
    if (!spectrumCtx || !spectrumViewport) return;
    drawSpectrumFrame();
}

function formatVuDb(level) {
    if (level <= 0.15) return '-∞ dB';
    const db = Math.max(-60, Math.min(0, Math.round(20 * Math.log10(level / 100))));
    return `${db} dB`;
}

function drawVuFrame(activeAudio) {
    const target = activeAudio ? currentVuLevel : 0;
    if (target > smoothedVuLevel) {
        smoothedVuLevel = smoothedVuLevel * 0.40 + target * 0.60;
    } else {
        smoothedVuLevel = smoothedVuLevel * 0.78 + target * 0.22;
        if (smoothedVuLevel < 0.12) smoothedVuLevel = 0;
    }

    const now = Date.now();
    if (!activeAudio && smoothedVuLevel === 0) {
        vuLevel.textContent = '-∞ dB';
    } else if (now - lastVuUpdateTime > 90) {
        vuLevel.textContent = formatVuDb(smoothedVuLevel);
        lastVuUpdateTime = now;
    }

    if (!vuCtx || !vuViewport) return smoothedVuLevel > 0;
    const visW = vuViewport.clientWidth;
    const visH = vuViewport.clientHeight || 12;
    if (visW <= 0 || visH <= 0) return smoothedVuLevel > 0;

    const pitchX = 9;
    const dotR = 1.65;
    const cols = Math.max(8, Math.floor((visW - 6) / pitchX));
    const originX = Math.floor((visW - (cols - 1) * pitchX) * 0.5);
    const cy = Math.floor(visH * 0.5);
    const litCount = smoothedVuLevel > 0.15
        ? Math.max(1, Math.min(cols, Math.round((smoothedVuLevel / 100) * cols)))
        : 0;
    const clipStart = Math.floor(cols * 0.90);
    const clippingActive = isClipping || smoothedVuLevel >= 95;

    vuCtx.fillStyle = '#000000';
    vuCtx.fillRect(0, 0, visW + 4, visH + 4);

    // Unlit background dots
    vuCtx.fillStyle = 'rgba(255, 255, 255, 0.08)';
    vuCtx.beginPath();
    for (let c = litCount; c < cols; c++) {
        const cx = originX + c * pitchX;
        vuCtx.moveTo(cx + dotR, cy);
        vuCtx.arc(cx, cy, dotR, 0, Math.PI * 2);
    }
    vuCtx.fill();

    if (litCount > 0) {
        const leadCol = litCount - 1;

        // Trailing lit dots in grey (excluding rightmost lead dot and red clip dots)
        vuCtx.fillStyle = 'rgba(255, 255, 255, 0.34)';
        vuCtx.beginPath();
        let hasGrey = false;
        for (let c = 0; c < leadCol; c++) {
            if (clippingActive && c >= clipStart) continue;
            const cx = originX + c * pitchX;
            vuCtx.moveTo(cx + dotR, cy);
            vuCtx.arc(cx, cy, dotR, 0, Math.PI * 2);
            hasGrey = true;
        }
        if (hasGrey) vuCtx.fill();

        // Rightmost dot in pure white unless in red clipping state
        if (!clippingActive) {
            const lx = originX + leadCol * pitchX;
            vuCtx.fillStyle = '#ffffff';
            vuCtx.beginPath();
            vuCtx.arc(lx, cy, dotR, 0, Math.PI * 2);
            vuCtx.fill();
        } else {
            // Red clipping region at right end
            const redFrom = Math.min(leadCol, clipStart);
            vuCtx.fillStyle = '#e53935';
            vuCtx.beginPath();
            for (let c = redFrom; c <= leadCol; c++) {
                const cx = originX + c * pitchX;
                vuCtx.moveTo(cx + dotR, cy);
                vuCtx.arc(cx, cy, dotR, 0, Math.PI * 2);
            }
            vuCtx.fill();
        }
    }

    return smoothedVuLevel > 0;
}

function drawSpectrumFrame() {
    if (!spectrumCtx || !spectrumViewport) return false;
    const visW = spectrumViewport.clientWidth;
    const visH = spectrumViewport.clientHeight;
    if (visW <= 0 || visH <= 0) return false;

    const compact = visH < 84;
    const pitchX = compact ? 8 : 9;
    const pitchY = compact ? 7 : 9;
    const dotR = compact ? 1.35 : 1.55;

    const cols = Math.max(10, Math.min(SPECTRUM_MAX_COLS, Math.floor((visW - 10) / pitchX)));
    const rows = Math.max(4, Math.floor((visH - 6) / pitchY));
    const originX = Math.floor((visW - (cols - 1) * pitchX) * 0.5);
    const originY = visH - 5;

    const activeAudio = isStreaming && !isMuted && !isReconnecting && !!analyserNode;
    if (activeAudio) {
        analyserNode.getByteFrequencyData(spectrumFreqData);
        spectrumPhase += 0.35;
    }

    const sampleRate = (audioContext && audioContext.sampleRate) ? audioContext.sampleRate : 48000;
    const nyquist = sampleRate * 0.5;
    const binCount = spectrumFreqData.length;
    const gainPct = parseInt(gainSlider.value, 10) || 100;
    const gainScale = Math.min(1.45, Math.max(0.75, Math.pow(gainPct / 100, 0.35)));

    let anyRemainingEnergy = false;
    const minFreq = 60;
    const maxFreq = Math.min(12000, nyquist * 0.9);
    const logMin = Math.log(minFreq);
    const logRange = Math.log(maxFreq) - logMin;

    for (let c = 0; c < cols; c++) {
        let target = 0;
        if (activeAudio) {
            const f0 = Math.exp(logMin + (c / cols) * logRange);
            const f1 = Math.exp(logMin + ((c + 1) / cols) * logRange);
            const binF0 = Math.max(0, Math.min(binCount - 1, (f0 / nyquist) * binCount));
            const binF1 = Math.max(binF0, Math.min(binCount - 1, (f1 / nyquist) * binCount));

            let rawVal = 0;
            if (binF1 - binF0 < 1.0) {
                const centerF = (binF0 + binF1) * 0.5;
                const i0 = Math.floor(centerF);
                const i1 = Math.min(binCount - 1, i0 + 1);
                const frac = centerF - i0;
                rawVal = spectrumFreqData[i0] * (1 - frac) + spectrumFreqData[i1] * frac;
            } else {
                const b0 = Math.floor(binF0);
                const b1 = Math.min(binCount - 1, Math.ceil(binF1));
                let peak = 0;
                let sum = 0;
                let count = 0;
                for (let b = b0; b <= b1; b++) {
                    const v = spectrumFreqData[b];
                    if (v > peak) peak = v;
                    sum += v;
                    count++;
                }
                rawVal = peak * 0.68 + (count > 0 ? (sum / count) * 0.32 : 0);
            }

            target = Math.min(1, (rawVal / 255) * gainScale);
            if (target > spectrumEnergy[c]) {
                spectrumEnergy[c] = spectrumEnergy[c] * 0.32 + target * 0.68;
            } else {
                spectrumEnergy[c] *= 0.78;
            }
        } else {
            spectrumEnergy[c] *= 0.70;
            if (spectrumEnergy[c] < 0.004) spectrumEnergy[c] = 0;
        }

        if (spectrumEnergy[c] >= spectrumPeaks[c]) {
            spectrumPeaks[c] = spectrumEnergy[c];
            spectrumHoldTicks[c] = 10;
        } else if (spectrumHoldTicks[c] > 0) {
            spectrumHoldTicks[c]--;
        } else {
            spectrumPeaks[c] = Math.max(0, spectrumPeaks[c] - 0.035);
            if (spectrumPeaks[c] < 0.004) spectrumPeaks[c] = 0;
        }

        if (spectrumEnergy[c] > 0 || spectrumPeaks[c] > 0) {
            anyRemainingEnergy = true;
        }
    }

    const clearH = Math.max(visH + 12, spectrumCanvas.height);
    spectrumCtx.fillStyle = '#000000';
    spectrumCtx.fillRect(0, 0, visW + 12, clearH);

    // Base dot-noise matrix grid
    const floorAlpha = activeAudio ? 0.075 : 0.05;
    spectrumCtx.fillStyle = `rgba(255, 255, 255, ${floorAlpha})`;
    spectrumCtx.beginPath();
    for (let c = 0; c < cols; c++) {
        const cx = originX + c * pitchX;
        for (let r = 0; r < rows; r++) {
            const cy = originY - r * pitchY;
            spectrumCtx.moveTo(cx + dotR, cy);
            spectrumCtx.arc(cx, cy, dotR, 0, Math.PI * 2);
        }
    }
    spectrumCtx.fill();

    // Subtle noise-floor shimmer on bottom row while streaming
    if (activeAudio) {
        for (let c = 0; c < cols; c++) {
            if (spectrumEnergy[c] > 0.05) continue;
            const shimmer = 0.5 + 0.5 * Math.sin(c * 1.91 + spectrumPhase * 1.15);
            if (shimmer > 0.64) {
                const cx = originX + c * pitchX;
                spectrumCtx.fillStyle = `rgba(255, 255, 255, ${(0.10 + shimmer * 0.10).toFixed(3)})`;
                spectrumCtx.beginPath();
                spectrumCtx.arc(cx, originY, dotR, 0, Math.PI * 2);
                spectrumCtx.fill();
            }
        }
    }

    // Body dots BELOW the topmost dot: monochrome grey
    spectrumCtx.fillStyle = 'rgba(255, 255, 255, 0.30)';
    spectrumCtx.beginPath();
    let hasBodyDots = false;
    for (let c = 0; c < cols; c++) {
        const energy = spectrumEnergy[c];
        const litCount = Math.round(energy * rows);
        if (litCount <= 1) continue;

        const cx = originX + c * pitchX;
        const bodyLimit = Math.min(rows - 1, litCount - 1);
        for (let r = 0; r < bodyLimit; r++) {
            const cy = originY - r * pitchY;
            spectrumCtx.moveTo(cx + dotR, cy);
            spectrumCtx.arc(cx, cy, dotR, 0, Math.PI * 2);
            hasBodyDots = true;
        }
    }
    if (hasBodyDots) spectrumCtx.fill();

    // Topmost active dot & floating peak dot: pure white (unless red crest)
    spectrumCtx.fillStyle = '#ffffff';
    spectrumCtx.beginPath();
    let hasWhiteCrest = false;
    for (let c = 0; c < cols; c++) {
        const energy = spectrumEnergy[c];
        const litCount = Math.round(energy * rows);
        const cx = originX + c * pitchX;
        let topRow = -1;

        if (litCount > 0) {
            topRow = Math.min(rows - 1, litCount - 1);
            const isCrestRed = (topRow === rows - 1) || (isClipping && energy >= 0.86);
            if (!isCrestRed) {
                const cy = originY - topRow * pitchY;
                spectrumCtx.moveTo(cx + dotR, cy);
                spectrumCtx.arc(cx, cy, dotR, 0, Math.PI * 2);
                hasWhiteCrest = true;
            }
        }

        const peak = spectrumPeaks[c];
        if (peak > 0.05) {
            const peakRow = Math.min(rows - 1, Math.round(peak * (rows - 1)));
            const peakIsRed = (peakRow === rows - 1) || (isClipping && peak >= 0.86);
            if (!peakIsRed && peakRow > topRow) {
                const py = originY - peakRow * pitchY;
                spectrumCtx.moveTo(cx + dotR, py);
                spectrumCtx.arc(cx, py, dotR, 0, Math.PI * 2);
                hasWhiteCrest = true;
            }
        }
    }
    if (hasWhiteCrest) spectrumCtx.fill();

    // Thin red crest dots ONLY at ceiling or active clip crest
    spectrumCtx.fillStyle = '#e53935';
    spectrumCtx.beginPath();
    let hasRedDots = false;
    for (let c = 0; c < cols; c++) {
        const energy = spectrumEnergy[c];
        const litCount = Math.round(energy * rows);
        const cx = originX + c * pitchX;

        if (litCount > 0) {
            const topRow = Math.min(rows - 1, litCount - 1);
            if ((topRow === rows - 1) || (isClipping && energy >= 0.86)) {
                const cy = originY - topRow * pitchY;
                spectrumCtx.moveTo(cx + dotR, cy);
                spectrumCtx.arc(cx, cy, dotR, 0, Math.PI * 2);
                hasRedDots = true;
            }
        }

        const peak = spectrumPeaks[c];
        if (peak > 0.05) {
            const peakRow = Math.min(rows - 1, Math.round(peak * (rows - 1)));
            if ((peakRow === rows - 1) || (isClipping && peak >= 0.86)) {
                const py = originY - peakRow * pitchY;
                spectrumCtx.moveTo(cx + dotR, py);
                spectrumCtx.arc(cx, py, dotR, 0, Math.PI * 2);
                hasRedDots = true;
            }
        }
    }
    if (hasRedDots) spectrumCtx.fill();

    const vuAnimating = drawVuFrame(activeAudio);
    return anyRemainingEnergy || vuAnimating || activeAudio;
}

// ── Eco Mode (Power Save) ─────────────────────────────────────────────

const ECO_DIM_DELAY = 4000;

function scheduleEcoDim() {
    if (ecoDimTimer) clearTimeout(ecoDimTimer);
    ecoDimTimer = setTimeout(() => {
        powerSaveOverlay.classList.add('dimmed');
        ecoDimTimer = null;
    }, ECO_DIM_DELAY);
}

function revealEcoControls() {
    powerSaveOverlay.classList.remove('dimmed');
    scheduleEcoDim();
}

function togglePowerSave() {
    isPowerSaveActive = !isPowerSaveActive;
    if (isPowerSaveActive) {
        powerSaveOverlay.classList.remove('dimmed');
        powerSaveOverlay.classList.add('active');
        if (powerSaveOverlay.setAttribute) powerSaveOverlay.setAttribute('aria-hidden', 'false');
        stopSpectrumLoop();
        acquireWakeLock();
        scheduleEcoDim();
    } else {
        if (ecoDimTimer) {
            clearTimeout(ecoDimTimer);
            ecoDimTimer = null;
        }
        powerSaveOverlay.classList.remove('active');
        powerSaveOverlay.classList.remove('dimmed');
        if (powerSaveOverlay.setAttribute) powerSaveOverlay.setAttribute('aria-hidden', 'true');
        currentVuLevel = 0;
        smoothedVuLevel = 0;
        vuLevel.textContent = '-∞ dB';
        releaseWakeLock();
        if (mainScreen.classList.contains('active')) {
            if (isStreaming && !isMuted) {
                startSpectrumLoop();
            } else {
                drawSpectrumStatic();
            }
        }
    }
}

async function acquireWakeLock() {
    if (!('wakeLock' in navigator)) return;
    try {
        wakeLock = await navigator.wakeLock.request('screen');
        wakeLock.addEventListener('release', () => {
            wakeLock = null;
        });
    } catch (e) {
        wakeLock = null;
    }
}

async function releaseWakeLock() {
    if (!wakeLock) return;
    try {
        await wakeLock.release();
    } catch (e) {
        // Ignore — already released
    }
    wakeLock = null;
}

// ── Visual State Sync ─────────────────────────────────────────────────

function syncVisualState() {
    let state = 'idle';
    let ariaLabel = 'Start microphone';

    if (isReconnecting) {
        state = 'reconnecting';
        ariaLabel = 'Reconnecting microphone stream';
    } else if (isStreaming && isMuted) {
        state = 'muted';
        ariaLabel = 'Microphone muted, tap to stop or hold to unmute';
    } else if (isStreaming) {
        state = 'streaming';
        ariaLabel = 'Microphone streaming, tap to stop or hold to mute';
    }

    if (micBtn.dataset) micBtn.dataset.state = state;
    if (micBtn.setAttribute) micBtn.setAttribute('aria-label', ariaLabel);
}

function toggleMute() {
    isMuted = !isMuted;
    if (isMuted) {
        isClipping = false;
        currentVuLevel = 0;
        smoothedVuLevel = 0;
        vuLevel.textContent = '-∞ dB';
    } else if (!isPowerSaveActive) {
        startSpectrumLoop();
    }
    syncVisualState();
    sendMuteToWorklet();
}

// ── Settings ──────────────────────────────────────────────────────────

function noiseGateToDb(linear) {
    return linear > 0 ? Math.round(20 * Math.log10(linear)) : -100;
}
function dbToNoiseGate(db) {
    return db === -100 ? 0.0 : Math.pow(10, db / 20);
}

const LATENCY_THRESHOLD_MIN_MS = 50;
const LATENCY_THRESHOLD_MAX_MS = 500;
const LATENCY_THRESHOLD_DEFAULT_MS = 150;

function normalizeLatencyThreshold(ms) {
    if (Number.isNaN(ms)) return LATENCY_THRESHOLD_DEFAULT_MS;
    if (ms === 0) return LATENCY_THRESHOLD_MAX_MS;
    return Math.max(LATENCY_THRESHOLD_MIN_MS, Math.min(LATENCY_THRESHOLD_MAX_MS, ms));
}

const GAIN_PERCENT_MIN = 25;
const GAIN_PERCENT_MAX = 300;
const GAIN_PERCENT_STEP = 5;
const GAIN_PERCENT_DEFAULT = 100;
const GAIN_EXPONENT = Math.log2(10) / 2;

function percentToGain(percent) {
    return Math.pow(percent / 100, GAIN_EXPONENT);
}

function gainToPercent(gain) {
    if (!(gain > 0)) return GAIN_PERCENT_DEFAULT;
    const percent = 100 * Math.pow(gain, 1 / GAIN_EXPONENT);
    const snapped = Math.round(percent / GAIN_PERCENT_STEP) * GAIN_PERCENT_STEP;
    return Math.max(GAIN_PERCENT_MIN, Math.min(GAIN_PERCENT_MAX, snapped));
}

function updateSliderFill(slider) {
    const min = parseFloat(slider.min);
    const max = parseFloat(slider.max);
    const fraction = max > min ? (parseFloat(slider.value) - min) / (max - min) : 0;
    slider.style.setProperty('--fill', `${(fraction * 100).toFixed(2)}%`);
}

function applySettingsToUI(s) {
    if (s.noise_gate !== undefined) {
        const db = Math.max(-100, Math.min(0, noiseGateToDb(parseFloat(s.noise_gate))));
        ngSlider.value = db;
        ngValue.textContent = db <= -100 ? 'Off' : `${db} dB`;
        updateSliderFill(ngSlider);
    }
    if (s.gain !== undefined) {
        const percent = gainToPercent(parseFloat(s.gain));
        gainSlider.value = percent;
        gainValue.textContent = `${percent}%`;
        updateSliderFill(gainSlider);
    }
    if (s.latency_threshold !== undefined) {
        const lt = normalizeLatencyThreshold(parseInt(s.latency_threshold, 10));
        lrSlider.value = lt;
        lrValue.textContent = `${lt} ms`;
        updateSliderFill(lrSlider);
    }
}

const SETTINGS_STORAGE_KEY = 'slowmic_settings';
const LEGACY_SETTINGS_STORAGE_KEY = 'quicmic_settings';

function loadSettings() {
    const saved =
        localStorage.getItem(SETTINGS_STORAGE_KEY) ??
        localStorage.getItem(LEGACY_SETTINGS_STORAGE_KEY);
    if (saved) {
        try {
            applySettingsToUI(JSON.parse(saved));
            return;
        } catch (e) { /* fall through to server defaults */ }
    }
    fetchSettings();
}

async function fetchSettings() {
    try {
        const resp = await fetchWithTimeout('/api/settings');
        applySettingsToUI(await resp.json());
    } catch (e) { /* server may not be reachable yet */ }
}

async function updateServerSettings() {
    const settings = {
        noise_gate: dbToNoiseGate(parseInt(ngSlider.value, 10)),
        gain: percentToGain(parseInt(gainSlider.value, 10)),
        latency_threshold: parseInt(lrSlider.value, 10),
    };

    localStorage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(settings));
    sendGateToWorklet();
    sendGainToWorklet();

    if (!sessionToken) return;
    try {
        await fetchWithTimeout('/api/settings', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ ...settings, token: sessionToken }),
        });
    } catch (e) {
        showToast('Settings sync failed');
    }
}

function sendGateToWorklet() {
    if (!workletNode) return;
    workletNode.port.postMessage({
        type: 'gate',
        threshold: dbToNoiseGate(parseInt(ngSlider.value, 10)),
    });
}

function sendGainToWorklet() {
    if (!workletNode) return;
    workletNode.port.postMessage({
        type: 'gain',
        value: percentToGain(parseInt(gainSlider.value, 10)),
    });
}

function sendMuteToWorklet() {
    if (!workletNode) return;
    workletNode.port.postMessage({ type: 'mute', muted: isMuted });
}

// ── Pairing & Session Tokens ──────────────────────────────────────────

async function renewToken() {
    const resp = await fetchWithTimeout('/api/renew', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ token: sessionToken }),
    });
    if (!resp.ok) return false;
    const result = await resp.json();
    if (result.success && result.token) {
        sessionToken = result.token;
        localStorage.setItem('sessionToken', sessionToken);
        return true;
    }
    return false;
}

async function doPair() {
    const pin = pinInput.value.trim();
    if (!/^\d{6}$/.test(pin)) {
        pinInput.classList.add('error');
        showToast('Enter the 6-digit PIN');
        return;
    }

    pairBtn.disabled = true;
    pairBtn.textContent = 'Connecting...';

    try {
        const resp = await fetchWithTimeout('/api/pair', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ pin }),
        });

        const result = await resp.json();

        if (result.success) {
            sessionToken = result.token;
            localStorage.setItem('sessionToken', sessionToken);
            enterMainScreen();
            updateServerSettings();
        } else {
            pinInput.classList.add('error');
            showToast(result.error || 'Incorrect PIN');
        }
    } catch (e) {
        showToast('Connection error');
    } finally {
        pairBtn.disabled = false;
        pairBtn.textContent = 'Connect';
    }
}

// ── Microphone Toggle ─────────────────────────────────────────────────

async function toggleMic() {
    if (wasLongPressed) {
        wasLongPressed = false;
        return;
    }
    if (isStreaming) {
        stopStreaming();
    } else if (!isStarting) {
        await startStreaming();
    }
}

async function startStreaming() {
    if (isStarting || isStreaming) return;
    isStarting = true;
    const myGen = ++streamGeneration;

    try {
        if (sessionToken) {
            const renewed = await renewToken();
            if (myGen !== streamGeneration) return;
            if (!renewed) {
                const gone = !(await isServerAlive());
                if (myGen !== streamGeneration) return;
                returnToPairing(gone ? 'Server closed' : 'Session expired. Pair again.', gone);
                return;
            }
        }

        await setupAudioGraph(myGen);
        if (myGen !== streamGeneration) return;

        isStreaming = true;
        isMuted = false;
        isReconnecting = false;
        sequenceNumber = 0;
        packetsInWindow = 0;
        lastPacketRateAt = performance.now();
        startTime = Date.now();
        reconnectAttempts = 0;
        wtFallbackNotified = false;

        try {
            await connectTransport(myGen);
        } catch (e) {
            if (myGen === streamGeneration) {
                isStreaming = false;
            }
            throw e;
        }
        if (myGen !== streamGeneration) return;

        syncVisualState();
        startSpectrumLoop();

    } catch (e) {
        if (isStreamCancelledError(e) || myGen !== streamGeneration) {
            return;
        }
        console.error('[stream] failed to start streaming:', e);

        let errMsg = e.message;
        const isNetworkError = e instanceof TypeError ||
            (errMsg && (errMsg.includes('fetch') || errMsg.includes('NetworkError') || errMsg.includes('Failed to fetch')));

        stopStreaming();

        if (isNetworkError) {
            returnToPairing('Server closed', true);
        } else {
            if (errMsg === 'WebSocket connection failed') {
                errMsg = 'Connection rejected. Another device may be active. Retry in 5s';
            }
            showToast(errMsg || 'Connection failed');
        }
    } finally {
        if (myGen === streamGeneration) {
            isStarting = false;
        }
    }
}

function stopStreaming() {
    streamGeneration++;
    isStarting = false;
    isStreaming = false;
    isConnecting = false;
    isMuted = false;
    isReconnecting = false;
    audioRecovering = false;

    cancelAudioFrameWaiters();
    teardownTransport();
    teardownAudioGraph();

    interruptionNotified = false;
    unhealthySince = 0;
    lastAudioFrameAt = 0;

    clearTimeout(voiceTimeout);
    clearTimeout(clipTimeout);
    isClipping = false;

    syncVisualState();
    transportType = 'none';
    packetsInWindow = 0;
    lastPacketRateAt = 0;
    statPackets.textContent = '0';
    statTransport.textContent = '—';

    if (isPowerSaveActive) {
        togglePowerSave();
    }
    currentVuLevel = 0;
    smoothedVuLevel = 0;
    vuLevel.textContent = '-∞ dB';
}

// ── Microphone Interruption & Recovery ────────────────────────────────

function attachMicTrackHandlers() {
    const track = micStream && micStream.getAudioTracks()[0];
    if (!track) return;

    track.onended = () => {
        console.warn('[audio] microphone track ended');
        handleAudioInterruption('mic_lost');
    };

    track.onmute = () => console.warn('[audio] microphone muted by OS');

    track.onunmute = async () => {
        console.log('[audio] microphone unmuted by OS');
        if (!isStreaming) return;
        if (audioContext && audioContext.state !== 'running') {
            try { await audioContext.resume(); } catch (e) { /* needs user gesture */ }
        }
    };
}

const MIC_CONSTRAINTS = {
    audio: {
        channelCount: 1,
        echoCancellation: false,
        noiseSuppression: false,
        autoGainControl: false,
    },
};

async function setupAudioGraph(expectedGen = streamGeneration) {
    let localStream = null;
    let localCtx = null;
    let localSource = null;
    let localWorklet = null;
    let localAnalyser = null;
    let committed = false;

    try {
        localStream = await navigator.mediaDevices.getUserMedia(MIC_CONSTRAINTS);
        if (expectedGen !== streamGeneration) throw createStreamCancelledError();

        localCtx = new AudioContext({ latencyHint: 'interactive' });
        try {
            await localCtx.audioWorklet.addModule('worklet.js');
        } catch (e) {
            throw new Error('Audio processor failed to load');
        }
        if (expectedGen !== streamGeneration) throw createStreamCancelledError();

        localSource = localCtx.createMediaStreamSource(localStream);
        localWorklet = new AudioWorkletNode(localCtx, 'mic-processor');
        if (typeof localCtx.createAnalyser === 'function') {
            localAnalyser = localCtx.createAnalyser();
            localAnalyser.fftSize = 2048;
            localAnalyser.smoothingTimeConstant = 0.62;
            localAnalyser.minDecibels = -85;
            localAnalyser.maxDecibels = -12;
        }

        localWorklet.port.onmessage = (event) => {
            if (workletNode !== localWorklet) return;
            lastAudioFrameAt = Date.now();
            resolveAudioFrameWaiters();
            if (isMuted) return;
            const d = event.data;
            updateVu(d.level);
            if (d.frame) {
                if (d.clip) {
                    isClipping = true;
                    clearTimeout(clipTimeout);
                    clipTimeout = setTimeout(() => {
                        isClipping = false;
                    }, 1000);
                }
                sendAudioPacket(d.frame);
            }
        };

        localSource.connect(localWorklet);
        if (localAnalyser) {
            localSource.connect(localAnalyser);
        }

        micStream = localStream;
        audioContext = localCtx;
        micSource = localSource;
        workletNode = localWorklet;
        analyserNode = localAnalyser;
        committed = true;

        audioContext.onstatechange = () =>
            console.warn('[audio] AudioContext state ->', audioContext && audioContext.state);

        attachMicTrackHandlers();

        sendGateToWorklet();
        sendGainToWorklet();
        sendMuteToWorklet();

        lastAudioFrameAt = Date.now();
    } finally {
        if (!committed) {
            if (localSource) {
                try { localSource.disconnect(); } catch (e) { /* ignore */ }
            }
            if (localWorklet) {
                localWorklet.port.onmessage = null;
                try { localWorklet.disconnect(); } catch (e) { /* ignore */ }
            }
            if (localAnalyser) {
                try { localAnalyser.disconnect(); } catch (e) { /* ignore */ }
            }
            if (localCtx) {
                localCtx.onstatechange = null;
                localCtx.close().catch(() => { /* already closing */ });
            }
            if (localStream) {
                localStream.getTracks().forEach((t) => t.stop());
            }
        }
    }
}

function teardownAudioGraph() {
    if (micSource) {
        micSource.disconnect();
        micSource = null;
    }
    if (workletNode) {
        workletNode.port.onmessage = null;
        workletNode.disconnect();
        workletNode = null;
    }
    if (analyserNode) {
        analyserNode.disconnect();
        analyserNode = null;
    }
    if (audioContext) {
        audioContext.onstatechange = null;
        audioContext.close().catch(() => { /* already closing */ });
        audioContext = null;
    }
    if (micStream) {
        micStream.getTracks().forEach((t) => t.stop());
        micStream = null;
    }
}

function isAudioFlowing() {
    return lastAudioFrameAt > 0 && Date.now() - lastAudioFrameAt < AUDIO_STALL_MS;
}

function isAudioHealthy() {
    const track = micStream && micStream.getAudioTracks()[0];
    return isAudioFlowing()
        && !!track && track.readyState === 'live' && !track.muted
        && !!audioContext && audioContext.state === 'running';
}

function resolveAudioFrameWaiters() {
    if (audioFrameWaiters.size === 0) return;
    const waiters = [...audioFrameWaiters];
    for (const finish of waiters) {
        finish(true);
    }
}

function cancelAudioFrameWaiters() {
    if (audioFrameWaiters.size === 0) return;
    const waiters = [...audioFrameWaiters];
    for (const finish of waiters) {
        finish(false);
    }
}

function waitForAudioFrame(timeoutMs = 800) {
    return new Promise((resolve) => {
        let settled = false;
        let timer = null;
        const finish = (ok) => {
            if (settled) return;
            settled = true;
            clearTimeout(timer);
            audioFrameWaiters.delete(finish);
            resolve(ok);
        };
        timer = setTimeout(() => finish(false), timeoutMs);
        audioFrameWaiters.add(finish);
    });
}

async function recoverAudio(expectedGen = streamGeneration) {
    const isValid = () => isStreaming && streamGeneration === expectedGen;
    if (!isValid() || document.visibilityState !== 'visible') return false;

    const verifyMs = isMuted ? 1500 : 400;
    const verified = async () => (await waitForAudioFrame(verifyMs)) && isValid() && isAudioHealthy();

    const rung = (label, reason) => {
        console.log(`[audio] ${label}`);
        if (interruptionNotified && isValid()) notifyServerState(reason);
    };

    const track = micStream && micStream.getAudioTracks()[0];
    const trackDead = !track || track.readyState !== 'live';

    if (!trackDead && audioContext && audioContext.state !== 'running') {
        rung('recovery 1/3: resume context', 'recovery_resume');
        try { await audioContext.resume(); } catch (e) { /* needs gesture */ }
        if (!isValid()) return false;
        if (await verified()) return true;
        if (!isValid()) return false;
    }

    if (!isValid()) return false;
    rung('recovery 2/3: re-acquire microphone', 'recovery_reacquire');
    try {
        if (micStream) micStream.getTracks().forEach((t) => t.stop());
        const newStream = await navigator.mediaDevices.getUserMedia(MIC_CONSTRAINTS);
        if (!isValid() || !audioContext || !workletNode) {
            newStream.getTracks().forEach((t) => t.stop());
            return false;
        }
        micStream = newStream;
        attachMicTrackHandlers();
        if (micSource) micSource.disconnect();
        micSource = audioContext.createMediaStreamSource(micStream);
        micSource.connect(workletNode);
        if (analyserNode) {
            micSource.connect(analyserNode);
        }
        if (await verified()) return true;
        if (!isValid()) return false;
    } catch (e) {
        if (!isValid()) return false;
        console.warn('[audio] re-acquire failed:', e);
    }

    if (!isValid()) return false;
    rung('recovery 3/3: full graph rebuild', 'recovery_rebuild');
    try {
        teardownAudioGraph();
        await setupAudioGraph(expectedGen);
        if (!isValid()) return false;
        if (await verified()) return true;
    } catch (e) {
        if (isStreamCancelledError(e) || !isValid()) return false;
        console.warn('[audio] rebuild failed:', e);
    }

    return false;
}

async function handleAudioInterruption(reason) {
    if (!isStreaming || audioRecovering) return;
    audioRecovering = true;
    const myGen = streamGeneration;
    let warnTimer = null;
    try {
        if (document.visibilityState !== 'visible') {
            if (!interruptionNotified && isStreaming && streamGeneration === myGen) {
                interruptionNotified = true;
                notifyServerState(reason);
            }
            return;
        }

        if (!interruptionNotified) {
            warnTimer = setTimeout(() => {
                warnTimer = null;
                if (!isStreaming || streamGeneration !== myGen) return;
                interruptionNotified = true;
                notifyServerState(reason);
            }, INTERRUPTION_WARN_DELAY_MS);
        }

        const recovered = await recoverAudio(myGen);
        if (warnTimer) {
            clearTimeout(warnTimer);
            warnTimer = null;
        }

        if (!isStreaming || streamGeneration !== myGen) return;

        if (recovered) {
            notifyServerState('audio_resumed');
            interruptionNotified = false;
            unhealthySince = 0;
            return;
        }

        if (!interruptionNotified) {
            interruptionNotified = true;
            notifyServerState(reason);
        }
        if (isStreaming && streamGeneration === myGen) {
            stopForAudioLoss('Microphone interrupted — streaming stopped');
        }
    } finally {
        if (warnTimer) clearTimeout(warnTimer);
        if (streamGeneration === myGen) {
            audioRecovering = false;
        }
    }
}

function checkAudioHealth() {
    if (!isStreaming || isReconnecting || audioRecovering) return;

    const track = micStream && micStream.getAudioTracks()[0];
    if (track && track.readyState === 'live' && track.muted) {
        if (!interruptionNotified) {
            interruptionNotified = true;
            notifyServerState('mic_interrupted');
        }
        return;
    }

    if (isAudioHealthy()) {
        unhealthySince = 0;
        if (interruptionNotified) {
            interruptionNotified = false;
            notifyServerState('audio_resumed');
        }
        return;
    }
    if (unhealthySince === 0) {
        unhealthySince = Date.now();
        return;
    }
    if (Date.now() - unhealthySince < UNHEALTHY_GRACE_MS) return;

    unhealthySince = 0;
    handleAudioInterruption('mic_interrupted');
}

function stopForAudioLoss(reason) {
    stopStreaming();
    showToast(reason);
}

function notifyServerState(reason) {
    if (!sessionToken) return;
    const payload = JSON.stringify({ token: sessionToken, reason });
    if (document.visibilityState === 'hidden' && navigator.sendBeacon) {
        navigator.sendBeacon('/api/client-state', new Blob([payload], { type: 'application/json' }));
        return;
    }
    fetchWithTimeout('/api/client-state', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: payload,
    }).catch(() => { /* best-effort */ });
}

function teardownTransport() {
    if (transport) {
        try { transport.close(); } catch (e) { /* already closing */ }
        transport = null;
        datagramWriter = null;
    }
    if (ws) {
        try { ws.close(); } catch (e) { /* already closing */ }
        ws = null;
    }
}

// ── Transport Connection ──────────────────────────────────────────────

async function connectTransport(expectedGen = streamGeneration) {
    if (expectedGen !== streamGeneration) throw createStreamCancelledError();
    const actualSampleRate = audioContext ? audioContext.sampleRate : 48000;

    isConnecting = true;
    try {
        if ('WebTransport' in window) {
            try {
                await connectWebTransport(actualSampleRate, expectedGen);
                return;
            } catch (e) {
                if (isStreamCancelledError(e) || expectedGen !== streamGeneration) {
                    throw createStreamCancelledError();
                }
                console.warn('[transport] WebTransport failed, falling back to WebSocket:', e);
                teardownTransport();
            }
        }

        await connectWebSocket(actualSampleRate, expectedGen);
    } finally {
        if (expectedGen === streamGeneration) {
            isConnecting = false;
        }
    }
}

async function connectWebTransport(sampleRate, expectedGen = streamGeneration) {
    if (expectedGen !== streamGeneration) throw createStreamCancelledError();

    const host = serverInfo.lan_ip.includes(':') ? `[${serverInfo.lan_ip}]` : serverInfo.lan_ip;
    const url = `https://${host}:${serverInfo.wt_port}/${sessionToken}?sr=${sampleRate}`;
    const hashBytes = Uint8Array.from(atob(serverInfo.cert_hash), (c) => c.charCodeAt(0));

    const activeTransport = new WebTransport(url, {
        serverCertificateHashes: [{ algorithm: 'sha-256', value: hashBytes.buffer }],
        allowPooling: false,
    });
    transport = activeTransport;

    activeTransport.closed
        .then((info) => onTransportClosed('WebTransport', activeTransport, {
            clean: true,
            code: info && info.closeCode,
            reason: info && info.reason,
        }))
        .catch((err) => onTransportClosed('WebTransport', activeTransport, {
            clean: false,
            code: err && err.closeCode,
            reason: (err && err.message) || String(err),
        }));

    let timeoutId = null;
    const timeoutPromise = new Promise((_, reject) => {
        timeoutId = setTimeout(() => reject(new Error('WebTransport connection timeout')), 1000);
    });
    try {
        await Promise.race([activeTransport.ready, timeoutPromise]);
    } catch (e) {
        if (expectedGen !== streamGeneration || activeTransport !== transport) {
            try { activeTransport.close(); } catch (_) { /* already closing */ }
            throw createStreamCancelledError();
        }
        throw e;
    } finally {
        clearTimeout(timeoutId);
    }

    if (expectedGen !== streamGeneration || activeTransport !== transport) {
        try { activeTransport.close(); } catch (_) { /* already closing */ }
        throw createStreamCancelledError();
    }

    const datagramStream = activeTransport.datagrams;
    const writable = typeof datagramStream.createWritable === 'function'
        ? datagramStream.createWritable()
        : datagramStream.writable;
    const writer = writable.getWriter();

    if (expectedGen !== streamGeneration || activeTransport !== transport) {
        try { activeTransport.close(); } catch (_) { /* already closing */ }
        throw createStreamCancelledError();
    }

    datagramWriter = writer;
    transportType = 'WebTransport';
}

async function connectWebSocket(sampleRate, expectedGen = streamGeneration) {
    if (expectedGen !== streamGeneration) throw createStreamCancelledError();

    return new Promise((resolve, reject) => {
        const url = `wss://${location.host}/ws?token=${sessionToken}&sr=${sampleRate}`;
        const activeWs = new WebSocket(url);
        activeWs.binaryType = 'arraybuffer';
        ws = activeWs;

        let settled = false;
        let timeoutId = null;

        const isCancelled = () => expectedGen !== streamGeneration || activeWs !== ws;
        const detachPendingHandlers = () => {
            activeWs.onopen = null;
            activeWs.onerror = null;
        };
        const finishResolve = () => {
            if (settled) return;
            settled = true;
            clearTimeout(timeoutId);
            resolve();
        };
        const finishReject = (err, detachClose = false) => {
            if (settled) return;
            settled = true;
            clearTimeout(timeoutId);
            detachPendingHandlers();
            if (detachClose) activeWs.onclose = null;
            reject(err);
        };

        timeoutId = setTimeout(() => {
            if (activeWs.readyState !== WebSocket.OPEN) {
                const cancelled = isCancelled();
                try { activeWs.close(); } catch (e) { /* ignore */ }
                finishReject(
                    cancelled ? createStreamCancelledError() : new Error('WebSocket connection timeout'),
                    cancelled,
                );
            }
        }, 1000);

        activeWs.onopen = () => {
            if (isCancelled()) {
                activeWs.onopen = null;
                activeWs.onerror = null;
                activeWs.onclose = null;
                try { activeWs.close(); } catch (e) { /* ignore */ }
                finishReject(createStreamCancelledError(), true);
                return;
            }
            clearTimeout(timeoutId);
            transportType = 'WebSocket';
            if (('WebTransport' in window) && !wtFallbackNotified) {
                wtFallbackNotified = true;
                const wtPort = (serverInfo && serverInfo.wt_port) ? serverInfo.wt_port : 8443;
                showToast(`Using WebSocket fallback — allow UDP on port ${wtPort} for WebTransport`);
            }
            finishResolve();
        };

        activeWs.onerror = () => {
            const cancelled = isCancelled();
            finishReject(
                cancelled ? createStreamCancelledError() : new Error('WebSocket connection failed'),
                cancelled,
            );
        };

        activeWs.onclose = (event) => {
            clearTimeout(timeoutId);
            if (!settled) {
                const cancelled = isCancelled();
                finishReject(
                    cancelled ? createStreamCancelledError() : new Error('WebSocket connection failed'),
                    cancelled,
                );
            }
            onTransportClosed('WebSocket', activeWs, {
                clean: event.wasClean,
                code: event.code,
                reason: event.reason,
            });
        };
    });
}

// ── Disconnect Handling & Auto-Reconnect ──────────────────────────────

function onTransportClosed(kind, instance, detail) {
    console.warn(`[transport] ${kind} closed:`, detail);
    const current = kind === 'WebTransport' ? transport : ws;
    if (instance !== current) return;
    if (isConnecting || !isStreaming || isReconnecting) return;
    handleUnexpectedDisconnect();
}

async function handleUnexpectedDisconnect() {
    if (isReconnecting || !isStreaming) return;
    isReconnecting = true;

    teardownTransport();
    syncVisualState();

    const alive = await isServerAlive();

    if (!isStreaming) {
        isReconnecting = false;
        syncVisualState();
        return;
    }
    if (!alive) {
        isReconnecting = false;
        returnToPairing('Server closed', true);
        return;
    }

    showToast('Connection lost — reconnecting');
    await reconnectLoop();
}

async function reconnectLoop() {
    const myGen = streamGeneration;
    reconnectAttempts = 0;
    while (reconnectAttempts < MAX_RECONNECT_ATTEMPTS && isStreaming && myGen === streamGeneration) {
        const delay = reconnectAttempts === 0 ? 0 : Math.min(1000 * reconnectAttempts, 4000);
        if (delay > 0) await sleep(delay);
        reconnectAttempts++;
        if (!isStreaming || myGen !== streamGeneration) break;

        try {
            if (!(await renewToken())) break;
            if (!isStreaming || myGen !== streamGeneration) break;
            await connectTransport(myGen);
            if (!isStreaming || myGen !== streamGeneration) break;

            if (!isAudioHealthy()) {
                await handleAudioInterruption('mic_interrupted');
                if (!isStreaming || myGen !== streamGeneration) return;
            }

            reconnectAttempts = 0;
            isReconnecting = false;
            syncVisualState();
            startSpectrumLoop();
            showToast('Reconnected');
            updateServerSettings();
            return;
        } catch (e) {
            if (isStreamCancelledError(e) || !isStreaming || myGen !== streamGeneration) {
                break;
            }
            if (!(await isServerAlive())) break;
        }
    }

    if (myGen === streamGeneration) {
        isReconnecting = false;
    }
    if (isStreaming && myGen === streamGeneration) {
        const gone = !(await isServerAlive());
        if (isStreaming && myGen === streamGeneration) {
            returnToPairing(gone ? 'Server closed' : 'Session expired. Pair again.', gone);
        }
    }
}

// ── Audio Packet Sending ──────────────────────────────────────────────

function sendAudioPacket(packet) {
    if (!isStreaming || isMuted) return;

    new DataView(packet).setUint32(0, sequenceNumber++, true);

    try {
        if (datagramWriter) {
            const writer = datagramWriter;
            writer.write(new Uint8Array(packet)).then(() => {
                packetsInWindow++;
            }).catch((err) => {
                if (datagramWriter === writer) {
                    console.warn('[transport] datagram write failed:', err);
                    datagramWriter = null;
                    if (isStreaming && !isReconnecting) handleUnexpectedDisconnect();
                }
            });
        } else if (ws && ws.readyState === WebSocket.OPEN) {
            ws.send(packet);
            packetsInWindow++;
        }
    } catch (e) {
        // Real-time audio drop
    }
}

// ── UI Helpers ────────────────────────────────────────────────────────

function updateVu(level) {
    if (isPowerSaveActive) return;
    currentVuLevel = Math.max(0, Math.min(100, level || 0));
}

function updateStats() {
    checkAudioHealth();

    if (isPowerSaveActive) {
        packetsInWindow = 0;
        lastPacketRateAt = performance.now();
        if (isStreaming || sessionToken) {
            ecoHealthTicks++;
            if (ecoHealthTicks >= 3) {
                ecoHealthTicks = 0;
                checkServerHealth();
            }
        }
        return;
    }
    ecoHealthTicks = 0;

    statTransport.textContent = transportType === 'none' ? '—' : transportType;

    if (isStreaming) {
        const now = performance.now();
        const elapsedSec = lastPacketRateAt > 0 ? (now - lastPacketRateAt) / 1000 : 1;
        const pps = elapsedSec > 0 ? Math.round(packetsInWindow / elapsedSec) : 0;
        packetsInWindow = 0;
        lastPacketRateAt = now;
        statPackets.textContent = pps.toLocaleString();
    } else {
        packetsInWindow = 0;
        lastPacketRateAt = 0;
        statPackets.textContent = '0';
    }

    if (isStreaming && startTime > 0) {
        const elapsed = Math.floor((Date.now() - startTime) / 1000);
        const hours = Math.floor(elapsed / 3600);
        const min = Math.floor((elapsed % 3600) / 60);
        const sec = elapsed % 60;
        const pad = (n) => String(n).padStart(2, '0');

        statUptime.textContent = hours > 0
            ? `${pad(hours)}:${pad(min)}:${pad(sec)}`
            : `${pad(min)}:${pad(sec)}`;
    } else {
        statUptime.textContent = '—';
        statPing.textContent = '—';
        statBuffer.textContent = '—';
        statLoss.textContent = '—';
    }

    if (isStreaming) {
        fetchServerStats();
    } else if (sessionToken) {
        healthCheckTicks++;
        if (healthCheckTicks >= 3) {
            healthCheckTicks = 0;
            checkServerHealth();
        }
    }
}

async function fetchServerStats() {
    if (isReconnecting) return;

    let resp;
    try {
        const fetchStartTime = performance.now();
        resp = await fetchWithTimeout('/api/stats', { headers: { 'X-Session-Token': sessionToken } });
        statPing.textContent = `${Math.round(performance.now() - fetchStartTime)} ms`;
    } catch (e) {
        statPing.textContent = '—';
        statBuffer.textContent = '—';
        statLoss.textContent = '—';
        if (isStreaming && !isReconnecting && !(await isServerAlive())) {
            returnToPairing('Server closed', true);
        }
        return;
    }

    if (resp.status === 401) {
        returnToPairing('Session expired. Pair again.', false);
        return;
    }
    if (!resp.ok) {
        returnToPairing('Server closed', true);
        return;
    }

    const data = await resp.json();
    statLoss.textContent = `${data.loss_percent.toFixed(2)}%`;
    statBuffer.textContent = `${data.buffer_ms} ms`;

    if (data.audio_device_ok === false) {
        if (lastAudioOk !== false) showToast('Audio device lost — recovering…');
        lastAudioOk = false;
    } else if (data.audio_device_ok === true) {
        if (lastAudioOk === false) showToast('Audio device recovered');
        lastAudioOk = true;
    }

    if (isStreaming && !isReconnecting && !isConnecting && !data.connected) {
        handleUnexpectedDisconnect();
    }
}

async function checkServerHealth() {
    try {
        const resp = await fetchWithTimeout('/api/stats', { headers: { 'X-Session-Token': sessionToken } });
        if (resp.status === 401) {
            returnToPairing('Session expired. Pair again.', false);
            return;
        }
        if (!resp.ok) {
            returnToPairing('Server closed', true);
        }
    } catch (e) {
        if (!(await isServerAlive())) {
            returnToPairing('Server closed', true);
        }
    }
}

function maybeShowUpdateBanner() {
    if (!serverInfo || !serverInfo.update_available || !serverInfo.latest_version) return;
    if (localStorage.getItem('dismissedUpdate') === serverInfo.latest_version) return;
    updateText.textContent = `Version ${serverInfo.latest_version} available`;
    updateLink.href = serverInfo.releases_url || '#';
    updateBanner.hidden = false;
}

function showToast(message) {
    toast.textContent = message;
    toast.classList.add('show');
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
        toast.classList.remove('show');
        toastTimer = null;
    }, 3000);
}

// ── Start ─────────────────────────────────────────────────────────────
init();
