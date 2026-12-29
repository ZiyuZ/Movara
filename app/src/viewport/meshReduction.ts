import type { Reduction } from './meshReduction.worker'

type Receive = (levels: Uint32Array[]) => void

// One queue per asset library. Only transfer copies of the geometry data.
// If worker startup or simplification fails, the source mesh remains live.
export class MeshReduction {
    private worker?: Worker
    private pending = new Map<number, Receive>()
    private serial = 0
    disabled = false

    request(source: Omit<Reduction, 'id'>, receive: Receive) {
        if (this.disabled) return
        try {
            if (!this.worker) {
                const worker = new Worker(new URL('./meshReduction.worker.ts', import.meta.url), {
                    type: 'module',
                })
                this.worker = worker
                worker.onmessage = ({ data }: MessageEvent<{ id: number; levels: Uint32Array[] }>) => {
                    const update = this.pending.get(data.id)
                    this.pending.delete(data.id)
                    update?.(data.levels)
                }
                worker.onerror = () => this.dispose()
            }
            const id = ++this.serial
            this.pending.set(id, receive)
            const transfer = [source.index.buffer, source.positions.buffer]
            if (source.attributes) transfer.push(source.attributes.buffer)
            this.worker.postMessage({ id, ...source }, transfer)
        } catch {
            this.dispose()
        }
    }

    dispose() {
        this.worker?.terminate()
        this.worker = undefined
        this.pending.clear()
        this.disabled = true
    }
}
