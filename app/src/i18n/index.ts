import i18n from 'i18next'
import { initReactI18next } from 'react-i18next'
import { en } from './en'
import { zh } from './zh'
import { currentLanguage, languagePreference, saveLanguage } from './language'

i18n.on('languageChanged', (language) => {
    document.documentElement.lang = language === 'zh' ? 'zh-CN' : 'en'
})
void i18n.use(initReactI18next).init({
    resources: { en: { translation: en }, zh: { translation: zh } },
    lng: currentLanguage(true),
    fallbackLng: 'en',
    keySeparator: false,
    nsSeparator: false,
    interpolation: { escapeValue: false },
})
export function changeLanguage(language: string) {
    saveLanguage(language)
    void i18n.changeLanguage(currentLanguage())
}
function followBrowser() {
    if (languagePreference() === 'auto') void i18n.changeLanguage(currentLanguage())
}
window.addEventListener('languagechange', followBrowser)
if (import.meta.hot) import.meta.hot.dispose(() => window.removeEventListener('languagechange', followBrowser))

export function diagnostic(reason: unknown) {
    const message = (reason instanceof Error ? reason.message : String(reason)).replace(
        /^(?:(?:invalid state transition(?: for entity \d+)?|map validation failed|invalid parameter(?: [^:]+)?|edit \d+):\s*)+/i,
        '',
    )
    const stage = /^stage (\d+): (.+)$/.exec(message)
    if (stage) {
        const lane = /^unknown signal lane (.+)$/.exec(stage[2])
        const detail = lane ? i18n.t('unknown signal lane') + ' ' + lane[1] : i18n.t(stage[2])
        return i18n.t('Stage') + ' ' + stage[1] + ' · ' + detail
    }
    const missing = /^missing green for (North|South|East|West) (left|through)(?: \((.+)\))?$/.exec(message)
    if (missing)
        return [
            i18n.t('Missing green'),
            i18n.t(missing[1]),
            i18n.t(missing[2] === 'left' ? 'Dedicated left' : 'General lanes'),
            missing[3],
        ].filter(Boolean).join(' · ')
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
