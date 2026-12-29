// A viewport owns its rigs, a vehicle asset owns its shared geometry, textures
// and bind pose. Keep idle assets in LRU order. Mounted package URLs include
// the project ID, while a local File is keyed by identity, never by name.
type Key = string | File
type Entry<T> = {
    controller: AbortController
    ready: Promise<T>
    value?: T
    refs: number
    bytes: number
}

export type TemplateLease<T> = { ready: Promise<T>; release: () => void }

export class VehicleTemplates<T extends object> {
    private entries = new Map<Key, Entry<T>>()
    private idle = new Map<Key, Entry<T>>()
    private retained = 0

    constructor(
        private maxBytes: number,
        private maxCount: number,
        private size: (template: T) => number,
        private dispose: (template: T) => void,
    ) {}

    get idleBytes() {
        return this.retained
    }

    // A warm panel can bind a completed template immediately without
    // waiting behind unrelated IO, or starting a loading notification.
    borrow(key: Key) {
        const entry = this.entries.get(key)
        if (entry?.value) return { model: entry.value, lease: this.retain(key, entry) }
    }

    acquire(key: Key, load: (signal: AbortSignal) => Promise<T>): TemplateLease<T> {
        return this.retain(key, this.entries.get(key) ?? this.start(key, load))
    }

    private retain(key: Key, entry: Entry<T>): TemplateLease<T> {
        if (this.idle.delete(key)) this.retained -= entry.bytes
        entry.refs++
        let live = true
        return {
            ready: entry.ready,
            release: () => {
                if (!live) return
                live = false
                if (--entry.refs || this.entries.get(key) !== entry) return
                if (!entry.value) {
                    this.entries.delete(key)
                    entry.controller.abort()
                    return
                }
                entry.bytes = this.size(entry.value)
                if (!Number.isFinite(entry.bytes) || entry.bytes > this.maxBytes) {
                    this.entries.delete(key)
                    this.dispose(entry.value)
                    return
                }
                this.idle.set(key, entry)
                this.retained += entry.bytes
                for (const [path, old] of this.idle) {
                    if (this.retained <= this.maxBytes && this.idle.size <= this.maxCount) break
                    this.retained -= old.bytes
                    this.idle.delete(path)
                    this.entries.delete(path)
                    this.dispose(old.value!)
                }
            },
        }
    }

    private start(key: Key, load: (signal: AbortSignal) => Promise<T>) {
        const controller = new AbortController()
        const ready = Promise.resolve().then(async () => {
            try {
                controller.signal.throwIfAborted()
                const value = await load(controller.signal)
                // Some parsers can finish after the last consumer went away.
                if (controller.signal.aborted) {
                    this.dispose(value)
                    controller.signal.throwIfAborted()
                }
                entry.value = value
                return value
            } catch (error) {
                if (this.entries.get(key) === entry) this.entries.delete(key)
                throw error
            }
        })
        const entry: Entry<T> = { controller, ready, refs: 0, bytes: 0 }
        this.entries.set(key, entry)
        return entry
    }
}
