import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import type { ClientRole, Mode } from '@/generated'

interface Preferences {
    renderer: 'auto' | 'webgl'
    city: boolean
    modelQuality: 'auto' | 'geometry'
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
            city: true,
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
export const useBackend = create<{ name?: 'WebGPU' | 'WebGL2' }>(() => ({}))
