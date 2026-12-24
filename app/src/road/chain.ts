import type { RoadSummary } from '@/generated'

export type Link = { road: RoadSummary; reversed: boolean }
// Walk only unambiguous, tangent-continuous seams. A branch or a loop needs an explicit route.
export function chain(roads: RoadSummary[], origin: RoadSummary): Link[] {
    const seen = new Set([origin.id])
    const walk = (back: boolean) => {
        const links: Link[] = []
        let r = origin,
            reverse = back
        for (;;) {
            const a = reverse ? r.path[0] : r.path.at(-1)!,
                b = reverse ? r.path[1] : r.path.at(-2)!
            const matches: Link[] = []
            for (const road of roads) {
                if (road === r || road.roundabout) continue
                for (const reversed of [false, true]) {
                    const c = reversed ? road.path.at(-1)! : road.path[0]
                    if (Math.hypot(a.x - c.x, a.y - c.y, a.z - c.z) > 0.05) continue
                    const d = reversed ? road.path.at(-2)! : road.path[1]
                    const heading =
                        Math.atan2(a.y - b.y, a.x - b.x) - Math.atan2(d.y - c.y, d.x - c.x)
                    if (Math.cos(heading) > 0.91) matches.push({ road, reversed })
                }
            }
            if (matches.length !== 1 || seen.has(matches[0].road.id)) return links
            r = matches[0].road
            reverse = matches[0].reversed
            seen.add(r.id)
            links.push({ road: r, reversed: reverse !== back })
        }
    }
    return [...walk(true).reverse(), { road: origin, reversed: false }, ...walk(false)]
}
