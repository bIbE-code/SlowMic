import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const APP_JS_PATH = path.resolve(__dirname, '../web/app.js');
const APP_JS_SOURCE = fs.readFileSync(APP_JS_PATH, 'utf8');

function deferred() {
    let resolve;
    let reject;
    const promise = new Promise((res, rej) => {
        resolve = res;
        reject = rej;
    });
    return { promise, resolve, reject };
}

function makeElement(id) {
    const classes = new Set();
    const listeners = new Map();
    return {
        id,
        value: '',
        min: '0',
        max: '100',
        textContent: '',
        hidden: false,
        disabled: false,
        href: '',
        style: {
            width: '',
            setProperty() {},
        },
        className: '',
        classList: {
            add: (...names) => names.forEach((n) => classes.add(n)),
            remove: (...names) => names.forEach((n) => classes.delete(n)),
            toggle: (n) => (classes.has(n) ? classes.delete(n) : classes.add(n)),
            contains: (n) => classes.has(n),
        },
        addEventListener(type, fn) {
            if (!listeners.has(type)) listeners.set(type, []);
            listeners.get(type).push(fn);
        },
        focus() {},
        _listeners: listeners,
        _classes: classes,
    };
}

/**
 * Load the real `web/app.js` inside an isolated VM context with configurable
 * browser API stubs (without executing the top-level `init()`).
 */
function createAppHarness(overrides = {}) {
    const elements = new Map();
    const getElementById = (id) => {
        if (!elements.has(id)) elements.set(id, makeElement(id));
        return elements.get(id);
    };

    const storage = new Map();
    const docListeners = new Map();
    const documentStub = {
        visibilityState: 'visible',
        getElementById,
        addEventListener(type, fn) {
            if (!docListeners.has(type)) docListeners.set(type, []);
            docListeners.get(type).push(fn);
        },
    };

    const stats = {
        renewCalls: 0,
        clientStateReasons: [],
        getUserMediaCalls: 0,
        audioContextCreated: [],
        mediaStreamsCreated: [],
        workletsCreated: [],
        webTransportsCreated: [],
        webSocketsCreated: [],
        wakeLockRequests: 0,
        toasts: [],
    };

    const createTrack = () => ({
        readyState: 'live',
        muted: false,
        stopped: false,
        onended: null,
        onmute: null,
        onunmute: null,
        stop() {
            this.stopped = true;
            this.readyState = 'ended';
        },
    });

    const createStream = () => {
        const track = createTrack();
        const stream = {
            _track: track,
            getAudioTracks: () => [track],
            getTracks: () => [track],
        };
        stats.mediaStreamsCreated.push(stream);
        return stream;
    };

    class MockAudioContext {
        constructor() {
            this.sampleRate = 48000;
            this.state = 'running';
            this.closed = false;
            this.onstatechange = null;
            this.audioWorklet = {
                addModule: async (mod) => {
                    if (overrides.addModule) return overrides.addModule(mod, this);
                },
            };
            stats.audioContextCreated.push(this);
        }
        createMediaStreamSource(stream) {
            return {
                stream,
                disconnected: false,
                connectedTo: null,
                connect(dest) {
                    this.connectedTo = dest;
                },
                disconnect() {
                    this.disconnected = true;
                },
            };
        }
        async resume() {
            if (overrides.onResume) return overrides.onResume(this);
            this.state = 'running';
        }
        async close() {
            this.closed = true;
            this.state = 'closed';
        }
    }

    class MockAudioWorkletNode {
        constructor(ctx, name) {
            this.ctx = ctx;
            this.name = name;
            this.disconnected = false;
            this.port = {
                onmessage: null,
                posted: [],
                postMessage: (msg) => this.port.posted.push(msg),
            };
            stats.workletsCreated.push(this);
        }
        disconnect() {
            this.disconnected = true;
        }
    }

    class MockWebTransport {
        constructor(url, opts) {
            this.url = url;
            this.opts = opts;
            this.closedCount = 0;
            this._ready = deferred();
            this._closed = deferred();
            this.ready = this._ready.promise;
            this.closed = this._closed.promise;
            this.datagrams = {
                createWritable: () => ({
                    getWriter: () => ({
                        write: () => Promise.resolve(),
                    }),
                }),
            };
            stats.webTransportsCreated.push(this);
            if (overrides.onWebTransport) overrides.onWebTransport(this);
        }
        close() {
            this.closedCount++;
            this._closed.resolve({ closeCode: 0, reason: 'closed' });
        }
    }

    class MockWebSocket {
        static CONNECTING = 0;
        static OPEN = 1;
        static CLOSING = 2;
        static CLOSED = 3;
        constructor(url) {
            this.url = url;
            this.binaryType = '';
            this.readyState = MockWebSocket.CONNECTING;
            this.onopen = null;
            this.onerror = null;
            this.onclose = null;
            this.closedCount = 0;
            stats.webSocketsCreated.push(this);
            if (overrides.onWebSocket) overrides.onWebSocket(this);
        }
        close() {
            this.closedCount++;
            this.readyState = MockWebSocket.CLOSED;
        }
        send() {}
    }

    const navigatorStub = {
        mediaDevices: {
            getUserMedia: async (constraints) => {
                stats.getUserMediaCalls++;
                if (overrides.getUserMedia) {
                    return overrides.getUserMedia(constraints, createStream);
                }
                return createStream();
            },
        },
        wakeLock: {
            request: async () => {
                stats.wakeLockRequests++;
                return {
                    addEventListener() {},
                    release: async () => {},
                };
            },
        },
    };

    const fetchStub = async (url, options = {}) => {
        if (overrides.fetch) return overrides.fetch(url, options, stats);
        if (url === '/api/renew') {
            stats.renewCalls++;
            return {
                ok: true,
                status: 200,
                json: async () => ({ success: true, token: `tok-${stats.renewCalls}` }),
            };
        }
        if (url === '/api/info') {
            return {
                ok: true,
                status: 200,
                json: async () => ({
                    cert_hash: 'AQID',
                    wt_port: 8443,
                    lan_ip: '192.168.1.42',
                    update_available: false,
                    releases_url: 'https://example.invalid',
                }),
            };
        }
        if (url === '/api/client-state') {
            const parsed = JSON.parse(options.body || '{}');
            stats.clientStateReasons.push(parsed.reason);
            return { ok: true, status: 204 };
        }
        if (url === '/api/stats') {
            return {
                ok: true,
                status: 200,
                json: async () => ({
                    loss_percent: 0,
                    buffer_ms: 10,
                    audio_device_ok: true,
                    connected: true,
                }),
            };
        }
        if (url === '/api/settings') {
            return {
                ok: true,
                status: 200,
                json: async () => ({ noise_gate: 0.003, gain: 1.0, latency_threshold: 150 }),
            };
        }
        throw new Error(`Unexpected fetch URL: ${url}`);
    };

    const context = {
        console: { log() {}, warn() {}, error() {} },
        document: documentStub,
        navigator: navigatorStub,
        location: { host: '192.168.1.42:8443', hash: '', pathname: '/', reload() {} },
        history: { replaceState() {} },
        localStorage: {
            getItem: (k) => (storage.has(k) ? storage.get(k) : null),
            setItem: (k, v) => storage.set(k, String(v)),
            removeItem: (k) => storage.delete(k),
        },
        fetch: fetchStub,
        AbortController,
        Blob,
        URL,
        Uint8Array,
        DataView,
        atob: (b64) => Buffer.from(b64, 'base64').toString('binary'),
        performance: { now: () => Date.now() },
        setTimeout,
        clearTimeout,
        setInterval: () => 0,
        clearInterval() {},
        AudioContext: MockAudioContext,
        AudioWorkletNode: MockAudioWorkletNode,
        WebSocket: MockWebSocket,
        WebTransport: MockWebTransport,
    };
    context.window = context;

    // Strip the final `init();` bootstrap call so tests control initialization cleanly.
    const sourceWithoutAutoInit = APP_JS_SOURCE.replace(/\ninit\(\);\s*$/, '\n');
    const exportsBridge = `
;globalThis.__test = {
    getState: () => ({
        isStarting,
        streamGeneration,
        isStreaming,
        isConnecting,
        isReconnecting,
        audioRecovering,
        isPowerSaveActive,
        transportType,
        sessionToken,
        micStream,
        audioContext,
        workletNode,
        transport,
        ws,
        waiterCount: audioFrameWaiters.size,
    }),
    setState: (patch) => {
        if ('serverInfo' in patch) serverInfo = patch.serverInfo;
        if ('sessionToken' in patch) sessionToken = patch.sessionToken;
        if ('isStreaming' in patch) isStreaming = patch.isStreaming;
        if ('isPowerSaveActive' in patch) isPowerSaveActive = patch.isPowerSaveActive;
        if ('audioRecovering' in patch) audioRecovering = patch.audioRecovering;
    },
    toggleMic,
    startStreaming,
    stopStreaming,
    returnToPairing,
    setupAudioGraph,
    waitForAudioFrame,
    recoverAudio,
    handleAudioInterruption,
    onPageVisible,
    connectTransport,
    connectWebTransport,
    connectWebSocket,
};
`;

    vm.createContext(context);
    vm.runInContext(sourceWithoutAutoInit + exportsBridge, context, { filename: 'web/app.js' });

    // Seed baseline serverInfo and paired token.
    context.__test.setState({
        serverInfo: { cert_hash: 'AQID', wt_port: 8443, lan_ip: '192.168.1.42' },
        sessionToken: 'tok-initial',
    });

    return {
        api: context.__test,
        stats,
        document: documentStub,
        elements,
        emitWorkletFrame: () => {
            const node = context.__test.getState().workletNode;
            assert.ok(node && node.port.onmessage, 'workletNode must be active');
            node.port.onmessage({ data: { level: 10 } });
        },
    };
}

test('audioFrameWaiters resolves concurrent waiters independently without clobbering', async () => {
    const h = createAppHarness();
    await h.api.setupAudioGraph();

    // Case 1: two concurrent waiters both resolve true on a single frame.
    const w1 = h.api.waitForAudioFrame(200);
    const w2 = h.api.waitForAudioFrame(500);
    assert.equal(h.api.getState().waiterCount, 2);
    h.emitWorkletFrame();
    assert.deepEqual(await Promise.all([w1, w2]), [true, true]);
    assert.equal(h.api.getState().waiterCount, 0);

    // Case 2: shorter timeout expiring does not delete a longer waiter.
    const shortWait = h.api.waitForAudioFrame(30);
    const longWait = h.api.waitForAudioFrame(400);
    assert.equal(await shortWait, false);
    assert.equal(h.api.getState().waiterCount, 1);
    h.emitWorkletFrame();
    assert.equal(await longWait, true);
    assert.equal(h.api.getState().waiterCount, 0);
});

test('stopStreaming cancels recoverAudio immediately without advancing rungs or leaking mic', async () => {
    const gumGate = deferred();
    let gumCount = 0;
    const h = createAppHarness({
        getUserMedia: async (_c, createStream) => {
            gumCount++;
            if (gumCount === 1) return createStream();
            await gumGate.promise;
            return createStream();
        },
    });

    await h.api.setupAudioGraph();
    h.api.setState({ isStreaming: true });
    // Put context in suspended so rung 1 runs first.
    h.api.getState().audioContext.state = 'suspended';

    const recoveryPromise = h.api.handleAudioInterruption('mic_interrupted');
    // Wait a tick for rung 1 to enter waitForAudioFrame.
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(h.api.getState().audioRecovering, true);
    assert.equal(h.api.getState().waiterCount, 1);

    // Stop streaming while rung 1 is waiting -> waiter cancels, rung 2 must NOT start.
    h.api.stopStreaming();
    await recoveryPromise;

    assert.equal(h.api.getState().waiterCount, 0);
    assert.equal(h.stats.getUserMediaCalls, 1, 'must not call getUserMedia for rung 2 after stop');
    assert.equal(h.stats.clientStateReasons.length, 0, 'cancelled recovery must not notify server');
    assert.equal(h.api.getState().micStream, null);
    assert.equal(h.api.getState().audioContext, null);
});

test('stopStreaming during rung 2 getUserMedia stops late MediaStream and skips rung 3', async () => {
    const rung2Gate = deferred();
    let gumCount = 0;
    const h = createAppHarness({
        getUserMedia: async (_c, createStream) => {
            gumCount++;
            if (gumCount === 1) return createStream();
            await rung2Gate.promise;
            return createStream();
        },
    });

    await h.api.setupAudioGraph();
    h.api.setState({ isStreaming: true });
    // Context running -> rung 1 skipped -> goes directly to rung 2 getUserMedia.
    const recoveryPromise = h.api.handleAudioInterruption('mic_interrupted');
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(h.stats.getUserMediaCalls, 2);

    h.api.stopStreaming();
    rung2Gate.resolve();
    await recoveryPromise;

    assert.equal(h.stats.mediaStreamsCreated.length, 2);
    assert.equal(h.stats.mediaStreamsCreated[1]._track.stopped, true, 'late rung 2 stream must be stopped');
    assert.equal(h.stats.audioContextCreated.length, 1, 'rung 3 must not rebuild AudioContext after stop');
    assert.equal(h.api.getState().micStream, null);
});

test('onPageVisible preserves Wake Lock while skipping duplicate wait during audioRecovering', async () => {
    const h = createAppHarness();
    await h.api.setupAudioGraph();
    h.api.setState({ isStreaming: true, isPowerSaveActive: true, audioRecovering: true });

    await h.api.onPageVisible();
    assert.equal(h.stats.wakeLockRequests, 1, 'Wake Lock must still re-acquire');
    assert.equal(h.api.getState().waiterCount, 0, 'must not add competing audioFrameWaiter');
});

test('normal interruption still escalates through rung 3 rebuild and recovers', async () => {
    let gumAttempt = 0;
    const h2 = createAppHarness({
        getUserMedia: async (_c, createStream) => {
            gumAttempt++;
            const s = createStream();
            if (gumAttempt === 2) {
                throw new Error('temporary mic busy on rung 2');
            }
            return s;
        },
    });
    await h2.api.setupAudioGraph();
    h2.api.setState({ isStreaming: true });
    h2.api.getState().micStream._track.readyState = 'ended';

    const p = h2.api.handleAudioInterruption('mic_lost');
    // Poll briefly until rung 3 creates the 2nd AudioContext and registers a waiter.
    for (let i = 0; i < 30 && h2.stats.audioContextCreated.length < 2; i++) {
        await new Promise((r) => setTimeout(r, 10));
    }
    assert.equal(h2.stats.audioContextCreated.length, 2, 'should reach rung 3 full rebuild');
    h2.emitWorkletFrame();
    await p;

    assert.equal(h2.api.getState().isStreaming, true);
    assert.ok(h2.stats.clientStateReasons.includes('audio_resumed'));
});

test('startStreaming ignores rapid double-tap during /api/renew without expiring session', async () => {
    const renewGate = deferred();
    const h = createAppHarness({
        fetch: async (url, _opts, stats) => {
            if (url === '/api/renew') {
                stats.renewCalls++;
                await renewGate.promise;
                return {
                    ok: true,
                    status: 200,
                    json: async () => ({ success: true, token: `tok-${stats.renewCalls}` }),
                };
            }
            return { ok: true, status: 200, json: async () => ({}) };
        },
        onWebTransport: (wt) => {
            queueMicrotask(() => wt._ready.resolve());
        },
    });

    const tap1 = h.api.toggleMic();
    const tap2 = h.api.toggleMic();
    renewGate.resolve();
    await Promise.all([tap1, tap2]);

    assert.equal(h.stats.renewCalls, 1, 'renewToken must run only once');
    assert.equal(h.stats.getUserMediaCalls, 1, 'getUserMedia must run only once');
    assert.equal(h.api.getState().isStreaming, true);
    assert.equal(h.api.getState().isStarting, false);
});

test('setupAudioGraph cleans up localStream and localCtx when addModule throws', async () => {
    const h = createAppHarness({
        addModule: async () => {
            throw new Error('worklet syntax error');
        },
    });

    await assert.rejects(
        () => h.api.setupAudioGraph(),
        /Audio processor failed to load/,
    );

    assert.equal(h.stats.mediaStreamsCreated.length, 1);
    assert.equal(h.stats.mediaStreamsCreated[0]._track.stopped, true, 'localStream track must be stopped');
    assert.equal(h.stats.audioContextCreated.length, 1);
    assert.equal(h.stats.audioContextCreated[0].closed, true, 'localCtx must be closed');
    assert.equal(h.api.getState().micStream, null);
    assert.equal(h.api.getState().audioContext, null);
});

test('stopStreaming during connectWebTransport prevents fallback to WebSocket', async () => {
    let createdWt = null;
    const h = createAppHarness({
        onWebTransport: (wt) => {
            createdWt = wt;
        },
    });

    const startP = h.api.startStreaming();
    for (let i = 0; i < 30 && !createdWt; i++) {
        await new Promise((r) => setTimeout(r, 5));
    }
    assert.ok(createdWt, 'WebTransport should be created');
    assert.equal(h.api.getState().isStreaming, true);

    // User taps Stop while WebTransport handshake is pending.
    h.api.stopStreaming();
    createdWt._ready.reject(new Error('aborted'));
    await startP;

    assert.equal(h.stats.webSocketsCreated.length, 0, 'cancelled WT must not fall back to WebSocket');
    assert.equal(h.api.getState().isStreaming, false);
    assert.equal(h.api.getState().isStarting, false);
    assert.equal(h.api.getState().isConnecting, false);
    assert.equal(h.elements.get('mic-btn').classList.contains('active'), false);
});

test('normal WebTransport failure still falls back to WebSocket cleanly', async () => {
    const h = createAppHarness({
        onWebTransport: (wt) => {
            queueMicrotask(() => wt._ready.reject(new Error('UDP blocked')));
        },
        onWebSocket: (ws) => {
            queueMicrotask(() => {
                ws.readyState = 1;
                if (ws.onopen) ws.onopen();
            });
        },
    });

    await h.api.startStreaming();
    assert.equal(h.stats.webTransportsCreated.length, 1);
    assert.equal(h.stats.webSocketsCreated.length, 1);
    assert.equal(h.api.getState().transportType, 'WebSocket');
    assert.equal(h.api.getState().isStreaming, true);
    assert.equal(h.api.getState().isStarting, false);
});

test('connectWebSocket settles cleanly when cancelled before late onopen or onclose-only', async () => {
    // Subcase 1: cancelled while CONNECTING, then late onopen fires.
    let ws1 = null;
    const h1 = createAppHarness({
        onWebTransport: (wt) => queueMicrotask(() => wt._ready.reject(new Error('UDP blocked'))),
        onWebSocket: (ws) => {
            ws1 = ws;
        },
    });
    const start1 = h1.api.startStreaming();
    for (let i = 0; i < 30 && !ws1; i++) {
        await new Promise((r) => setTimeout(r, 5));
    }
    assert.ok(ws1, 'WebSocket #1 should be created');
    const savedOnOpen = ws1.onopen;
    h1.api.stopStreaming();
    // Simulate browser firing onopen right after stopStreaming() closed ws1.
    if (savedOnOpen) savedOnOpen();
    await start1;

    assert.equal(ws1.onopen, null, 'stale onopen handler must be detached');
    assert.equal(ws1.onclose, null, 'stale onclose handler must be detached');
    assert.equal(h1.api.getState().transportType, 'none');
    assert.equal(h1.api.getState().isStreaming, false);
    assert.equal(h1.api.getState().isStarting, false);
    assert.equal(h1.elements.get('mic-btn').classList.contains('active'), false);

    // Subcase 2: cancelled while CONNECTING, browser fires onclose WITHOUT onerror.
    let ws2 = null;
    const h2 = createAppHarness({
        onWebTransport: (wt) => queueMicrotask(() => wt._ready.reject(new Error('UDP blocked'))),
        onWebSocket: (ws) => {
            ws2 = ws;
        },
    });
    const start2 = h2.api.startStreaming();
    for (let i = 0; i < 30 && !ws2; i++) {
        await new Promise((r) => setTimeout(r, 5));
    }
    assert.ok(ws2, 'WebSocket #2 should be created');
    h2.api.stopStreaming();
    if (ws2.onclose) ws2.onclose({ wasClean: false, code: 1006, reason: '' });
    await start2;

    assert.equal(h2.api.getState().isStreaming, false);
    assert.equal(h2.api.getState().isStarting, false);
});
