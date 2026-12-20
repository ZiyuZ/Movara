import { create } from 'zustand'

export const useGamepad = create<{ pad?: { index: number; id: string } }>(() => ({}))
function connected({ gamepad }: GamepadEvent) {
    if (gamepad.mapping === 'standard')
        useGamepad.setState({ pad: { index: gamepad.index, id: gamepad.id } })
}
function disconnected({ gamepad }: GamepadEvent) {
    if (gamepad.index === useGamepad.getState().pad?.index) useGamepad.setState({ pad: undefined })
}
window.addEventListener('gamepadconnected', connected)
window.addEventListener('gamepaddisconnected', disconnected)
if (import.meta.hot)
    import.meta.hot.dispose(() => {
        window.removeEventListener('gamepadconnected', connected)
        window.removeEventListener('gamepaddisconnected', disconnected)
    })
