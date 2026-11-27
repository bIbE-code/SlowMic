const invoke = window.__TAURI__?.core?.invoke;

const els = {
  title: document.getElementById('app-title'),
  tagline: document.getElementById('app-tagline'),
  status: document.getElementById('core-status'),
  labelUrl: document.getElementById('label-url'),
  labelPin: document.getElementById('label-pin'),
  labelPort: document.getElementById('label-port'),
  labelLanguage: document.getElementById('label-language'),
  labelTransparency: document.getElementById('label-transparency'),
  labelDevice: document.getElementById('label-device'),
  valUrl: document.getElementById('val-url'),
  valPin: document.getElementById('val-pin'),
  valClient: document.getElementById('val-client'),
  valAudio: document.getElementById('val-audio'),
  valPort: document.getElementById('val-port'),
  valLanguage: document.getElementById('val-language'),
  valTransparency: document.getElementById('val-transparency'),
  valDevice: document.getElementById('val-device'),
  errorBox: document.getElementById('error-box'),
  btnRefresh: document.getElementById('btn-refresh'),
  btnShutdown: document.getElementById('btn-shutdown'),
};

let translations = {};

function t(key, fallback) {
  return translations[key] || fallback || key;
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

async function refreshAll() {
  if (!invoke) {
    showError('Tauri runtime IPC is unavailable.');
    return;
  }

  try {
    const [bundle, config, state] = await Promise.all([
      invoke('get_i18n_bundle', { lang: null }),
      invoke('get_config'),
      invoke('get_core_snapshot'),
    ]);

    translations = bundle.strings || {};

    els.title.textContent = t('app.name', 'QuicMic');
    els.tagline.textContent = t('app.tagline', 'Wireless LAN Microphone Server');
    els.labelUrl.textContent = t('app.banner.url_label', 'URL');
    els.labelPin.textContent = t('app.banner.pin_label', 'Pairing PIN');
    els.labelPort.textContent = t('network.settings.port', 'Server Port');
    els.labelLanguage.textContent = t('settings.appearance.language', 'Language');
    els.labelTransparency.textContent = t('settings.appearance.glass_transparency', 'Glass Transparency');
    els.labelDevice.textContent = t('audio.settings.device', 'Output Device');

    els.valPort.textContent = String(config.network.port);
    els.valLanguage.textContent = config.appearance.language;
    els.valTransparency.textContent = `${config.appearance.glass_transparency}%`;
    els.valDevice.textContent = config.audio.device || t('audio.devices.default', 'Platform default');

    els.status.textContent = state.status;
    if (state.snapshot) {
      els.valUrl.textContent = state.snapshot.url;
      els.valPin.textContent = state.snapshot.pairing_pin;
      els.valClient.textContent = state.snapshot.connected
        ? (state.snapshot.active_transport || 'connected')
        : t('connection.status.waiting', 'Waiting');
      els.valAudio.textContent = state.snapshot.audio_device_ok
        ? t('audio.status.device_ok', 'Ready')
        : t('audio.status.device_unavailable', 'Unavailable');
    } else {
      els.valUrl.textContent = '—';
      els.valPin.textContent = '—';
      els.valClient.textContent = '—';
      els.valAudio.textContent = '—';
    }

    els.btnShutdown.disabled = state.status === 'stopped' || state.status === 'shutting_down';
    showError(state.error || null);
    return state.status;
  } catch (err) {
    showError(String(err));
    return null;
  }
}

els.btnRefresh.addEventListener('click', () => {
  void refreshAll();
});

els.btnShutdown.addEventListener('click', async () => {
  if (!invoke) return;
  els.btnShutdown.disabled = true;
  try {
    await invoke('request_core_shutdown');
    await refreshAll();
  } catch (err) {
    showError(String(err));
  }
});

window.addEventListener('DOMContentLoaded', async () => {
  const status = await refreshAll();
  if (status === 'starting') {
    setTimeout(() => {
      void refreshAll();
    }, 300);
  }
});
