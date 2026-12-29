import type { JunctionPhase, JunctionSignalSnapshot, SignalColor, SignalGroup } from '@/generated'

const two: JunctionPhase[] = ['NorthSouthGreen', 'EastWestGreen']
const protectedLeft: JunctionPhase[] = [
    'NorthSouthGreen',
    'NorthSouthLeftGreen',
    'EastWestGreen',
    'EastWestLeftGreen',
]

// remaining_s describes the current interval. A red head can span several more
// intervals before its own green. AllRedTo... names the *next* release.
export function lampSeconds(
    j: JunctionSignalSnapshot,
    group: SignalGroup,
    leftOnly: boolean,
    color: SignalColor,
) {
    const { timing: t, phase, remaining_s: remaining } = j
    if (t.countdown === false || remaining == null || !Number.isFinite(remaining) || j.override_mode !== 'Auto') return
    if (j.phasing_scheme !== 'ProtectedLeft' && j.phasing_scheme !== 'TwoPhase') return
    let seconds = remaining
    if (color === 'Red') {
        const left = leftOnly && j.phasing_scheme === 'ProtectedLeft'
        const next = group + (left ? 'LeftGreen' : 'Green')
        const order = t.phase_order ?? (j.phasing_scheme === 'TwoPhase' ? two : protectedLeft)
        const clearing = phase.startsWith('AllRedTo')
        const current = clearing ? phase.slice(8) + 'Green' : phase.replace('Yellow', 'Green')
        let i = order.findIndex((g) => g === current)
        if (i < 0 || !order.some((g) => g === next)) return
        if (!clearing) {
            if (phase.endsWith('Green')) seconds += t.yellow_s
            seconds += t.all_red_s
            i = (i + 1) % order.length
        }
        while (order[i] !== next) {
            const g = order[i]
            seconds +=
                g === 'NorthSouthGreen'
                    ? t.ns_green_s
                    : g === 'NorthSouthLeftGreen'
                      ? t.ns_left_green_s
                      : g === 'EastWestGreen'
                        ? t.ew_green_s
                        : t.ew_left_green_s
            seconds += t.yellow_s + t.all_red_s
            i = (i + 1) % order.length
        }
    }
    const n = Math.max(1, Math.ceil(seconds - 1e-7))
    return n <= 99 ? n : undefined
}

// Standard seven-segment order, clockwise from the top, then the crossbar.
const digits = [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f]
export function digitMask(n?: number) {
    return n == null ? 0 : (digits[Math.floor(n / 10)] << 7) | digits[n % 10]
}
