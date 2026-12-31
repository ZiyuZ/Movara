import { create } from 'zustand'

type Phase = 'Initializing renderer' | 'Loading street scene' | 'Loading 3D assets'
type Progress = { phase: Phase; loaded: number; total: number; owner?: symbol }
export const useLoading = create<Progress>(() => ({
    phase: 'Initializing renderer',
    loaded: 0,
    total: 0,
}))

// Concurrent street resources and actor models share one progress indicator.
const jobs = new Set<Progress>()
let completed = 0
export function startLoading(phase: Phase, total = 1) {
    const job = { owner: Symbol(), phase, total, loaded: 0 }
    jobs.add(job)
    function publish() {
        const current = [...jobs].at(-1)
        let loaded = completed,
            total = completed
        for (const task of jobs) {
            loaded += task.loaded
            total += task.total
        }
        useLoading.setState({
            owner: current?.owner,
            phase: current?.phase ?? phase,
            loaded,
            total,
        })
    }
    publish()
    return {
        add(count: number) {
            job.total += count
            publish()
        },
        advance() {
            job.loaded++
            publish()
        },
        finish() {
            if (!jobs.delete(job)) return
            completed = jobs.size ? completed + job.total : 0
            publish()
        },
    }
}

type PreparationPhase =
    | 'Loading 3D assets'
    | 'Loading street scene'
    | 'Loading project model'
    | 'Decoding project model'
    | 'Building city layout'
    | 'Loading materials and trees'
    | 'Processing materials'
    | 'Compiling 3D scene'
    | 'Rendering first frame'
export type WeatherPhase =
    | 'Loading enhanced weather'
    | 'Preparing clouds'
    | 'Preparing sky lighting'
    | 'Compiling weather shaders'
    | 'Rendering first frame'
export type EffectPhase = 'Preparing rain' | 'Preparing snow' | 'Preparing windshield'

export const usePreparation = create<{
    /** The opening map can cover an already prepared 3D frame. */
    overview?: boolean
    effect?: { phase: EffectPhase; stage: 'requested' | 'rendering' | 'submitted' }
    weather?: { phase: WeatherPhase; progress?: number }
    switching?: 'starting' | 'applying' | 'presenting'
    preload: boolean
    active: boolean
    phase: PreparationPhase
    // Completion of the named phase only. There is no reliable total across phases.
    progress?: number
}>(() => ({ preload: false, active: false, phase: 'Loading street scene' }))

export function phasePercent(fraction?: number) {
    if (fraction === undefined || !Number.isFinite(fraction)) return undefined
    return Math.floor(100 * Math.min(1, Math.max(0, fraction)))
}

export function reportPreparation(phase: PreparationPhase, fraction?: number) {
    const progress = phasePercent(fraction)
    const current = usePreparation.getState()
    if (current.phase !== phase || current.progress !== progress)
        usePreparation.setState({ phase, progress })
}

export function preparingView(state: ReturnType<typeof usePreparation.getState>) {
    return state.active || !!state.weather || !!state.switching
}
