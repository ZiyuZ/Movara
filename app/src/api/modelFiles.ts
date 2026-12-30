import { apiBase, manifestUrl } from './http'
import type { AssetManifest } from '@/generated'
import { projectKey } from '@/lib/orthophoto'
import { bundled, squareFiles } from '@/lib/streetFiles'
import { downloads } from '@/store/downloads'
import { demo, packages, packageFile } from '@/wasm/transport'

export const packaged = (path: string) =>
    path.startsWith(bundled) ||
    path.startsWith('assets/vehicles/') ||
    path.startsWith('assets/carla/') ||
    (demo && path.startsWith('assets/scenes/'))

export async function readModel(path: string, signal: AbortSignal) {
    if (demo && path.startsWith('packages/')) return (await packageFile(path, signal)).arrayBuffer()
    const url = packaged(path)
        ? path
        : new URL('assets/' + path.split('/').map(encodeURIComponent).join('/'), apiBase)
    const batch = downloads(signal, [path])
    try {
        return await batch.read(url)
    } finally {
        batch.finish()
    }
}

// A renderer can take several seconds to initialize. Transfer the opening
// scene concurrently. One mounted project owns the request until the first
// consumer takes it. The viewport retains the decoded scene across panels
// and discards the transfer buffer instead of keeping two copies in memory.
export class ProjectModel {
    readonly square: boolean
    private pending?: {
        request: Promise<{ path: string; bytes: ArrayBuffer } | undefined>
        controller: AbortController
    }
    private claimed = false

    constructor(
        private name: string,
        private projectId?: string,
        private edition: keyof typeof squareFiles = 'compact',
    ) {
        this.square = projectKey(name) === 'xinjiekousquare'
    }

    private async read(signal: AbortSignal) {
        let path: string | undefined
        if (demo) {
            const mount = this.projectId && packages.get(this.projectId)
            if (mount && !mount.builtin) path = mount.scene
            else if (this.square) path = squareFiles[this.edition]
        } else {
            const reply = await fetch(manifestUrl(this.projectId), { signal })
            if (!reply.ok) throw new Error(reply.statusText)
            const { scenes }: AssetManifest = await reply.json()
            path = Object.entries(scenes).find(
                ([k]) => projectKey(k) === projectKey(this.name),
            )?.[1]
        }
        if (path) return { path, bytes: await readModel(path, signal) }
    }

    prefetch() {
        if (this.claimed || this.pending || demo) return
        const controller = new AbortController()
        const request = this.read(controller.signal)
        this.pending = { controller, request }
        // The consumer retries a failed speculative transfer on demand.
        void request.catch(() => {
            if (this.pending?.request === request) this.pending = undefined
        })
        return () => {
            if (this.pending?.request === request) {
                this.pending = undefined
                controller.abort()
            }
        }
    }

    async take(signal: AbortSignal) {
        signal.throwIfAborted()
        this.claimed = true
        const pending = this.pending
        this.pending = undefined
        if (!pending) return this.read(signal)
        const stop = () => pending.controller.abort()
        signal.addEventListener('abort', stop, { once: true })
        try {
            return await pending.request
        } finally {
            signal.removeEventListener('abort', stop)
        }
    }
}
