import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import type { ClientRole, Mode } from '@/generated'

interface Preferences {
    ortho: boolean
    scale: boolean
    clock: Mode
    dt: number
    role: ClientRole
}

export const usePreferences = create<Preferences>()(
    persist<Preferences>(
        () => ({
            ortho: true,
            scale: true,
            clock: 'realtime',
            dt: 0.02,
            role: 'controller',
        }),
        { name: 'movara.preferences' },
    ),
)
