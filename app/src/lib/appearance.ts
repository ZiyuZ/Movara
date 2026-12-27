type Theme = 'light' | 'dark'
export type Preference = Theme | 'system'
export const key = 'movara.theme'
const saved = localStorage.getItem(key)
export const system = matchMedia('(prefers-color-scheme: dark)')
export function apply(preference: Preference) {
    const theme: Theme = preference === 'system' ? (system.matches ? 'dark' : 'light') : preference
    document.documentElement.classList.toggle('dark', theme === 'dark')
    document
        .querySelector('meta[name=theme-color]')
        ?.setAttribute('content', theme === 'dark' ? '#1c2028' : '#f2f5f8')
    return { theme, preference }
}
export const initialTheme = apply(saved === 'dark' || saved === 'light' ? saved : 'system')
