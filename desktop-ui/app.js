const invoke = window.__TAURI__?.core?.invoke;
const listen = window.__TAURI__?.event?.listen;

const MAX_LOG_ENTRIES = 200;
const STATS_POLL_INTERVAL_MS = 1000;
const isMacOS = /mac/i.test(navigator.platform || navigator.userAgent || '');
const MAX_GLASS_TRANSPARENCY = isMacOS ? 90 : 100;

const RESTART_FIELD_KEYS = {
  audio_device: 'settings.field.audio_device',
  network_port: 'settings.field.network_port',
  network_bind_ip: 'settings.field.network_bind_ip',
  update_check: 'settings.field.update_check',
};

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
  glassPreviewTimer: null,
  updateCheckInFlight: false,
  lastUpdateCheckOutcome: null,
  manualUpdateInfo: null,
};

const els = {
  appTitle: document.getElementById('app-title'),
  appTagline: document.getElementById('app-tagline'),
  coreStatus: document.getElementById('core-status'),
  btnLangEn: document.getElementById('btn-lang-en'),
  btnLangKo: document.getElementById('btn-lang-ko'),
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
  labelCert: document.getElementById('label-cert'),
  valCert: document.getElementById('val-cert'),
  btnCopyCert: document.getElementById('btn-copy-cert'),
  labelClientStatus: document.getElementById('label-client-status'),
  valClient: document.getElementById('val-client'),
  labelAudioStatus: document.getElementById('label-audio-status'),
  valAudio: document.getElementById('val-audio'),
  labelStatBuffer: document.getElementById('label-stat-buffer'),
  valStatBuffer: document.getElementById('val-stat-buffer'),
  labelStatLoss: document.getElementById('label-stat-loss'),
  valStatLoss: document.getElementById('val-stat-loss'),
  labelStatRate: document.getElementById('label-stat-rate'),
  valStatRate: document.getElementById('val-stat-rate'),
  labelVu: document.getElementById('label-vu'),
  valVuDb: document.getElementById('val-vu-db'),
  vuRmsBar: document.getElementById('vu-rms-bar'),
  vuPeakMarker: document.getElementById('vu-peak-marker'),
  settingsForm: document.getElementById('settings-form'),
  headingAppearance: document.getElementById('heading-appearance'),
  labelSetLanguage: document.getElementById('label-set-language'),
  inputLanguage: document.getElementById('input-language'),
  labelSetTransparency: document.getElementById('label-set-transparency'),
  valSetTransparency: document.getElementById('val-set-transparency'),
  inputTransparency: document.getElementById('input-transparency'),
  hintTransparency: document.getElementById('hint-transparency'),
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
  btnCheckUpdates: document.getElementById('btn-check-updates'),
  updateCheckStatus: document.getElementById('update-check-status'),
  settingsFeedback: document.getElementById('settings-feedback'),
  btnSettingsReset: document.getElementById('btn-settings-reset'),
  btnSettingsSave: document.getElementById('btn-settings-save'),
  logsCount: document.getElementById('logs-count'),
  btnLogsRefresh: document.getElementById('btn-logs-refresh'),
  btnLogsClear: document.getElementById('btn-logs-clear'),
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

function clampTransparency(transparency) {
  return Math.max(0, Math.min(MAX_GLASS_TRANSPARENCY, Math.round(Number(transparency) || 0)));
}

function applyGlassCss(transparency) {
  const pct = clampTransparency(transparency);
  const tNorm = pct / 100;
  let shellAlpha;
  let cardAlpha;
  let altAlpha;
  let borderAlpha;
  let logAlpha;

  if (isMacOS) {
    // Keep the outer Liquid Glass shell translucent up to 90% while making
    // nested cards and inner boxes substantially more opaque for contrast.
    shellAlpha = pct === 0 ? 1.0 : Math.max(0.14, 0.94 - tNorm * 0.82);
    cardAlpha = pct === 0 ? 0.98 : Math.max(0.56, 0.95 - tNorm * 0.42);
    altAlpha = pct === 0 ? 0.98 : Math.max(0.68, 0.95 - tNorm * 0.30);
    borderAlpha = 0.14 + tNorm * 0.1;
    logAlpha = pct === 0 ? 0.98 : Math.max(0.70, 0.95 - tNorm * 0.28);
  } else {
    // Windows: 0% -> opaque dark tint; 100% -> cleared glass with crisp borders.
    shellAlpha = pct === 0 ? 1.0 : pct >= 100 ? 0.04 : Math.max(0.1, 0.94 - tNorm * 0.84);
    cardAlpha = pct === 0 ? 0.98 : pct >= 100 ? 0.14 : Math.max(0.18, 0.86 - tNorm * 0.68);
    altAlpha = pct === 0 ? 0.95 : pct >= 100 ? 0.16 : Math.max(0.18, 0.78 - tNorm * 0.6);
    borderAlpha = pct >= 100 ? 0.24 : 0.12 + tNorm * 0.1;
    logAlpha = pct === 0 ? 0.96 : pct >= 100 ? 0.2 : Math.max(0.24, 0.82 - tNorm * 0.58);
  }

  const root = document.documentElement.style;
  root.setProperty('--glass-bg-alpha', shellAlpha.toFixed(3));
  root.setProperty('--card-bg-alpha', cardAlpha.toFixed(3));
  root.setProperty('--card-alt-alpha', altAlpha.toFixed(3));
  root.setProperty('--glass-border-alpha', borderAlpha.toFixed(3));
  root.setProperty('--log-bg-alpha', logAlpha.toFixed(3));
}

function scheduleNativeGlassPreview(transparency) {
  if (!invoke) return;
  const pct = clampTransparency(transparency);
  clearTimeout(state.glassPreviewTimer);
  state.glassPreviewTimer = setTimeout(() => {
    void invoke('preview_glass_transparency', { transparency: pct });
  }, 45);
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
  els.appTagline.textContent = t('app.tagline', 'Wireless LAN Microphone Server');

  els.btnLangEn.classList.toggle('active', state.language === 'en');
  els.btnLangKo.classList.toggle('active', state.language === 'ko');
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
  els.labelCert.textContent = t('app.banner.cert_label', 'Cert SHA-256');
  els.labelClientStatus.textContent = t('connection.label.client', 'Client');
  els.labelAudioStatus.textContent = t('audio.settings.device', 'Output Device');
  els.labelStatBuffer.textContent = t('connection.stats.buffer', 'Buffer');
  els.labelStatLoss.textContent = t('connection.stats.loss', 'Loss');
  els.labelStatRate.textContent = t('connection.stats.sample_rate', 'Sample Rate');
  els.labelVu.textContent = t('connection.vu.label', 'Input Level');

  els.btnCopyUrl.textContent = t('common.copy', 'Copy');
  els.btnCopyPin.textContent = t('common.copy', 'Copy');
  els.btnCopyCert.textContent = t('common.copy', 'Copy');
  els.btnCopyUpdate.textContent = t('common.copy', 'Copy');

  els.headingAppearance.textContent = t('settings.section.appearance', 'Appearance');
  els.labelSetLanguage.textContent = t('settings.appearance.language', 'Language');
  els.labelSetTransparency.textContent = t(
    'settings.appearance.glass_transparency',
    'Glass Transparency',
  );
  els.hintTransparency.textContent = t(
    'settings.appearance.glass_transparency_hint',
    '0% is fully opaque, 100% is fully transparent.',
  );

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
  renderLogs();
}

function renderStatusBadge(status) {
  const labelMap = {
    starting: t('app.status.starting', 'Starting server...'),
    running: t('app.status.running', 'Server is running'),
    shutting_down: t('app.status.shutting_down', 'Shutting down server...'),
    stopped: t('app.status.stopped', 'Server stopped'),
    failed: t('app.status.failed', 'Server failed to start'),
  };
  els.coreStatus.textContent = labelMap[status] || status;
  els.coreStatus.className = 'badge';
  if (status === 'running') {
    els.coreStatus.classList.add('badge-running');
  } else if (status === 'starting' || status === 'shutting_down') {
    els.coreStatus.classList.add('badge-starting');
  } else if (status === 'failed') {
    els.coreStatus.classList.add('badge-failed');
  } else {
    els.coreStatus.classList.add('badge-neutral');
  }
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
  els.btnPrimaryPower.classList.toggle('btn-danger', running);
  els.btnPrimaryPower.classList.toggle('btn-primary', !running);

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
  const rms = Math.max(0, Math.min(1, Number(level?.rms) || 0));
  const peak = Math.max(rms, Math.min(1, Number(level?.peak) || 0));
  const rmsPct = Math.round(Math.pow(rms, 0.5) * 100);
  const peakPct = Math.round(Math.pow(peak, 0.5) * 100);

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

function formatTransportName(transport) {
  if (transport === 'web_transport') {
    return t('connection.transport.webtransport', 'WebTransport');
  }
  if (transport === 'web_socket') {
    return t('connection.transport.websocket', 'WebSocket');
  }
  return transport || t('common.unknown', 'Unknown');
}

function formatCertPreview(hash) {
  if (!hash) return '—';
  if (hash.length <= 18) return hash;
  return `${hash.slice(0, 10)}…${hash.slice(-6)}`;
}

function renderCoreState() {
  const { status, snapshot, error } = state.coreState;
  renderStatusBadge(status);
  renderControlButtons(status);
  showError(error || null);

  if (snapshot) {
    els.valUrl.textContent = snapshot.url;
    els.valUrl.title = snapshot.url;
    els.btnCopyUrl.disabled = false;

    els.valPin.textContent = snapshot.pairing_pin;
    els.btnCopyPin.disabled = false;

    els.valCert.textContent = formatCertPreview(snapshot.cert_hash_base64);
    els.valCert.title = snapshot.cert_hash_base64;
    els.btnCopyCert.disabled = !snapshot.cert_hash_base64;

    if (snapshot.connected) {
      els.valClient.textContent = t('connection.status.connected', 'Connected via {transport}', {
        transport: formatTransportName(snapshot.active_transport),
      });
      els.valClient.className = 'status-value is-ok';
    } else {
      els.valClient.textContent = t('connection.status.waiting', 'Waiting for client connection');
      els.valClient.className = 'status-value';
    }

    els.valAudio.textContent = snapshot.audio_device_ok
      ? t('audio.status.device_ok', 'Audio output device ready')
      : t(
          'audio.status.device_unavailable',
          'Audio output device unavailable; waiting to recover',
        );
    els.valAudio.className = snapshot.audio_device_ok
      ? 'status-value is-ok'
      : 'status-value is-warn';

    const stats = snapshot.stats;
    els.valStatBuffer.textContent = stats ? `${stats.buffer_ms} ms` : '—';
    els.valStatLoss.textContent = stats ? `${Number(stats.loss_percent).toFixed(1)}%` : '—';
    els.valStatRate.textContent = snapshot.source_sample_rate
      ? `${(snapshot.source_sample_rate / 1000).toFixed(1)} kHz`
      : '—';

    setVuMeter(snapshot.connected ? snapshot.audio_level : null);
    renderUpdateBanner(snapshot.update_available || state.manualUpdateInfo);
  } else {
    els.valUrl.textContent = '—';
    els.valUrl.title = '';
    els.btnCopyUrl.disabled = true;

    els.valPin.textContent = '—';
    els.btnCopyPin.disabled = true;

    els.valCert.textContent = '—';
    els.valCert.title = '';
    els.btnCopyCert.disabled = true;

    els.valClient.textContent = '—';
    els.valClient.className = 'status-value';
    els.valAudio.textContent = '—';
    els.valAudio.className = 'status-value';

    els.valStatBuffer.textContent = '—';
    els.valStatLoss.textContent = '—';
    els.valStatRate.textContent = '—';
    setVuMeter(null);
    renderUpdateBanner(state.manualUpdateInfo);
  }

  void syncQrCode(snapshot, status);
  syncStatsTimer();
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
  const effectiveTransparency = clampTransparency(config.appearance.glass_transparency);
  els.inputLanguage.value = config.appearance.language;
  els.inputTransparency.value = String(effectiveTransparency);
  renderDeviceSelect(config.audio.device || '');
  els.inputNoiseGate.value = String(Math.round(config.audio.noise_gate_db));
  els.inputGain.value = Number(config.audio.gain).toFixed(2);
  els.inputLatency.value = String(config.audio.latency_threshold_ms);
  els.inputPort.value = String(config.network.port);
  els.inputBindIp.value = config.network.bind_ip || '';
  state.settingsDirty = false;
  applyGlassCss(effectiveTransparency);
  updateSettingsReadouts();
}

function updateSettingsReadouts() {
  const transparency = Number(els.inputTransparency.value || 0);
  els.valSetTransparency.textContent = `${transparency}%`;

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

function renderLogs() {
  const list = els.logList;
  const wasNearBottom = list.scrollHeight - list.scrollTop - list.clientHeight <= 24;

  els.logsCount.textContent = t('app.logs.count', '{count} entries', {
    count: state.logs.length,
  });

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
    const original = button.textContent;
    button.textContent = t('common.copied', 'Copied');
    setTimeout(() => {
      button.textContent = t('common.copy', original || 'Copy');
    }, 1200);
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
        applyGlassCss(event.appearance.glass_transparency);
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

  els.btnLangEn.addEventListener('click', () => {
    void switchLanguage('en');
  });
  els.btnLangKo.addEventListener('click', () => {
    void switchLanguage('ko');
  });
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
  els.btnCopyCert.addEventListener('click', () => {
    void copyTextWithFeedback(els.btnCopyCert, state.coreState.snapshot?.cert_hash_base64);
  });
  els.btnCopyUpdate.addEventListener('click', () => {
    void copyTextWithFeedback(els.btnCopyUpdate, els.updateBanner.dataset.url);
  });

  els.inputLanguage.addEventListener('change', () => {
    void switchLanguage(els.inputLanguage.value);
  });

  els.inputTransparency.addEventListener('input', () => {
    state.settingsDirty = true;
    applyGlassCss(els.inputTransparency.value);
    scheduleNativeGlassPreview(els.inputTransparency.value);
    updateSettingsReadouts();
  });

  for (const input of [els.inputNoiseGate, els.inputGain, els.inputLatency]) {
    input.addEventListener('input', () => {
      state.settingsDirty = true;
      updateSettingsReadouts();
    });
  }

  for (const input of [els.inputDevice, els.inputPort, els.inputBindIp]) {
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
      scheduleNativeGlassPreview(state.config.appearance.glass_transparency);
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
      glass_transparency: clampTransparency(els.inputTransparency.value),
      language: els.inputLanguage.value,
      device: deviceRaw.trim().length > 0 ? deviceRaw : null,
      noise_gate_db: Number(els.inputNoiseGate.value),
      gain: Number(els.inputGain.value),
      latency_threshold_ms: Number(els.inputLatency.value),
      port,
      bind_ip: bindIpVal.length > 0 ? bindIpVal : null,
    };

    els.btnSettingsSave.disabled = true;
    showError(null);
    try {
      const result = await invoke('update_config', { patch });
      state.config = result.config;
      populateSettingsForm(result.config);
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
  });
}

async function init() {
  if (isMacOS) {
    document.documentElement.classList.add('platform-macos');
    els.inputTransparency.max = String(MAX_GLASS_TRANSPARENCY);
  }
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
