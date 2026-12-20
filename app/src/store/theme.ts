import { create } from 'zustand'

type Theme = 'light' | 'dark'
const key = 'movara.theme'
const saved = localStorage.getItem(key)
function apply(theme: Theme) {
    document.documentElement.classList.toggle('dark', theme === 'dark')
    document
        .querySelector('meta[name=theme-color]')
        ?.setAttribute('content', theme === 'dark' ? '#1c2028' : '#f2f5f8')
    return { theme }
}
export const useTheme = create<{ theme: Theme; toggle: () => void }>((set) => ({
    ...apply(
        saved === 'dark' || saved === 'light'
            ? saved
            : matchMedia('(prefers-color-scheme: dark)').matches
              ? 'dark'
              : 'light',
    ),
    toggle: () =>
        set((s) => {
            const theme = s.theme === 'dark' ? 'light' : 'dark'
            localStorage.setItem(key, theme)
            return apply(theme)
        }),
}))
