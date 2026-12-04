const invoke = window.__TAURI__?.core?.invoke;
const listen = window.__TAURI__?.event?.listen;

const MAX_LOG_ENTRIES = 200;
const STATS_POLL_INTERVAL_MS = 1000;
const BUFFER_WINDOW_MS = 30000;
const BUFFER_GRID_INTERVAL_MS = 10000;
const VU_CLIP_THRESHOLD = 0.98;
const VU_CLIP_HOLD_MS = 250;

const RESTART_FIELD_KEYS = {
  audio_device: 'settings.field.audio_device',
  network_port: 'settings.field.network_port',
  network_bind_ip: 'settings.field.network_bind_ip',
  update_check: 'settings.field.update_check',
};

const copyResetTimers = new WeakMap();

const state = {
  build: {
    edition: 'lite',
    display_name: 'SlowMic Lite',
    version: '0.1.0',
    capabilities: { slow_dsp: false },
  },
  translations: {},
  language: 'en',
  availableLanguages: ['en', 'ko'],
  activeTab: 'connection',
  coreState: { status: 'starting', snapshot: null, error: null },
  config: null,
  audioDevices: [],
  settingsDirty: false,
  pendingRestartFields: [],
  actionInFlight: false,
  qrKeyRendered: null,
  qrRequestSeq: 0,
  logs: [],
  seenLogIds: new Set(),
  logsClearedBelowId: 0,
  statsTimer: null,
  feedbackTimer: null,
  updateCheckInFlight: false,
  lastUpdateCheckOutcome: null,
  manualUpdateInfo: null,
  bufferExpanded: false,
  bufferHistory: [],
  bufferRafId: null,
  lossExpanded: false,
  prevPacketsLost: null,
  lastLossAtMs: null,
  lossTimer: null,
  clipHoldUntilMs: 0,
};

const els = {
  appTitle: document.getElementById('app-title'),
  btnHideWindow: document.getElementById('btn-hide-window'),
  btnPrimaryPower: document.getElementById('btn-primary-power'),
  btnRestart: document.getElementById('btn-restart'),
  restartBanner: document.getElementById('restart-banner'),
  restartBannerMsg: document.getElementById('restart-banner-msg'),
  restartBannerFields: document.getElementById('restart-banner-fields'),
  btnBannerRestart: document.getElementById('btn-banner-restart'),
  updateBanner: document.getElementById('update-banner'),
  updateBannerMsg: document.getElementById('update-banner-msg'),
  updateBannerUrl: document.getElementById('update-banner-url'),
  btnCopyUpdate: document.getElementById('btn-copy-update'),
  errorBox: document.getElementById('error-box'),
  tabButtons: Array.from(document.querySelectorAll('.tab')),
  panelConnection: document.getElementById('panel-connection'),
  panelSettings: document.getElementById('panel-settings'),
  panelLogs: document.getElementById('panel-logs'),
  qrBox: document.getElementById('qr-box'),
  qrPlaceholder: document.getElementById('qr-placeholder'),
  labelUrl: document.getElementById('label-url'),
  valUrl: document.getElementById('val-url'),
  btnCopyUrl: document.getElementById('btn-copy-url'),
  labelPin: document.getElementById('label-pin'),
  valPin: document.getElementById('val-pin'),
  btnCopyPin: document.getElementById('btn-copy-pin'),
  labelAudioStatus: document.getElementById('label-audio-status'),
  valAudio: document.getElementById('val-audio'),
  labelStatBuffer: document.getElementById('label-stat-buffer'),
  btnToggleBuffer: document.getElementById('btn-toggle-buffer'),
  valStatBuffer: document.getElementById('val-stat-buffer'),
  bufferGraphDrawer: document.getElementById('buffer-graph-drawer'),
  bufferGraphCanvas: document.getElementById('buffer-graph-canvas'),
  labelStatLoss: document.getElementById('label-stat-loss'),
  btnToggleLoss: document.getElementById('btn-toggle-loss'),
  valStatLoss: document.getElementById('val-stat-loss'),
  lossDetailDrawer: document.getElementById('loss-detail-drawer'),
  valLossElapsed: document.getElementById('val-loss-elapsed'),
  labelVu: document.getElementById('label-vu'),
  valVuDb: document.getElementById('val-vu-db'),
  vuTrack: document.getElementById('vu-track'),
  vuRmsBar: document.getElementById('vu-rms-bar'),
  vuPeakMarker: document.getElementById('vu-peak-marker'),
  settingsForm: document.getElementById('settings-form'),
  headingAppearance: document.getElementById('heading-appearance'),
  labelSetLanguage: document.getElementById('label-set-language'),
  inputLanguage: document.getElementById('input-language'),
  headingAudio: document.getElementById('heading-audio'),
  labelSetDevice: document.getElementById('label-set-device'),
  btnRefreshDevices: document.getElementById('btn-refresh-devices'),
  inputDevice: document.getElementById('input-device'),
  labelSetNoiseGate: document.getElementById('label-set-noise-gate'),
  valSetNoiseGate: document.getElementById('val-set-noise-gate'),
  inputNoiseGate: document.getElementById('input-noise-gate'),
  labelSetGain: document.getElementById('label-set-gain'),
  valSetGain: document.getElementById('val-set-gain'),
  inputGain: document.getElementById('input-gain'),
  labelSetLatency: document.getElementById('label-set-latency'),
  valSetLatency: document.getElementById('val-set-latency'),
  inputLatency: document.getElementById('input-latency'),
  headingNetwork: document.getElementById('heading-network'),
  labelSetPort: document.getElementById('label-set-port'),
  inputPort: document.getElementById('input-port'),
  labelSetBindIp: document.getElementById('label-set-bind-ip'),
  inputBindIp: document.getElementById('input-bind-ip'),
  labelSetUpdateCheck: document.getElementById('label-set-update-check'),
  inputUpdateCheck: document.getElementById('input-update-check'),
  btnCheckUpdates: document.getElementById('btn-check-updates'),
  updateCheckStatus: document.getElementById('update-check-status'),
  settingsFeedback: document.getElementById('settings-feedback'),
  btnSettingsReset: document.getElementById('btn-settings-reset'),
  btnSettingsSave: document.getElementById('btn-settings-save'),
  logsCount: document.getElementById('logs-count'),
  btnLogsRefresh: document.getElementById('btn-logs-refresh'),
  btnLogsClear: document.getElementById('btn-logs-clear'),
  btnLogsCopy: document.getElementById('btn-logs-copy'),
  logList: document.getElementById('log-list'),
  logsEmpty: document.getElementById('logs-empty'),
};

function t(key, fallback, vars = null) {
  let text = state.translations[key] ?? fallback ?? key;
  if (vars) {
    for (const [name, value] of Object.entries(vars)) {
      text = text.replaceAll(`{${name}}`, String(value));
    }
  }
  return text;
}

function showError(message) {
  if (!message) {
    els.errorBox.textContent = '';
    els.errorBox.classList.add('hidden');
    return;
  }
  els.errorBox.textContent = message;
  els.errorBox.classList.remove('hidden');
}

function showFeedback(message, isError = false) {
  clearTimeout(state.feedbackTimer);
  if (!message) {
    els.settingsFeedback.textContent = '';
    els.settingsFeedback.classList.add('hidden');
    return;
  }
  els.settingsFeedback.textContent = message;
  els.settingsFeedback.classList.remove('hidden');
  els.settingsFeedback.classList.toggle('banner-error', isError);
  state.feedbackTimer = setTimeout(() => {
    els.settingsFeedback.classList.add('hidden');
  }, 2600);
}

function setActiveTab(tabName) {
  state.activeTab = tabName;
  for (const btn of els.tabButtons) {
    const active = btn.dataset.tab === tabName;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', active ? 'true' : 'false');
  }
  els.panelConnection.classList.toggle('hidden', tabName !== 'connection');
  els.panelSettings.classList.toggle('hidden', tabName !== 'settings');
  els.panelLogs.classList.toggle('hidden', tabName !== 'logs');
  syncStatsTimer();
  syncBufferGraphLoop();
  syncLossTimer();
}

function applyBuildInfo(build) {
  if (build) {
    state.build = build;
  }
  const slowDsp = Boolean(state.build?.capabilities?.slow_dsp);
  document.documentElement.classList.toggle('edition-lite', !slowDsp);
  const title = state.build?.display_name || (slowDsp ? t('app.name', 'SlowMic') : t('app.name_lite', 'SlowMic Lite'));
  document.title = title;
  if (els.appTitle) {
    els.appTitle.textContent = title;
  }
}

function applyTranslations() {
  document.documentElement.lang = state.language;
  applyBuildInfo(state.build);

  const hideLabel = t('app.tray.hide_ui', 'Hide UI');
  els.btnHideWindow.title = hideLabel;
  els.btnHideWindow.setAttribute('aria-label', hideLabel);

  const tabsByKey = {
    connection: t('app.tabs.connection', 'Connection'),
    settings: t('app.tabs.settings', 'Settings'),
    logs: t('app.tabs.logs', 'Logs'),
  };
  for (const btn of els.tabButtons) {
    btn.textContent = tabsByKey[btn.dataset.tab] || btn.textContent;
  }

  els.labelUrl.textContent = t('app.banner.url_label', 'URL');
  els.labelPin.textContent = t('app.banner.pin_label', 'Pairing PIN');
  els.labelAudioStatus.textContent = t('audio.settings.device', 'Output Device');
  els.labelStatBuffer.textContent = t('connection.stats.buffer', 'Buffer');
  els.labelStatLoss.textContent = t('connection.stats.loss', 'Loss');
  els.labelVu.textContent = t('connection.vu.label', 'Input Level');

  els.btnCopyUrl.textContent = t('common.copy', 'copy');
  els.btnCopyPin.textContent = t('common.copy', 'copy');
  els.btnCopyUpdate.textContent = t('common.copy', 'copy');
  els.btnLogsCopy.textContent = t('common.copy', 'copy');

  els.headingAppearance.textContent = t('settings.section.appearance', 'Appearance');
  els.labelSetLanguage.textContent = t('settings.appearance.language', 'Language');

  els.headingAudio.textContent = t('settings.section.audio', 'Audio');
  els.labelSetDevice.textContent = t('audio.settings.device', 'Output Device');
  els.btnRefreshDevices.textContent = t('common.refresh', 'Refresh');
  els.labelSetNoiseGate.textContent = t('audio.settings.noise_gate', 'Noise Gate');
  els.labelSetGain.textContent = t('audio.settings.gain', 'Gain');
  els.labelSetLatency.textContent = t('audio.settings.latency_threshold', 'Latency Recovery');

  els.headingNetwork.textContent = t('settings.section.network', 'Network');
  els.labelSetPort.textContent = t('network.settings.port', 'Server Port');
  els.labelSetBindIp.textContent = t('network.settings.bind_ip', 'Bind IP Address');
  els.inputBindIp.placeholder = t(
    'settings.network.bind_ip_placeholder',
    'Blank = auto-detect LAN IP',
  );
  els.labelSetUpdateCheck.textContent = t(
    'network.settings.update_check',
    'Check for Updates on Startup',
  );

  els.btnSettingsReset.textContent = t('common.reset', 'Reset');
  els.btnSettingsSave.textContent = t('common.save', 'Save');
  els.btnLogsRefresh.textContent = t('common.refresh', 'Refresh');
  els.btnLogsClear.textContent = t('common.clear', 'Clear');
  els.logsEmpty.textContent = t('app.logs.empty', 'No logs yet.');

  renderDeviceSelect(els.inputDevice.value);
  updateSettingsReadouts();
  renderRestartBanner();
  renderUpdateCheckStatus();
  renderCoreState();
  renderLossElapsed();
  renderLogs();
}

function renderControlButtons(status) {
  const busy = state.actionInFlight || status === 'starting' || status === 'shutting_down';
  const running = status === 'running';

  els.btnPrimaryPower.disabled = busy;
  els.btnRestart.disabled = busy || !running;
  els.btnBannerRestart.disabled = busy;

  els.btnPrimaryPower.textContent = running
    ? t('app.tray.stop_server', 'Stop Server')
    : t('app.tray.start_server', 'Start Server');
  els.btnPrimaryPower.classList.toggle('is-stop', running);

  const restartLabel = t('settings.restart_now', 'Restart Server');
  els.btnRestart.textContent = restartLabel;
  els.btnBannerRestart.textContent = restartLabel;
}

function renderRestartBanner() {
  if (state.pendingRestartFields.length === 0) {
    els.restartBanner.classList.add('hidden');
    return;
  }
  const translatedFields = state.pendingRestartFields
    .map((field) => {
      const key = RESTART_FIELD_KEYS[field];
      return key ? t(key, field) : field;
    })
    .join(', ');
  els.restartBannerMsg.textContent = t(
    'settings.restart_notice',
    'Some changes require restarting SlowMic to take effect.',
  );
  els.restartBannerFields.textContent = t('settings.restart_fields', 'Affected: {fields}', {
    fields: translatedFields,
  });
  els.restartBanner.classList.remove('hidden');
}

function formatVersionDisplay(version) {
  return String(version || '').replace(/^v/i, '');
}

function renderUpdateBanner(updateInfo) {
  if (!updateInfo) {
    els.updateBanner.classList.add('hidden');
    return;
  }
  els.updateBannerMsg.textContent = t('app.update.available', 'Update available: v{version}', {
    version: formatVersionDisplay(updateInfo.latest_version),
  });
  els.updateBannerUrl.textContent = updateInfo.releases_url;
  els.updateBanner.dataset.url = updateInfo.releases_url;
  els.updateBanner.classList.remove('hidden');
}

function renderUpdateCheckStatus() {
  if (!els.btnCheckUpdates || !els.updateCheckStatus) return;

  els.btnCheckUpdates.disabled = state.updateCheckInFlight;
  els.btnCheckUpdates.textContent = state.updateCheckInFlight
    ? t('network.update.checking', 'Checking for updates...')
    : t('network.update.check_button', 'Check for Updates');

  const statusEl = els.updateCheckStatus;
  statusEl.className = 'update-check-status';

  if (state.updateCheckInFlight) {
    statusEl.textContent = t('network.update.checking', 'Checking for updates...');
    return;
  }

  const outcome = state.lastUpdateCheckOutcome;
  if (!outcome) {
    statusEl.textContent = '';
    statusEl.classList.add('hidden');
    return;
  }

  if (outcome.status === 'up_to_date') {
    statusEl.textContent = t('network.update.up_to_date', 'Up to date (v{version})', {
      version: formatVersionDisplay(outcome.current_version),
    });
    statusEl.classList.add('is-ok');
  } else if (outcome.status === 'update_available') {
    statusEl.textContent = t('network.update.available', 'Update available: v{version}', {
      version: formatVersionDisplay(outcome.latest_version),
    });
    statusEl.classList.add('is-info');
  } else {
    statusEl.textContent = t('network.update.failed', 'Update check failed: {error}', {
      error: outcome.error || t('common.unknown', 'Unknown'),
    });
    statusEl.classList.add('is-error');
  }
}

async function runManualUpdateCheck() {
  if (!invoke || state.updateCheckInFlight) return;
  state.updateCheckInFlight = true;
  renderUpdateCheckStatus();
  try {
    const outcome = await invoke('check_for_updates');
    state.lastUpdateCheckOutcome = outcome;
    if (outcome?.status === 'update_available') {
      state.manualUpdateInfo = {
        latest_version: outcome.latest_version,
        releases_url: outcome.releases_url,
      };
      renderUpdateBanner(state.manualUpdateInfo);
    } else if (outcome?.status === 'up_to_date') {
      state.manualUpdateInfo = null;
      renderUpdateBanner(state.coreState.snapshot?.update_available || null);
    }
  } catch (err) {
    state.lastUpdateCheckOutcome = {
      status: 'failed',
      error: String(err),
    };
  } finally {
    state.updateCheckInFlight = false;
    renderUpdateCheckStatus();
  }
}

function clearQrBox(message) {
  state.qrKeyRendered = null;
  els.qrBox.classList.add('qr-empty');
  els.qrBox.replaceChildren(els.qrPlaceholder);
  els.qrPlaceholder.textContent = message;
}

function renderQrSvg(svgMarkup) {
  const doc = new DOMParser().parseFromString(svgMarkup, 'image/svg+xml');
  const svgEl = doc.documentElement;
  if (!svgEl || svgEl.tagName.toLowerCase() !== 'svg') {
    clearQrBox(t('connection.qr.unavailable', 'Start the server to display the pairing QR code.'));
    return;
  }
  const imported = document.importNode(svgEl, true);
  els.qrBox.classList.remove('qr-empty');
  els.qrBox.replaceChildren(imported);
}

async function syncQrCode(snapshot, status) {
  if (status !== 'running' || !snapshot) {
    clearQrBox(t('connection.qr.unavailable', 'Start the server to display the pairing QR code.'));
    return;
  }
  if (state.qrKeyRendered === snapshot.qr_payload) {
    return;
  }
  const reqSeq = ++state.qrRequestSeq;
  const targetPayload = snapshot.qr_payload;
  try {
    const svg = await invoke('get_qr_svg');
    if (
      reqSeq !== state.qrRequestSeq ||
      state.coreState.status !== 'running' ||
      state.coreState.snapshot?.qr_payload !== targetPayload
    ) {
      return;
    }
    state.qrKeyRendered = targetPayload;
    renderQrSvg(svg);
  } catch {
    if (reqSeq === state.qrRequestSeq) {
      clearQrBox(
        t('connection.qr.unavailable', 'Start the server to display the pairing QR code.'),
      );
    }
  }
}

function setVuMeter(level) {
  if (!level) {
    state.clipHoldUntilMs = 0;
  }
  const rms = Math.max(0, Math.min(1, Number(level?.rms) || 0));
  const peak = Math.max(rms, Math.min(1, Number(level?.peak) || 0));
  const rmsPct = Math.round(Math.pow(rms, 0.5) * 100);
  const peakPct = Math.round(Math.pow(peak, 0.5) * 100);

  const now = Date.now();
  if (peak >= VU_CLIP_THRESHOLD) {
    state.clipHoldUntilMs = now + VU_CLIP_HOLD_MS;
  }
  const isClipping = Boolean(level) && (peak >= VU_CLIP_THRESHOLD || now < state.clipHoldUntilMs);
  els.vuTrack.classList.toggle('is-clipping', isClipping);
  els.valVuDb.classList.toggle('is-clipping', isClipping);

  els.vuRmsBar.style.width = `${rmsPct}%`;
  els.vuPeakMarker.style.left = `${Math.min(98, peakPct)}%`;
  els.vuPeakMarker.style.opacity = peak > 0.001 ? '1' : '0';

  if (peak <= 0.0001) {
    els.valVuDb.textContent = '-∞ dB';
  } else {
    const db = Math.max(-80, 20 * Math.log10(peak));
    els.valVuDb.textContent = `${db.toFixed(1)} dB`;
  }
}

function recordBufferSample(bufferMs, nowMs) {
  state.bufferHistory.push({ t: nowMs, ms: bufferMs });
  const cutoff = nowMs - BUFFER_WINDOW_MS - 2000;
  while (state.bufferHistory.length > 0 && state.bufferHistory[0].t < cutoff) {
    state.bufferHistory.shift();
  }
}

function drawBufferGraph() {
  const canvas = els.bufferGraphCanvas;
  if (!canvas) return;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;

  const dpr = window.devicePixelRatio || 1;
  const targetW = Math.round(rect.width * dpr);
  const targetH = Math.round(rect.height * dpr);
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }

  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  const w = rect.width;
  const h = rect.height;
  const now = Date.now();
  const windowStart = now - BUFFER_WINDOW_MS;

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.fillStyle = '#000000';
  ctx.fillRect(0, 0, w, h);

  // Thin gray vertical lines advancing every 10 seconds with zero axis labels
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.12)';
  ctx.lineWidth = 1;
  const firstTick = Math.ceil(windowStart / BUFFER_GRID_INTERVAL_MS) * BUFFER_GRID_INTERVAL_MS;
  for (let tick = firstTick; tick <= now; tick += BUFFER_GRID_INTERVAL_MS) {
    const x = Math.round(((tick - windowStart) / BUFFER_WINDOW_MS) * w) + 0.5;
    ctx.beginPath();
    ctx.moveTo(x, 0);
    ctx.lineTo(x, h);
    ctx.stroke();
  }

  const points = state.bufferHistory.filter((pt) => pt.t >= windowStart - 1500);
  if (points.length === 0) {
    return;
  }

  const thresholdMs = Number(state.coreState.snapshot?.settings?.latency_threshold_ms) || 150;
  let maxMs = Math.max(100, thresholdMs);
  for (const pt of points) {
    if (pt.ms > maxMs) {
      maxMs = pt.ms;
    }
  }
  const scaleMax = maxMs * 1.15;
  const topPad = 8;
  const bottomPad = 4;
  const plotH = Math.max(1, h - topPad - bottomPad);

  const coords = points.map((pt) => {
    const x = Math.max(0, Math.min(w, ((pt.t - windowStart) / BUFFER_WINDOW_MS) * w));
    const norm = Math.max(0, Math.min(1, pt.ms / scaleMax));
    const y = h - bottomPad - norm * plotH;
    return { x, y };
  });

  // White area fill fading downward toward transparent
  const areaGrad = ctx.createLinearGradient(0, topPad, 0, h);
  areaGrad.addColorStop(0, 'rgba(255, 255, 255, 0.28)');
  areaGrad.addColorStop(1, 'rgba(255, 255, 255, 0)');

  ctx.beginPath();
  ctx.moveTo(coords[0].x, h);
  for (const pt of coords) {
    ctx.lineTo(pt.x, pt.y);
  }
  ctx.lineTo(coords[coords.length - 1].x, h);
  ctx.closePath();
  ctx.fillStyle = areaGrad;
  ctx.fill();

  // Crisp 1.25px white signal line
  ctx.beginPath();
  ctx.moveTo(coords[0].x, coords[0].y);
  for (let i = 1; i < coords.length; i += 1) {
    ctx.lineTo(coords[i].x, coords[i].y);
  }
  ctx.strokeStyle = '#ffffff';
  ctx.lineWidth = 1.25;
  ctx.stroke();

  // Glowing current point
  const last = coords[coords.length - 1];
  ctx.save();
  ctx.shadowColor = 'rgba(255, 255, 255, 0.9)';
  ctx.shadowBlur = 10;
  ctx.fillStyle = '#ffffff';
  ctx.beginPath();
  ctx.arc(last.x, last.y, 3, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

function syncBufferGraphLoop() {
  const shouldRun =
    state.bufferExpanded &&
    state.activeTab === 'connection' &&
    !document.hidden;

  if (shouldRun && state.bufferRafId === null) {
    const frame = () => {
      if (!state.bufferExpanded || state.activeTab !== 'connection' || document.hidden) {
        state.bufferRafId = null;
        return;
      }
      drawBufferGraph();
      state.bufferRafId = requestAnimationFrame(frame);
    };
    state.bufferRafId = requestAnimationFrame(frame);
  } else if (!shouldRun && state.bufferRafId !== null) {
    cancelAnimationFrame(state.bufferRafId);
    state.bufferRafId = null;
  }
}

function renderLossElapsed() {
  if (!state.lossExpanded) return;
  const stats = state.coreState.snapshot?.stats;
  if (!stats || state.coreState.status !== 'running' || !state.coreState.snapshot?.connected) {
    els.valLossElapsed.textContent = '—';
    return;
  }

  if (state.lastLossAtMs !== null) {
    const seconds = Math.max(0, Math.floor((Date.now() - state.lastLossAtMs) / 1000));
    els.valLossElapsed.textContent = t(
      'connection.stats.last_loss_ago',
      'Last loss {seconds}s ago',
      { seconds },
    );
  } else if ((Number(stats.packets_lost) || 0) > 0) {
    els.valLossElapsed.textContent = t(
      'connection.stats.loss_recorded',
      '{count} packets lost',
      { count: stats.packets_lost },
    );
  } else {
    els.valLossElapsed.textContent = t('connection.stats.no_loss', 'No packet loss');
  }
}

function syncLossTimer() {
  const shouldRun =
    state.lossExpanded &&
    state.activeTab === 'connection' &&
    !document.hidden;

  if (shouldRun) {
    renderLossElapsed();
    if (state.lossTimer === null) {
      state.lossTimer = setInterval(renderLossElapsed, 1000);
    }
  } else if (state.lossTimer !== null) {
    clearInterval(state.lossTimer);
    state.lossTimer = null;
  }
}

function renderCoreState() {
  const { status, snapshot, error } = state.coreState;
  renderControlButtons(status);
  showError(error || null);

  if (snapshot) {
    els.valUrl.textContent = snapshot.url;
    els.valUrl.title = snapshot.url;
    els.btnCopyUrl.disabled = false;

    els.valPin.textContent = snapshot.pairing_pin;
    els.btnCopyPin.disabled = false;

    if (snapshot.audio_device_ok) {
      const configuredDevice = state.config?.audio?.device;
      els.valAudio.textContent = configuredDevice || t('audio.devices.default', 'Platform default');
      els.valAudio.className = 'telemetry-value';
    } else {
      els.valAudio.textContent = t(
        'audio.status.device_unavailable',
        'Audio output device unavailable; waiting to recover',
      );
      els.valAudio.className = 'telemetry-value is-muted';
    }
    els.valAudio.title = els.valAudio.textContent;

    const stats = snapshot.stats;
    const isStreaming = status === 'running' && Boolean(snapshot.connected) && Boolean(stats);
    const now = Date.now();

    if (isStreaming) {
      recordBufferSample(Number(stats.buffer_ms) || 0, now);
      const lost = Number(stats.packets_lost) || 0;
      if (state.prevPacketsLost !== null && lost > state.prevPacketsLost) {
        state.lastLossAtMs = now;
      } else if (state.prevPacketsLost !== null && lost < state.prevPacketsLost) {
        state.lastLossAtMs = null;
      }
      state.prevPacketsLost = lost;
    } else {
      state.bufferHistory = [];
      state.prevPacketsLost = null;
      state.lastLossAtMs = null;
    }

    els.valStatBuffer.textContent = stats ? `${stats.buffer_ms} ms` : '—';
    els.valStatLoss.textContent = stats ? String(stats.packets_lost) : '—';

    setVuMeter(snapshot.connected ? snapshot.audio_level : null);
    renderUpdateBanner(snapshot.update_available || state.manualUpdateInfo);
  } else {
    els.valUrl.textContent = '—';
    els.valUrl.title = '';
    els.btnCopyUrl.disabled = true;

    els.valPin.textContent = '—';
    els.btnCopyPin.disabled = true;

    els.valAudio.textContent = '—';
    els.valAudio.title = '';
    els.valAudio.className = 'telemetry-value is-muted';

    els.valStatBuffer.textContent = '—';
    els.valStatLoss.textContent = '—';
    state.bufferHistory = [];
    state.prevPacketsLost = null;
    state.lastLossAtMs = null;
    setVuMeter(null);
    renderUpdateBanner(state.manualUpdateInfo);
  }

  renderLossElapsed();
  void syncQrCode(snapshot, status);
  syncStatsTimer();
  syncBufferGraphLoop();
  syncLossTimer();
}

function renderDeviceSelect(selectedValue) {
  const desired = selectedValue ?? state.config?.audio?.device ?? '';
  const options = new Set(state.audioDevices);
  const fragment = document.createDocumentFragment();

  const defaultOpt = document.createElement('option');
  defaultOpt.value = '';
  defaultOpt.textContent = t('audio.devices.default', 'Platform default');
  fragment.appendChild(defaultOpt);

  for (const dev of state.audioDevices) {
    const opt = document.createElement('option');
    opt.value = dev;
    opt.textContent = dev;
    fragment.appendChild(opt);
  }

  if (desired && !options.has(desired)) {
    const missingOpt = document.createElement('option');
    missingOpt.value = desired;
    missingOpt.textContent = `${desired} (${t('common.unknown', 'Unknown')})`;
    fragment.appendChild(missingOpt);
  }

  els.inputDevice.replaceChildren(fragment);
  els.inputDevice.value = desired || '';
}

function populateSettingsForm(config) {
  if (!config) return;
  els.inputLanguage.value = config.appearance.language;
  renderDeviceSelect(config.audio.device || '');
  els.inputNoiseGate.value = String(Math.round(config.audio.noise_gate_db));
  els.inputGain.value = Number(config.audio.gain).toFixed(2);
  els.inputLatency.value = String(config.audio.latency_threshold_ms);
  els.inputPort.value = String(config.network.port);
  els.inputBindIp.value = config.network.bind_ip || '';
  els.inputUpdateCheck.checked = Boolean(config.network.enable_update_check);
  state.settingsDirty = false;
  updateSettingsReadouts();
}

function updateSettingsReadouts() {
  const ngDb = Number(els.inputNoiseGate.value || -100);
  els.valSetNoiseGate.textContent = ngDb <= -100 ? t('common.off', 'Off') : `${ngDb} dB`;

  const gain = Number(els.inputGain.value || 1);
  els.valSetGain.textContent = `${gain.toFixed(2)}x`;

  const latency = Number(els.inputLatency.value || 150);
  els.valSetLatency.textContent = `${latency} ms`;
}

function syncStatsTimer() {
  const shouldPoll =
    state.coreState.status === 'running' &&
    Boolean(state.coreState.snapshot?.connected) &&
    !document.hidden &&
    state.activeTab === 'connection';

  if (shouldPoll && state.statsTimer === null) {
    state.statsTimer = setInterval(() => {
      void refreshSnapshotOnly();
    }, STATS_POLL_INTERVAL_MS);
  } else if (!shouldPoll && state.statsTimer !== null) {
    clearInterval(state.statsTimer);
    state.statsTimer = null;
  }
}

async function refreshSnapshotOnly() {
  if (!invoke) return;
  try {
    state.coreState = await invoke('get_core_snapshot');
    renderCoreState();
  } catch {
    // Ignore transient polling failures; event stream or manual action handles recovery.
  }
}

async function loadI18nBundle(lang = null) {
  if (!invoke) return;
  const bundle = await invoke('get_i18n_bundle', { lang });
  state.language = bundle.language || 'en';
  state.availableLanguages = bundle.available_languages || ['en', 'ko'];
  state.translations = bundle.strings || {};
  applyTranslations();
}

async function loadDevices() {
  if (!invoke) return;
  state.audioDevices = await invoke('list_audio_devices');
  renderDeviceSelect(els.inputDevice.value || state.config?.audio?.device || '');
}

async function loadConfig() {
  if (!invoke) return;
  state.config = await invoke('get_config');
  populateSettingsForm(state.config);
}

function formatLogTime(timestampMs) {
  const date = new Date(timestampMs);
  const hh = String(date.getHours()).padStart(2, '0');
  const mm = String(date.getMinutes()).padStart(2, '0');
  const ss = String(date.getSeconds()).padStart(2, '0');
  return `${hh}:${mm}:${ss}`;
}

function appendLogEntry(entry) {
  if (!entry || entry.id <= state.logsClearedBelowId || state.seenLogIds.has(entry.id)) {
    return false;
  }
  state.seenLogIds.add(entry.id);
  state.logs.push(entry);
  if (state.logs.length > MAX_LOG_ENTRIES) {
    const removed = state.logs.splice(0, state.logs.length - MAX_LOG_ENTRIES);
    for (const item of removed) {
      state.seenLogIds.delete(item.id);
    }
  }
  return true;
}

function formatLogsForClipboard() {
  return state.logs
    .map((entry) => {
      const time = formatLogTime(entry.timestamp_ms);
      const lvl = String(entry.level || 'info').toUpperCase();
      const target = entry.target ? ` [${entry.target}]` : '';
      return `${time} [${lvl}]${target} ${entry.message}`;
    })
    .join('\n');
}

function renderLogs() {
  const list = els.logList;
  const wasNearBottom = list.scrollHeight - list.scrollTop - list.clientHeight <= 24;

  els.logsCount.textContent = t('app.logs.count', '{count} entries', {
    count: state.logs.length,
  });
  els.btnLogsCopy.disabled = state.logs.length === 0;

  if (state.logs.length === 0) {
    list.replaceChildren(els.logsEmpty);
    return;
  }

  const fragment = document.createDocumentFragment();
  for (const entry of state.logs) {
    const row = document.createElement('div');
    row.className = 'log-row';

    const time = document.createElement('span');
    time.className = 'log-time';
    time.textContent = formatLogTime(entry.timestamp_ms);

    const lvl = document.createElement('span');
    lvl.className = `log-lvl log-lvl-${entry.level}`;
    lvl.textContent = String(entry.level || 'info').toUpperCase();

    const msg = document.createElement('span');
    msg.className = 'log-msg';
    msg.textContent = entry.target ? `[${entry.target}] ${entry.message}` : entry.message;

    row.append(time, lvl, msg);
    fragment.appendChild(row);
  }

  list.replaceChildren(fragment);
  if (wasNearBottom) {
    list.scrollTop = list.scrollHeight;
  }
}

async function loadLogs() {
  if (!invoke) return;
  const entries = await invoke('get_recent_logs', { limit: MAX_LOG_ENTRIES });
  let added = false;
  for (const entry of entries) {
    if (appendLogEntry(entry)) {
      added = true;
    }
  }
  if (added || state.logs.length === 0) {
    renderLogs();
  }
}

async function copyTextWithFeedback(button, text) {
  if (!text || !navigator.clipboard?.writeText) return;
  try {
    await navigator.clipboard.writeText(text);
    const prevTimer = copyResetTimers.get(button);
    if (prevTimer) {
      clearTimeout(prevTimer);
    }
    button.textContent = t('common.copied', 'copied');
    const timer = setTimeout(() => {
      button.textContent = t('common.copy', 'copy');
      copyResetTimers.delete(button);
    }, 1200);
    copyResetTimers.set(button, timer);
  } catch (err) {
    showError(String(err));
  }
}

async function runPowerAction(commandName) {
  if (!invoke || state.actionInFlight) return;
  state.actionInFlight = true;
  renderControlButtons(state.coreState.status);
  try {
    const nextState = await invoke(commandName);
    state.coreState = nextState;
    if (
      (commandName === 'start_core' || commandName === 'restart_core') &&
      nextState.status === 'running'
    ) {
      state.pendingRestartFields = [];
      renderRestartBanner();
    }
    renderCoreState();
  } catch (err) {
    showError(String(err));
  } finally {
    state.actionInFlight = false;
    renderControlButtons(state.coreState.status);
  }
}

async function switchLanguage(nextLang) {
  if (!invoke || !nextLang || nextLang === state.language) return;
  try {
    const result = await invoke('update_config', {
      patch: { language: nextLang },
    });
    state.config = result.config;
    els.inputLanguage.value = result.config.appearance.language;
    await loadI18nBundle(result.config.appearance.language);
  } catch (err) {
    showError(String(err));
    if (state.config) {
      els.inputLanguage.value = state.config.appearance.language;
    }
  }
}

function handleCoreEvent(event) {
  if (!event || !event.type) return;

  switch (event.type) {
    case 'audio_level':
      if (state.coreState.status === 'running') {
        setVuMeter(event.level);
      }
      break;
    case 'log':
      if (appendLogEntry(event.entry)) {
        renderLogs();
      }
      break;
    case 'settings_changed':
      if (state.config) {
        state.config.audio.noise_gate_db = event.settings.noise_gate_db;
        state.config.audio.gain = event.settings.gain;
        state.config.audio.latency_threshold_ms = event.settings.latency_threshold_ms;
        if (!state.settingsDirty) {
          populateSettingsForm(state.config);
        }
      }
      break;
    case 'language_changed':
      if (event.language && event.language !== state.language) {
        if (state.config) {
          state.config.appearance.language = event.language;
          els.inputLanguage.value = event.language;
        }
        void loadI18nBundle(event.language);
      }
      break;
    case 'appearance_changed':
      if (state.config && event.appearance) {
        state.config.appearance = { ...event.appearance };
        if (!state.settingsDirty) {
          populateSettingsForm(state.config);
        }
      }
      break;
    case 'update_available':
      if (state.coreState.snapshot) {
        state.coreState.snapshot.update_available = event.info;
      }
      renderUpdateBanner(event.info);
      break;
    case 'client_paired':
    case 'client_connected':
    case 'client_disconnected':
    case 'client_audio_state':
    case 'audio_device_status_changed':
    case 'lifecycle_changed':
      void refreshSnapshotOnly();
      break;
    default:
      break;
  }
}

async function registerEventListeners() {
  if (!listen) return;
  await Promise.all([
    listen('slowmic://status-changed', ({ payload }) => {
      if (!payload) return;
      const prevStatus = state.coreState.status;
      state.coreState = payload;
      applyBuildInfo(payload.build);
      if (prevStatus === 'starting' && payload.status === 'running') {
        state.pendingRestartFields = [];
        renderRestartBanner();
      }
      renderCoreState();
    }),
    listen('slowmic://core-event', ({ payload }) => {
      handleCoreEvent(payload);
    }),
    listen('slowmic://resync', () => {
      void refreshSnapshotOnly();
      void loadLogs();
    }),
  ]);
}

function wireEvents() {
  for (const btn of els.tabButtons) {
    btn.addEventListener('click', () => {
      setActiveTab(btn.dataset.tab);
    });
  }

  els.btnHideWindow.addEventListener('click', () => {
    if (invoke) {
      void invoke('hide_window');
    }
  });

  els.btnPrimaryPower.addEventListener('click', () => {
    const running = state.coreState.status === 'running';
    void runPowerAction(running ? 'stop_core' : 'start_core');
  });

  els.btnRestart.addEventListener('click', () => {
    void runPowerAction('restart_core');
  });

  els.btnBannerRestart.addEventListener('click', () => {
    void runPowerAction('restart_core');
  });

  els.btnCopyUrl.addEventListener('click', () => {
    void copyTextWithFeedback(els.btnCopyUrl, state.coreState.snapshot?.url);
  });
  els.btnCopyPin.addEventListener('click', () => {
    void copyTextWithFeedback(els.btnCopyPin, state.coreState.snapshot?.pairing_pin);
  });
  els.btnCopyUpdate.addEventListener('click', () => {
    void copyTextWithFeedback(els.btnCopyUpdate, els.updateBanner.dataset.url);
  });

  els.btnToggleBuffer.addEventListener('click', () => {
    state.bufferExpanded = !state.bufferExpanded;
    els.btnToggleBuffer.setAttribute('aria-expanded', state.bufferExpanded ? 'true' : 'false');
    els.bufferGraphDrawer.classList.toggle('hidden', !state.bufferExpanded);
    syncBufferGraphLoop();
  });

  els.btnToggleLoss.addEventListener('click', () => {
    state.lossExpanded = !state.lossExpanded;
    els.btnToggleLoss.setAttribute('aria-expanded', state.lossExpanded ? 'true' : 'false');
    els.lossDetailDrawer.classList.toggle('hidden', !state.lossExpanded);
    syncLossTimer();
  });

  els.inputLanguage.addEventListener('change', () => {
    void switchLanguage(els.inputLanguage.value);
  });

  for (const input of [els.inputNoiseGate, els.inputGain, els.inputLatency]) {
    input.addEventListener('input', () => {
      state.settingsDirty = true;
      updateSettingsReadouts();
    });
  }

  for (const input of [els.inputDevice, els.inputPort, els.inputBindIp, els.inputUpdateCheck]) {
    input.addEventListener('change', () => {
      state.settingsDirty = true;
    });
  }

  els.btnCheckUpdates.addEventListener('click', () => {
    void runManualUpdateCheck();
  });

  els.btnRefreshDevices.addEventListener('click', () => {
    void loadDevices().catch((err) => showError(String(err)));
  });

  els.btnSettingsReset.addEventListener('click', () => {
    if (state.config) {
      populateSettingsForm(state.config);
      showFeedback('');
    }
  });

  els.settingsForm.addEventListener('submit', async (event) => {
    event.preventDefault();
    if (!invoke) return;

    const port = Number.parseInt(els.inputPort.value, 10);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      showError('Server port must be an integer between 1 and 65535.');
      return;
    }

    const deviceRaw = els.inputDevice.value;
    const bindIpVal = els.inputBindIp.value.trim();

    const patch = {
      language: els.inputLanguage.value,
      device: deviceRaw.trim().length > 0 ? deviceRaw : null,
      noise_gate_db: Number(els.inputNoiseGate.value),
      gain: Number(els.inputGain.value),
      latency_threshold_ms: Number(els.inputLatency.value),
      port,
      bind_ip: bindIpVal.length > 0 ? bindIpVal : null,
      enable_update_check: Boolean(els.inputUpdateCheck.checked),
    };

    els.btnSettingsSave.disabled = true;
    showError(null);
    try {
      const result = await invoke('update_config', { patch });
      state.config = result.config;
      populateSettingsForm(result.config);
      renderCoreState();
      showFeedback(t('settings.saved', 'Settings saved.'));

      if (result.restart_required && Array.isArray(result.restart_fields)) {
        const merged = new Set(state.pendingRestartFields);
        for (const field of result.restart_fields) {
          merged.add(field);
        }
        state.pendingRestartFields = Array.from(merged);
        renderRestartBanner();
      }
    } catch (err) {
      showError(String(err));
    } finally {
      els.btnSettingsSave.disabled = false;
    }
  });

  els.btnLogsRefresh.addEventListener('click', () => {
    void loadLogs().catch((err) => showError(String(err)));
  });

  els.btnLogsClear.addEventListener('click', () => {
    const lastId = state.logs.length > 0 ? state.logs[state.logs.length - 1].id : 0;
    if (lastId > state.logsClearedBelowId) {
      state.logsClearedBelowId = lastId;
    }
    state.logs = [];
    state.seenLogIds.clear();
    renderLogs();
  });

  els.btnLogsCopy.addEventListener('click', () => {
    if (state.logs.length === 0) return;
    void copyTextWithFeedback(els.btnLogsCopy, formatLogsForClipboard());
  });

  document.addEventListener('visibilitychange', () => {
    const visible = !document.hidden;
    if (invoke) {
      void invoke('set_vu_active', { enabled: visible });
    }
    if (visible) {
      void refreshSnapshotOnly();
      void loadLogs();
    }
    syncStatsTimer();
    syncBufferGraphLoop();
    syncLossTimer();
  });
}

async function init() {
  wireEvents();

  if (!invoke) {
    showError('Tauri runtime IPC is unavailable.');
    return;
  }

  try {
    await registerEventListeners();
    await invoke('set_vu_active', { enabled: !document.hidden });

    const [bundle, config, snapshotState, devices, recentLogs] = await Promise.all([
      invoke('get_i18n_bundle', { lang: null }),
      invoke('get_config'),
      invoke('get_core_snapshot'),
      invoke('list_audio_devices'),
      invoke('get_recent_logs', { limit: MAX_LOG_ENTRIES }),
    ]);

    state.language = bundle.language || 'en';
    state.availableLanguages = bundle.available_languages || ['en', 'ko'];
    state.translations = bundle.strings || {};
    state.config = config;
    state.audioDevices = devices || [];
    state.coreState = snapshotState;

    applyBuildInfo(snapshotState?.build);
    for (const entry of recentLogs || []) {
      appendLogEntry(entry);
    }

    applyTranslations();
    populateSettingsForm(config);
    renderCoreState();
    renderLogs();
  } catch (err) {
    showError(String(err));
  }
}

window.addEventListener('DOMContentLoaded', () => {
  void init();
});
