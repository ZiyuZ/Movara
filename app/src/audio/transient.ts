// Shape a short sound from a slice of the shared street noise. Scheduled
// sources end by themselves, so no render-loop updates or timers are needed.
export function noiseBurst(
    bus: AudioNode,
    noise: AudioBuffer,
    start: number,
    offset: number,
    level: number,
    duration: number,
    hz: number,
    endHz: number,
    type: BiquadFilterType = 'bandpass',
    q = 1.2,
    attack = 0.002,
) {
    if (level < 0.001) return
    const ctx = bus.context
    const source = new AudioBufferSourceNode(ctx, { buffer: noise })
    const filter = new BiquadFilterNode(ctx, { type, frequency: hz, Q: q })
    const envelope = new GainNode(ctx, { gain: 0 })
    source.connect(filter).connect(envelope).connect(bus)
    filter.frequency.setValueAtTime(hz, start).exponentialRampToValueAtTime(endHz, start + duration)
    envelope.gain
        .setValueAtTime(0, start)
        .linearRampToValueAtTime(level, start + attack)
        .exponentialRampToValueAtTime(0.0001, start + duration)
    source.start(start, offset, duration)
}
