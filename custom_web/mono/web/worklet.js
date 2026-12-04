/**
 * AudioWorklet processor for low-latency microphone capture.
 *
 * Runs on the dedicated audio thread — no main-thread blocking. Accumulates
 * 128-sample frames from the Web Audio API into 480-sample packets (~10ms at
 * 48kHz) and sends them as Int16 PCM via the MessagePort.
 *
 * Port protocol:
 *   main -> worklet: { type: 'gate', threshold }  (linear amplitude, 0 = off)
 *                    { type: 'gain', value }       (linear output multiplier)
 *                    { type: 'mute', muted }
 *   worklet -> main: { frame: ArrayBuffer, level, clip } (gate open)
 *                    { level }                            (gated, throttled)
 *                    { level: 0 }                         (muted heartbeat)
 */

const SAMPLES_PER_PACKET = 480;
const HEADER_BYTES = 4;
const PACKET_BYTES = HEADER_BYTES + SAMPLES_PER_PACKET * 2;
const HOLD_SECONDS = 0.25;
const SILENCE_LEVEL_EVERY = 5;
const MUTED_HEARTBEAT_EVERY = 100;

class MicProcessor extends AudioWorkletProcessor {
    constructor() {
        super();
        this.buffer = new Float32Array(SAMPLES_PER_PACKET);
        this.writePos = 0;

        this.perSampleSq = 0;
        this.lastActive = -1e9;
        this.wasOpen = false;
        this.silenceCount = 0;
        this.prevFrame = null;
        this.prevLevel = 0;
        this.muted = false;
        this.mutedTicks = 0;
        this.gain = 1;

        this.port.onmessage = (e) => {
            const d = e.data;
            if (!d) return;
            if (d.type === 'gate') {
                const linear = d.threshold || 0;
                this.perSampleSq = linear > 0 ? Math.pow(linear * 32768, 2) : 0;
            } else if (d.type === 'gain') {
                this.gain = typeof d.value === 'number' && d.value > 0 ? d.value : 1;
            } else if (d.type === 'mute') {
                this.muted = !!d.muted;
                this.prevFrame = null;
                this.wasOpen = false;
                this.lastActive = -1e9;
            }
        };
    }

    process(inputs) {
        const input = inputs[0];
        if (!input || !input[0]) return true;

        const channelData = input[0];

        for (let i = 0; i < channelData.length; i++) {
            this.buffer[this.writePos++] = channelData[i];

            if (this.writePos >= SAMPLES_PER_PACKET) {
                this.writePos = 0;
                if (this.muted) {
                    if (++this.mutedTicks >= MUTED_HEARTBEAT_EVERY) {
                        this.mutedTicks = 0;
                        this.port.postMessage({ level: 0 });
                    }
                    continue;
                }

                const frame = new ArrayBuffer(PACKET_BYTES);
                const pcm = new Int16Array(frame, HEADER_BYTES, SAMPLES_PER_PACKET);
                let sumSq = 0;
                let outSumSq = 0;
                let clipped = false;
                for (let j = 0; j < SAMPLES_PER_PACKET; j++) {
                    const raw = Math.max(-1, Math.min(1, this.buffer[j]));
                    const rawInt = raw < 0 ? raw * 0x8000 : raw * 0x7FFF;
                    sumSq += rawInt * rawInt;
                    const amplified = raw * this.gain;
                    if (amplified > 1 || amplified < -1) clipped = true;
                    const g = Math.max(-1, Math.min(1, amplified));
                    outSumSq += g * g;
                    pcm[j] = g < 0 ? g * 0x8000 : g * 0x7FFF;
                }

                const rms = Math.sqrt(outSumSq / SAMPLES_PER_PACKET);
                const level = Math.max(0, Math.min(100, rms * 300));

                const gateOff = this.perSampleSq <= 0;
                if (gateOff || sumSq >= this.perSampleSq * SAMPLES_PER_PACKET) {
                    this.lastActive = currentTime;
                }
                const open = gateOff || (currentTime - this.lastActive) < HOLD_SECONDS;

                if (open) {
                    if (!this.wasOpen && this.prevFrame) {
                        this.port.postMessage(
                            { frame: this.prevFrame, level: this.prevLevel },
                            [this.prevFrame]
                        );
                        this.prevFrame = null;
                    }
                    this.silenceCount = 0;
                    this.port.postMessage({ frame, level, clip: clipped }, [frame]);
                } else {
                    this.prevFrame = frame;
                    this.prevLevel = level;
                    if (++this.silenceCount >= SILENCE_LEVEL_EVERY) {
                        this.silenceCount = 0;
                        this.port.postMessage({ level });
                    }
                }
                this.wasOpen = open;
            }
        }

        return true;
    }
}

registerProcessor('mic-processor', MicProcessor);
