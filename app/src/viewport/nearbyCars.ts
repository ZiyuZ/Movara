import type { DetailScope, LightingQuality } from '@/store/preferences'

// Keep the selected vehicle outside this budget. Stable membership matters
// more than exact distance ordering when two cars pass side by side.
export class NearbyCars {
    private selected = new Set<number>()
    private ids: number[] = []
    private scores: number[] = []
    private run?: string
    private limit = 0
    private reach = 0

    begin(run: string, scope: DetailScope | 'off', driving: boolean, quality: LightingQuality) {
        this.ids.length = this.scores.length = 0
        const active = scope === 'nearby' || (scope === 'drive' && driving)
        if (this.run !== run || !active) this.selected.clear()
        this.run = run
        this.limit = !active
            ? 0
            : quality === 'performance'
              ? 2
              : quality === 'balanced'
                ? 5
                : quality === 'high'
                  ? 8
                  : 12
        this.reach = quality === 'performance' ? 32 : quality === 'balanced' ? 45 : 60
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
