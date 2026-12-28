import { notify } from '@/store/notices'
import { KeyboardAxes } from './keyboardAxes'
import { useGamepad } from './gamepad'
import { diagnostic } from '@/i18n'
import { create } from 'zustand'
import type { SessionClient } from '@/api/session'
import type { EgoControl, EntityKind, Frame, TurnSignal } from '@/generated'
import { useUI } from './uiStore'

const neutral: EgoControl = { throttle: 0, brake: 0, steer: 0, reverse: false, turn_signal: 'Off' }
export const useInput = create<EgoControl>(() => neutral)
const signals = new Map<string, TurnSignal>([
    ['KeyQ', 'Left'],
    ['KeyE', 'Right'],
    ['KeyH', 'Hazard'],
])
const bindings = [
    ...signals.keys(),
    'ShiftLeft',
    'ShiftRight',
    'KeyW',
    'ArrowUp',
    'KeyS',
    'ArrowDown',
    'KeyA',
    'ArrowLeft',
    'KeyD',
    'ArrowRight',
    'KeyR',
    'Space',
]
const editable =
    'input,textarea,select,[contenteditable=true],[role=combobox],[role=slider],[role=menu],[role=listbox],[role=dialog]'

// Send key edges immediately. Sample sustained pressure independently of incoming frames.
// A passive second window must never replace another driver's input with its own idle state.
export function keyboard(client: SessionClient) {
    const axes = new KeyboardAxes()
    let keyTimer: number | undefined
    let elapsed = 0
    let runningSince: number | undefined
    const keyTime = () => elapsed + (runningSince === undefined ? 0 : performance.now() - runningSince)
    const keys = new Set<string>()
    let kind: EntityKind | undefined
    let driver: number | undefined, run: string | undefined
    let active = false,
        locked = false
    let epoch = 0
    let pending = false
    let queued: EgoControl | undefined

    let raf = 0,
        reverseHeld = false
    let reverseSource: 'keyboard' | 'gamepad' | undefined
    let heldSignal: TurnSignal = 'Off'
    let indicator: TurnSignal = 'Off'
    let signalSource: 'keyboard' | 'gamepad' | undefined
    function toggleSignal(value: TurnSignal, source: 'keyboard' | 'gamepad') {
        indicator = indicator === value ? 'Off' : value
        signalSource = source
    }
    let pad = neutral
    function stopSampling() {
        if (raf) cancelAnimationFrame(raf)
        raf = 0
        reverseHeld = false
        heldSignal = 'Off'
        if (signalSource === 'gamepad') indicator = 'Off'
        if (reverseSource === 'gamepad') reverseSource = undefined
        pad = neutral
    }
    function clearKeyboard() {
        window.clearInterval(keyTimer)
        keyTimer = undefined
        keys.clear()
        axes.clear()
    }
    function invalidate() {
        stopSampling()
        reverseSource = undefined
        indicator = 'Off'
        epoch++
        clearKeyboard()
        elapsed = 0
        runningSince = undefined
        pending = active = locked = false
        queued = driver = run = undefined
        useInput.setState(neutral)
    }
    async function transmit(control: EgoControl) {
        if (driver === undefined) return
        if (pending) {
            queued = control
            return
        }
        const generation = epoch
        pending = true
        try {
            await client.submit({ SetEgoControl: { entity_id: driver, control } })
        } catch (error) {
            if (generation === epoch && error instanceof Error && error.message !== 'Stale run_id')
                notify('error', diagnostic(error))
        } finally {
            if (generation === epoch) {
                pending = false
                const next = queued
                queued = undefined
                if (next) void transmit(next)
            }
        }
    }
    function send(control: EgoControl) {
        useInput.setState(control)
        active =
            control.turn_signal !== 'Off' ||
            control.reverse ||
            !!control.throttle ||
            !!control.brake ||
            !!control.steer
        void transmit(control)
    }
    const release = () => {
        clearKeyboard()
        stopSampling()
        reverseSource = undefined
        indicator = 'Off'
        if (active) send(neutral)
    }
    const blocked = () => {
        const ui = useUI.getState()
        return (
            document.hidden ||
            ui.reviewing ||
            ui.waitingForView ||
            ui.faulted ||
            (ui.entityId != null && ui.entityId !== driver) ||
            ui.palette ||
            ui.status !== 'connected' ||
            ui.role === 'observer' ||
            ui.mode !== 'drive' ||
            document.activeElement?.closest(editable)
        )
    }
    function input(e: KeyboardEvent) {
        // Prevent Space (Emergency Brake) from accidentally activating a focused
        // Drive HUD button (e.g., Hand Back) even while paused, loading, or locked.
        if (
            e.code === 'Space' &&
            useUI.getState().mode === 'drive' &&
            document.activeElement?.closest('.drive-bar button')
        ) {
            e.preventDefault()
            if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
        }
        if (driver === undefined || !bindings.includes(e.code)) return
        if (kind !== 'Pedestrian' && e.code.startsWith('Shift')) return
        if ((kind === 'Cyclist' || kind === 'Pedestrian') && (signals.has(e.code) || e.code === 'KeyR')) return
        if (locked || blocked()) {
            release()
            return
        }
        const down = e.type === 'keydown'
        if (down && (e.ctrlKey || e.metaKey || e.altKey)) return
        e.preventDefault()
        if (e.repeat || keys.has(e.code) === down) return
        if (down) keys.add(e.code)
        else keys.delete(e.code)
        const signal = signals.get(e.code)
        if (signal && down) toggleSignal(signal, 'keyboard')
        if (e.code === 'KeyR' && !down) return
        sampleKeys(e.code === 'KeyR' ? 'keyboard' : undefined)
    }
    function sampleKeys(toggle?: 'keyboard') {
        if (blocked() || locked || driver === undefined) return release()
        if (kind === 'Pedestrian') {
            mix()
            return
        }
        axes.sample(keys, keyTime())
        mix(toggle)
        const sampling =
            runningSince !== undefined &&
            (axes.steer || (axes.throttle && axes.throttle < 1) || (axes.brake && axes.brake < 1))
        if (sampling && keyTimer === undefined)
            keyTimer = window.setInterval(sampleKeys, 1000 / 30)
        else if (!sampling && keyTimer !== undefined) {
            window.clearInterval(keyTimer)
            keyTimer = undefined
        }
    }
    function mix(toggle?: 'keyboard' | 'gamepad') {
        const prev = useInput.getState()
        if (kind === 'Pedestrian') {
            const forward = keys.has('KeyW') || keys.has('ArrowUp')
            const back = keys.has('KeyS') || keys.has('ArrowDown')
            const running = keys.has('ShiftLeft') || keys.has('ShiftRight')
            const brake = keys.has('Space') ? 1 : pad.brake
            const reverse = !brake && (forward || back ? back && !forward : pad.reverse)
            let throttle = pad.throttle
            if (brake || (forward && back)) throttle = 0
            else if (back) throttle = 1
            else if (forward) throttle = running ? 1 : 0.5
            const steer = Number(keys.has('KeyA') || keys.has('ArrowLeft')) -
                Number(keys.has('KeyD') || keys.has('ArrowRight')) || pad.steer
            if (prev.reverse !== reverse || prev.steer !== steer || prev.throttle !== throttle || prev.brake !== brake)
                send({ ...neutral, throttle, brake, steer, reverse })
            return
        }
        const brake = Math.max(pad.brake, axes.brake)
        if (toggle) reverseSource = reverseSource ? undefined : toggle
        const reverse = reverseSource !== undefined
        const throttle = brake ? 0 : Math.max(pad.throttle, axes.throttle)
        const steer = Math.round(axes.steer * 1000) / 1000 || pad.steer
        if (
            prev.turn_signal !== indicator ||
            prev.reverse !== reverse ||
            prev.steer !== steer ||
            prev.throttle !== throttle ||
            prev.brake !== brake
        )
            send({ reverse, steer, throttle, brake, turn_signal: indicator })
    }
    function sample() {
        raf = 0
        const connection = useGamepad.getState().pad
        if (!connection) return
        if (blocked() || locked || driver === undefined || !document.hasFocus()) return release()
        const gp = navigator.getGamepads()[connection.index]
        if (!gp?.connected || gp.id !== connection.id) {
            // Browsers may drop a device without delivering gamepaddisconnected.
            useGamepad.setState({ pad: undefined })
            return
        }
        const x = gp.axes[0] ?? 0,
            axis = Math.max(0, (Math.abs(x) - 0.12) / 0.88)
        const button = (i: number) => Math.round((gp.buttons[i]?.value ?? 0) * 100) / 100
        pad = {
            ...neutral,
            steer: (-Math.sign(x) * Math.round(axis * (0.45 + 0.55 * axis) * 100)) / 100,
            throttle: button(7),
            brake: button(1) > 0.5 ? 1 : button(6),
        }
        if (kind === 'Pedestrian') {
            pad.reverse = button(6) > button(7)
            pad.throttle = Math.abs(button(7) - button(6))
            pad.brake = button(1) > 0.5 ? 1 : 0
        }
        if (kind === 'Cyclist' || kind === 'Pedestrian') {
            mix()
            schedule()
            return
        }
        const signal =
            button(3) > 0.5
                ? 'Hazard'
                : button(4) > 0.5
                  ? 'Left'
                  : button(5) > 0.5
                    ? 'Right'
                    : 'Off'
        if (signal !== 'Off' && signal !== heldSignal) toggleSignal(signal, 'gamepad')
        heldSignal = signal
        const reverse = button(0) > 0.5
        mix(reverse && !reverseHeld ? 'gamepad' : undefined)
        reverseHeld = reverse
        schedule()
    }
    function schedule() {
        if (
            !raf &&
            useGamepad.getState().pad &&
            driver !== undefined &&
            !locked &&
            !blocked() &&
            document.hasFocus()
        )
            raf = requestAnimationFrame(sample)
    }
    function sync(f: Frame) {
        const ui = useUI.getState()
        const id = f.ego_entity_id
        const car = f.snapshot.entities.find((e) => e.id === id)
        const next =
            !f.faulted &&
            ui.role !== 'observer' &&
            f.session_id === ui.sessionId &&
            id !== null &&
            car?.control_mode === 'ExternalControl'
                ? id
                : undefined
        if (run !== f.run_id || next !== driver) {
            invalidate()
            kind = car?.kind
            driver = next
            run = f.run_id
        }
        locked = !!f.snapshot.active_contacts.length
        if (locked) release()
        else if (driver !== undefined && car) {
            if ('Rectangle' in car.footprint) axes.motion(car.speed, car.footprint.Rectangle.length)
            // A pause must not build up pressure. In lockstep only explicit steps
            // advance the clock, regardless of time spent inspecting the scene.
            if (f.mode === 'lockstep') {
                const previous = elapsed
                elapsed = f.sim_time * 1000
                if (keys.size && elapsed !== previous) sampleKeys()
            } else if (f.paused !== (runningSince === undefined)) {
                elapsed = keyTime()
                runningSince = f.paused ? undefined : performance.now()
                if (keys.size) sampleKeys()
            }
            schedule()
        }
    }
    const focus = () => {
        if (blocked()) release()
        else schedule()
    }
    function attach() {
        const detach = useGamepad.subscribe(() => {
            stopSampling()
            if (driver !== undefined && !locked && !blocked()) mix()
            schedule()
        })
        window.addEventListener('focus', schedule)
        const unsubscribe = useUI.subscribe((ui, prev) => {
            if (ui.status !== 'connected' || ui.faulted) {
                invalidate()
                return
            }
            if (
                ui.mode !== prev.mode ||
                ui.reviewing !== prev.reviewing ||
                ui.waitingForView ||
                ui.entityId !== prev.entityId ||
                ui.palette ||
                ui.role !== prev.role ||
                ui.sessionId !== prev.sessionId
            )
                release()
            schedule()
        })
        document.addEventListener('visibilitychange', focus)
        window.addEventListener('keydown', input, { capture: true })
        window.addEventListener('keyup', input, { capture: true })
        window.addEventListener('blur', release)
        window.addEventListener('pagehide', release)
        window.addEventListener('focusin', focus)
        return () => {
            release()
            invalidate()
            document.removeEventListener('visibilitychange', focus)
            detach()
            window.removeEventListener('focus', schedule)
            unsubscribe()
            window.removeEventListener('keydown', input, { capture: true })
            window.removeEventListener('keyup', input, { capture: true })
            window.removeEventListener('blur', release)
            window.removeEventListener('pagehide', release)
            window.removeEventListener('focusin', focus)
        }
    }
    return { sync, attach, release }
}
