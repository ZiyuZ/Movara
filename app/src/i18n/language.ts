// The startup screen runs before the workbench and its translation bundles load.
const key = 'movara.language'

export function languagePreference() {
    const saved = localStorage.getItem(key)
    return saved === 'zh' || saved === 'en' ? saved : 'auto'
}

export function currentLanguage(initial = false) {
    if (initial) {
        const requested = new URLSearchParams(location.search).get('lang')
        if (requested === 'en' || requested === 'zh') return requested
    }
    const preference = languagePreference()
    if (preference !== 'auto') return preference
    const primary = navigator.languages?.[0] || navigator.language
    return /^zh(?:[-_]|$)/i.test(primary) ? 'zh' : 'en'
}

export function saveLanguage(language: string) {
    if (language === 'auto') localStorage.removeItem(key)
    else localStorage.setItem(key, language)
}
