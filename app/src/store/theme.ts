import { create } from 'zustand'
import { initialTheme, apply, key, system, type Preference } from '@/lib/appearance'

export const useTheme = create(() => initialTheme)
export function chooseTheme(value: Preference) {
    localStorage.setItem(key, value)
    useTheme.setState(apply(value))
}
function update() {
    if (useTheme.getState().preference === 'system') useTheme.setState(apply('system'))
}
system.addEventListener('change', update)
if (import.meta.hot) import.meta.hot.dispose(() => system.removeEventListener('change', update))
