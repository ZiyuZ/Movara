import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import type { ClientRole, Mode, ModelQuality } from '@/generated'

export type LightingQuality = 'performance' | 'balanced' | 'high' | 'ultra'

interface Preferences {
    lighting: LightingQuality
    renderer: 'auto' | 'webgl'
    enhancedWeather: boolean
    city: boolean
    scenery: 'project' | 'procedural'
    windows: 'auto' | 'on' | 'off'
    modelQuality: ModelQuality
    ortho: boolean
    scale: boolean
    clock: Mode
    dt: number
    role: ClientRole
}

export const usePreferences = create<Preferences>()(
    persist<Preferences>(
        () => ({
            renderer: 'auto',
            lighting: 'balanced',
            enhancedWeather: false,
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
