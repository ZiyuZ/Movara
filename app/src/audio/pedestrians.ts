// Resonant bands approximate the changing vowels of indistinct speech.
// No recordings, words or speech synthesis service are used.
const vowels = [
    [680, 1170, 2440],
    [410, 1910, 2620],
    [380, 880, 2220],
    [540, 1470, 2490],
    [300, 2120, 2880],
]

export class Conversation {
    private pitch: AudioParam
    private bands: BiquadFilterNode[]
    private syllable: AudioParam
    private level: AudioParam
    private pan: AudioParam
    private next = 0
    private speaker = 0

    constructor(ctx: AudioContext, bus: AudioNode, noise: AudioBuffer) {
        const voice = new OscillatorNode(ctx, { type: 'sawtooth', frequency: 135 })
        const breath = new AudioBufferSourceNode(ctx, { buffer: noise, loop: true })
        const source = new GainNode(ctx)
        voice.connect(source)
        breath.connect(new GainNode(ctx, { gain: 0.12 })).connect(source)
        this.pitch = voice.frequency
        const envelope = new GainNode(ctx, { gain: 0 })
        this.bands = [1, 0.72, 0.35].map((gain, i) => {
            const filter = new BiquadFilterNode(ctx, { type: 'bandpass', Q: 4 + i })
            source.connect(filter).connect(new GainNode(ctx, { gain })).connect(envelope)
            return filter
        })
        const level = new GainNode(ctx, { gain: 0 })
        const pan = new StereoPannerNode(ctx)
        envelope.connect(level).connect(pan).connect(bus)
        this.syllable = envelope.gain
        this.level = level.gain
        this.pan = pan.pan
        voice.start()
        breath.start()
    }

    update(now: number, gain: number, pan: number, count: number) {
        this.level.setTargetAtTime(gain, now, 0.12)
        if (!count) return
        this.pan.setTargetAtTime(pan, now, 0.1)
        if (now < this.next) return
        const speaker = this.speaker++ % count
        const pitch = [118, 181, 146][speaker] + Math.random() * 12
        const length = 3 + Math.floor(Math.random() * 6)
        let t = now + 0.01
        for (let i = 0; i < length; i++) {
            const dt = 0.125 + Math.random() * 0.12
            const vowel = vowels[Math.floor(Math.random() * vowels.length)]
            const f = pitch * (1.12 + Math.random() * 0.16 - (0.24 * i) / length)
            this.pitch.setTargetAtTime(f, t, 0.029)
            this.pitch.setTargetAtTime(f * 0.93, t + dt * 0.6, 0.04)
            this.bands.forEach((filter, j) => {
                filter.frequency.setTargetAtTime(vowel[j] * (1 + speaker * 0.05), t, 0.026)
            })
            this.syllable.setValueAtTime(0, t)
            this.syllable.linearRampToValueAtTime(0.5 + Math.random() * 0.5, t + 0.032)
            this.syllable.linearRampToValueAtTime(0, t + dt)
            t += dt + Math.random() * 0.035
        }
        this.next = t + 0.24 + Math.random() * 0.65
    }
}

export function footstep(
    ctx: AudioContext,
    bus: AudioNode,
    noise: AudioBuffer,
    gain: number,
    pan: number,
) {
    const now = ctx.currentTime
    const shoe = new AudioBufferSourceNode(ctx, { buffer: noise })
    const sole = new BiquadFilterNode(ctx, { frequency: 1100, Q: 3 })
    const level = new GainNode(ctx, { gain: 0 })
    shoe.connect(sole).connect(level).connect(new StereoPannerNode(ctx, { pan })).connect(bus)
    sole.frequency.exponentialRampToValueAtTime(195, now + 0.055)
    level.gain.linearRampToValueAtTime(gain, now + 0.007)
    level.gain.exponentialRampToValueAtTime(0.0001, now + 0.115)
    shoe.start(now, Math.random() * (noise.duration - 0.13), 0.13)
}
