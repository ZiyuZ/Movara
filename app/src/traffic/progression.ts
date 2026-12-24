// All times are in seconds. Offset is the start of the first stage in the common clock.
export const wrap = (t: number, cycle: number) => ((t % cycle) + cycle) % cycle
type Window = {
    mid: number
    width: number
    cycle: number
    stop: { station: number; timing: { offset_s: number } }
}
const delta = (t: number, c: number) => wrap(t + c / 2, c) - c / 2
export function travel(f: Window[], v: number, reverse = false) {
    const start = f[reverse ? f.length - 1 : 0].stop.station
    return f.map((w) => (Math.abs(w.stop.station - start) * 3.6) / v)
}

// Track departures through the longest green at each junction. Intersect circular
// intervals exactly, including bands which straddle the cycle boundary.
export function bandwidth(f: Window[], times: number[], offsets: number[]) {
    const c = f[0].cycle
    let bands = [[0, c]]
    for (const [i, w] of f.entries()) {
        const a = wrap(w.mid + offsets[i] - times[i] - w.width / 2, c),
            b = a + w.width
        const windows =
            b > c
                ? [
                      [0, b - c],
                      [a, c],
                  ]
                : [[a, b]]
        bands = bands.flatMap(([l, r]) =>
            windows.map(([x, y]) => [Math.max(l, x), Math.min(r, y)]).filter(([x, y]) => x < y),
        )
        if (!bands.length) return 0
    }
    const last = bands[bands.length - 1]
    const joined =
        bands.length > 1 && bands[0][0] === 0 && last[1] === c ? bands[0][1] + c - last[0] : 0
    return Math.max(joined, ...bands.map(([l, r]) => r - l))
}

// Anchor the first controller. Sweep the return departure phase on the 0.1s
// controller grid. At each junction share timing error between the two greens
// so the smaller clearance to a green edge is as large as possible.
export function balance(f: Window[], r: Window[], out: number[], back: number[], start: number) {
    const c = f[0].cycle
    let best = -Infinity,
        secondary = -Infinity,
        depart = 0
    const desired = f.map((w, i) => start + out[i] - w.mid)
    function fit(i: number, t: number) {
        const d = delta(t + back[i] - r[i].mid - desired[i], c)
        const x =
            Math.sign(d) *
            Math.max(0, Math.min(Math.abs(d), Math.abs(d) / 2 + (f[i].width - r[i].width) / 4))
        const offset = desired[i] + x
        const residual = delta(offset - desired[i], c)
        return {
            offset,
            a: f[i].width / 2 - Math.abs(residual),
            b: r[i].width / 2 - Math.abs(delta(d - residual, c)),
        }
    }
    for (let k = 0; k < c * 10; k++) {
        let a = Infinity,
            b = Infinity
        for (let i = 0; i < f.length; i++) {
            const score = fit(i, k / 10)
            a = Math.min(a, score.a)
            b = Math.min(b, score.b)
        }
        const score = Math.min(a, b)
        if (score > best + 1e-8 || (Math.abs(score - best) < 1e-8 && a + b > secondary)) {
            best = score
            secondary = a + b
            depart = k / 10
        }
    }
    // The common clock can shift both departures without changing either band.
    // Pin the first offset only after the relative phases have been optimized.
    const anchor = f[0].stop.timing.offset_s
    const correction = delta(anchor - fit(0, depart).offset, c)
    return {
        forward: wrap(start + correction, c),
        depart: wrap(depart + correction, c),
        offsets: f.map((_, i) =>
            i === 0
                ? anchor
                : wrap(Math.round(wrap(fit(i, depart).offset + correction, c) * 10) / 10, c),
        ),
    }
}
