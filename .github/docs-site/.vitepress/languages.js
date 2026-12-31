// Only redirect pages with a full counterpart. Guide headings differ between languages.
export const pages = {
    home: { zh: '', en: 'en/' },
    guide: { zh: 'docs/zh/workbench.html', en: 'docs/en/README.html' },
    hasselt: { zh: 'docs/zh/scenes/hasselt.html', en: 'docs/en/scenes/hasselt.html' },
}

export function pairFor(path) {
    const file = path.replace(/(^|\/)index\.md$/, '$1').replace(/\.md$/, '.html')
    return Object.values(pages).find(pair => pair.zh === file || pair.en === file)
}

// Also inlined in the initial HTML so a shared link opens in the right language before hydration.
export function languagePreference() {
    let saved
    try { saved = localStorage.getItem('movara-docs-lang') } catch {}
    const isLanguage = value => value === 'zh' || value === 'en'
    const requested = new URLSearchParams(location.search).get('lang')
    const preferred = (navigator.languages || [navigator.language]).find(tag => /^(zh|en)(-|$)/i.test(tag))
    const detected = /^zh/i.test(preferred) ? 'zh' : 'en'
    const mode = isLanguage(requested) ? requested : isLanguage(saved) ? saved : 'auto'
    return { detected, mode, language: mode === 'auto' ? detected : mode }
}

export function savePreference(value) {
    try {
        if (value === 'auto') localStorage.removeItem('movara-docs-lang')
        else localStorage.setItem('movara-docs-lang', value)
        return true
    } catch {
        return false
    }
}

export function languageScript(base, pair) {
    // A deep link into a guide must keep its source heading. Scene IDs are shared.
    if (!pair) return []
    const guard = pair === pages.guide ? 'if(location.hash)return;' : ''
    const urls = JSON.stringify({ zh: base + pair.zh, en: base + pair.en })
    return [['script', { id: 'movara-language' },
        `(()=>{${guard}const {language}=(${languagePreference.toString()})();const path=${urls}[language];` +
        `if(location.pathname.replace(/\\/index\\.html$/,'/')!==path)location.replace(path+location.search+location.hash)})()`]]
}
