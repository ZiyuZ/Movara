import { create } from 'zustand'

type Theme = 'light' | 'dark'
type Preference = Theme | 'system'
const key = 'movara.theme'
const saved = localStorage.getItem(key)
const system = matchMedia('(prefers-color-scheme: dark)')
function apply(preference: Preference) {
    const theme: Theme = preference === 'system' ? (system.matches ? 'dark' : 'light') : preference
    document.documentElement.classList.toggle('dark', theme === 'dark')
    document
        .querySelector('meta[name=theme-color]')
        ?.setAttribute('content', theme === 'dark' ? '#1c2028' : '#f2f5f8')
    return { theme, preference }
}
export const useTheme = create(() =>
    apply(saved === 'dark' || saved === 'light' ? saved : 'system'),
)
export function chooseTheme(value: Preference) {
    localStorage.setItem(key, value)
    useTheme.setState(apply(value))
}
function update() {
    if (useTheme.getState().preference === 'system') useTheme.setState(apply('system'))
}
system.addEventListener('change', update)
if (import.meta.hot) import.meta.hot.dispose(() => system.removeEventListener('change', update))
