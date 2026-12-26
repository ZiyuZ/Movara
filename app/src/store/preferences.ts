import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import type { ClientRole, Mode, ModelQuality } from '@/generated'
import { demo } from '@/wasm/transport'

export type LightingQuality = 'performance' | 'balanced' | 'high' | 'ultra'

export const demoPresets = {
    high: { lighting: 'high', enhancedWeather: true, detailedVehicle: true },
    performance: { lighting: 'performance', enhancedWeather: false, detailedVehicle: false },
} as const

interface Preferences {
    sound: boolean
    volume: number
    lighting: LightingQuality
    renderer: 'auto' | 'webgl'
    enhancedWeather: boolean
    city: boolean
    scenery: 'project' | 'procedural'
    windows: 'auto' | 'on' | 'off'
    modelQuality: ModelQuality
    detailedVehicle: boolean
    ortho: boolean
    scale: boolean
    clock: Mode
    dt: number
    role: ClientRole
}

export const usePreferences = create<Preferences>()(
    persist<Preferences>(
        () => ({
            sound: false,
            volume: 60,
            renderer: 'auto',
            ...(demo
                ? demoPresets.high
                : { lighting: 'balanced' as const, enhancedWeather: false, detailedVehicle: true }),
            city: true,
            scenery: 'project',
            windows: 'auto',
            modelQuality: 'auto',
            ortho: true,
            scale: true,
            clock: 'realtime',
            dt: 0.02,
            role: 'controller',
        }),
        { name: 'movara.preferences' },
    ),
)

// Capability of the mounted canvas, independent of the persisted preference.
export const useBackend = create<{ name?: 'WebGPU' | 'WebGL2'; recover?: () => void }>(() => ({}))
