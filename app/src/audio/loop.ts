export class Loop {
    private source?: AudioBufferSourceNode
    private volume?: GainNode
    constructor(
        private ctx: AudioContext,
        private output: AudioNode,
        private offset: number,
    ) {}

    set(buffer: AudioBuffer | undefined, now: number, rate: number, level: number) {
        if (this.source?.buffer !== buffer) {
            if (this.source) {
                this.volume!.gain.setTargetAtTime(0, now, 0.02)
                this.source.stop(now + 0.12)
                this.source = undefined
            }
            if (!buffer) return
            this.source = new AudioBufferSourceNode(this.ctx, {
                buffer,
                loop: true,
                playbackRate: rate,
            })
            this.volume = new GainNode(this.ctx, { gain: 0 })
            this.source.connect(this.volume).connect(this.output)
            this.source.start(now, this.offset * buffer.duration)
        }
        this.source?.playbackRate.setTargetAtTime(rate, now, 0.095)
        this.volume?.gain.setTargetAtTime(level, now, 0.065)
    }
}
