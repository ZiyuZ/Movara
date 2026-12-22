import i18n from 'i18next'
import { initReactI18next } from 'react-i18next'
import { en } from './en'
import { zh } from './zh'

const key = 'movara.language'
const saved = localStorage.getItem(key)
const lng =
    saved === 'zh' || saved === 'en' ? saved : navigator.language.startsWith('zh') ? 'zh' : 'en'
i18n.on('languageChanged', (language) => {
    document.documentElement.lang = language === 'zh' ? 'zh-CN' : 'en'
})
void i18n.use(initReactI18next).init({
    resources: { en: { translation: en }, zh: { translation: zh } },
    lng,
    fallbackLng: 'en',
    keySeparator: false,
    nsSeparator: false,
    interpolation: { escapeValue: false },
})
export function changeLanguage(language: string) {
    localStorage.setItem(key, language)
    void i18n.changeLanguage(language)
}
export function diagnostic(reason: unknown) {
    const message = (reason instanceof Error ? reason.message : String(reason)).replace(
        /^(?:(?:invalid state transition(?: for entity \d+)?|map validation failed|invalid parameter(?: [^:]+)?|edit \d+):\s*)+/i,
        '',
    )
    if (i18n.exists(message)) return i18n.t(message)
    for (const key of [
        'stop reversing before returning to cruise',
        'clear the active contact before takeover',
        'release the current ego before selecting another vehicle',
        'ExternalControl required',
        'insufficient lane length for a smooth handback',
        'no active ego contact',
        'no clear lane near the ego vehicle',
        'no ego vehicle',
        'expected a motor vehicle in the world',
    ]) {
        if (message.includes(key)) return i18n.t(key)
    }
    if (reason instanceof SyntaxError) return i18n.t('Invalid project JSON')
    return message
}
export { i18n }
