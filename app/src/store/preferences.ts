import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import type { ClientRole, Mode, ModelQuality } from '@/generated'
import { demo } from '@/wasm/transport'

export type LightingQuality = 'performance' | 'balanced' | 'high' | 'ultra'
export type DetailScope = 'focus' | 'drive' | 'nearby'

export const demoPresets = {
    high: { lighting: 'high', enhancedWeather: true, detailedVehicle: true },
    performance: { lighting: 'performance', enhancedWeather: false, detailedVehicle: false },
} as const

interface Preferences {
    rearMirror: boolean
    drivePip: boolean
    sound: boolean
    volume: number
    lighting: LightingQuality
    renderer: 'auto' | 'webgl'
    enhancedWeather: boolean
    city: boolean
    scenery: 'project' | 'procedural'
    windows: 'auto' | 'on' | 'off'
    modelQuality: ModelQuality
    carlaCars: boolean
    detailedVehicle: boolean
    detailScope: DetailScope
    ortho: boolean
    satellite: boolean
    satellite3d: boolean
    scale: boolean
    clock: Mode
    dt: number
    role: ClientRole
}

export const usePreferences = create<Preferences>()(
    persist<Preferences, [], [], Partial<Preferences>>(
        () => ({
            rearMirror: true,
            drivePip: false,
            sound: true,
            volume: 60,
            renderer: 'auto',
            ...(demo
                ? demoPresets.high
                : { lighting: 'balanced' as const, enhancedWeather: false, detailedVehicle: true }),
            city: true,
            scenery: 'project',
            windows: 'auto',
            modelQuality: 'bundled',
            detailScope: 'drive',
            carlaCars: false,
            ortho: true,
            satellite: true,
            satellite3d: true,
            scale: true,
            clock: 'realtime',
            dt: 0.02,
            role: 'controller',
        }),
        {
            name: 'movara.preferences',
            version: 1,
            // The old automatic default cannot establish an explicit local asset choice.
            migrate(saved) {
                if (!saved || typeof saved !== 'object') return {}
                return {
                    ...saved,
                    modelQuality: 'modelQuality' in saved && saved.modelQuality === 'geometry'
                        ? 'geometry'
                        : 'bundled',
                }
            },
            merge(saved, defaults) {
                const prefs = Object.assign({}, defaults, saved)
                if (demo && prefs.modelQuality === 'auto') prefs.modelQuality = 'bundled'
                return prefs
            },
        },
    ),
)

// Capability of the mounted canvas, independent of the persisted preference.
export const useBackend = create<{ name?: 'WebGPU' | 'WebGL2'; recover?: () => void }>(() => ({}))
