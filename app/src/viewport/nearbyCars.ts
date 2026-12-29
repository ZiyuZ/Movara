import type { DetailScope, LightingQuality } from '@/store/preferences'

// Metres from the driving eye. The larger radius requests a shared model
// without building a rig or increasing the number of rendered vehicles.
const levels = {
    performance: { limit: 2, reach: 42, preload: 0 },
    balanced: { limit: 5, reach: 75, preload: 155 },
    high: { limit: 8, reach: 112, preload: 210 },
    ultra: { limit: 12, reach: 140, preload: 245 },
}

// Keep the selected vehicle outside this budget. Stable membership matters
// more than exact distance ordering when two cars pass side by side.
export class NearbyCars {
    private selected = new Set<number>()
    private ids: number[] = []
    private scores: number[] = []
    private run?: string
    private limit = 0
    private reach = 0
    private preload = 0

    begin(run: string, scope: DetailScope | 'off', driving: boolean, quality: LightingQuality) {
        this.ids.length = this.scores.length = 0
        const active = scope === 'nearby' || (scope === 'drive' && driving)
        if (this.run !== run || !active) this.selected.clear()
        this.run = run
        const level = levels[quality]
        this.limit = active ? level.limit : 0
        this.reach = level.reach
        this.preload = active ? level.preload : 0
    }
    canPreload(d2: number) {
        return this.preload > 0 && d2 <= this.preload ** 2
    }
    has(id: number) {
        return this.selected.has(id)
    }
    accepts(d2: number) {
        return this.limit > 0 && d2 <= (this.reach + 10) ** 2
    }
    consider(id: number, d2: number) {
        const score = d2 * (this.has(id) ? 0.64 : 1)
        if (!this.accepts(d2) || score > this.reach ** 2) return
        let at = this.scores.length
        while (at && this.scores[at - 1] > score) at--
        if (at >= this.limit) return
        this.ids.splice(at, 0, id)
        this.scores.splice(at, 0, score)
        if (this.ids.length > this.limit) {
            this.ids.pop()
            this.scores.pop()
        }
    }
    finish() {
        const stable =
            this.selected.size === this.ids.length && this.ids.every((id) => this.has(id))
        if (!stable) {
            this.selected.clear()
            for (const id of this.ids) this.selected.add(id)
        }
        return stable
    }
}
