import { useEffect } from 'react'
import { create } from 'zustand'
import { usePreferences } from '@/store/preferences'
import { notify } from '@/store/notices'
import { i18n } from '@/i18n'
import type { StreetMix } from './street'

interface Output {
    context: AudioContext
    mix?: StreetMix
    idle?: number
}
// A saved preference expresses intent. Publish the output only once the
// browser has actually allowed audio. Pausing the simulation keeps that grant.
const useOutput = create<Output | undefined>(() => undefined)
export const playback = useOutput.getState
let pending: AudioContext | undefined

function unavailable() {
    setSound(false)
    notify('warning', i18n.t('Sound unavailable'))
}

function unlock(restore = false) {
    if (playback() || !usePreferences.getState().sound) return
    try {
        const context = (pending ??= new AudioContext())
        const ready = () => {
            if (pending !== context || context.state !== 'running') return
            context.onstatechange = null
            pending = undefined
            useOutput.setState({ context }, true)
            quiet()
        }
        context.onstatechange = ready
        if (context.state === 'running') ready()
        else if (!restore) {
            void context.resume().then(ready, () => {
                if (pending === context) unavailable()
            })
        }
    } catch {
        unavailable()
    }
}

export function quiet() {
    const current = playback()
    if (!current || current.idle !== undefined) return
    current.mix?.silence()
    current.idle = window.setTimeout(() => {
        if (current.context.state === 'running') void current.context.suspend()
    }, 140)
}

export function wake(current: Output) {
    if (current.idle === undefined) return
    clearTimeout(current.idle)
    current.idle = undefined
    // Queue resume even if a preceding suspend has not completed yet.
    void current.context.resume().catch(() => {
        if (current === playback()) unavailable()
    })
}

export function setSound(sound: boolean) {
    usePreferences.setState({ sound })
    if (sound) return unlock()
    dispose()
}

function dispose() {
    if (pending) {
        pending.onstatechange = null
        void pending.close()
        pending = undefined
    }
    const current = playback()
    useOutput.setState(undefined, true)
    if (!current) return
    clearTimeout(current.idle)
    current.mix?.silence()
    window.setTimeout(() => void current.context.close(), 120)
}

export function useSoundActivation() {
    useEffect(() => {
        unlock(true)
        const activate = (event: Event) => {
            // The speaker button owns this gesture. Do not enable audio
            // during capture and immediately toggle it off on click.
            if (event.target instanceof Element && event.target.closest('[data-demo-sound]')) return
            unlock()
        }
        const hide = () => {
            if (document.hidden) quiet()
        }
        document.addEventListener('visibilitychange', hide)
        document.addEventListener('click', activate, true)
        document.addEventListener('keydown', activate, true)
        return () => {
            document.removeEventListener('visibilitychange', hide)
            document.removeEventListener('click', activate, true)
            document.removeEventListener('keydown', activate, true)
            dispose()
        }
    }, [])
    return useOutput((current) => !!current)
}
