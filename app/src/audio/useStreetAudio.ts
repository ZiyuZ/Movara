import { useEffect, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import type { Vector3 } from 'three'
import { useCamera } from '@/store/camera'
import { useInput } from '@/store/driving'
import { usePreferences } from '@/store/preferences'
import { recorder } from '@/store/recorder'
import { useUI } from '@/store/uiStore'
import { observedActor, sampleForRender } from '@/viewport/pose'
import { playback, quiet, wake } from './playback'
import { StreetMix } from './street'

export function useStreetAudio(active: boolean, center: Vector3) {
    const last = useRef(0)
    useEffect(() => quiet, [])
    useFrame(({ camera }) => {
        const out = playback()
        if (!out) return
        const now = performance.now()
        if (now - last.current < 40) return
        last.current = now
        const ui = useUI.getState()
        const sample = sampleForRender()
        const { street, view } = useCamera.getState()
        const { volume } = usePreferences.getState()
        if (
            !active ||
            !street ||
            !volume ||
            document.hidden ||
            !sample ||
            (ui.mode !== 'drive' && ui.mode !== 'simulate') ||
            (ui.reviewing
                ? !recorder.state().playing
                : ui.status !== 'connected' || ui.paused || ui.waitingForView || ui.faulted)
        )
            return quiet()
        wake(out)
        out.mix ??= new StreetMix(out.context)
        const followed =
            view === 'chase' || view === 'hood' ? observedActor(sample.to, ui.entityId) : undefined
        out.mix.update(
            sample,
            camera,
            center,
            followed,
            view === 'hood',
            ui.reviewing ? 0 : useInput.getState().throttle,
            volume,
        )
    })
}
