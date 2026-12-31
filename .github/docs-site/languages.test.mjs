import { expect, test } from 'bun:test';
import { runInNewContext } from 'node:vm';
import { languageScript, pages, pairFor } from './.vitepress/languages.js';

// Execute the same redirect shipped in the document head, before Vue is available.
function redirect(file, languages, saved, suffix = '') {
    const path = new URL('/test/' + file + suffix, 'https://example.com');
    let target;
    const tags = languageScript('/test/', pairFor(file.replace(/index\.html$/, 'index.md')));
    for (const [, , script] of tags) {
        runInNewContext(script, {
            URLSearchParams,
            navigator: { languages },
            localStorage: { getItem() {
                if (saved === false) throw new Error('Storage disabled');
                return saved;
            } },
            location: {
                pathname: path.pathname, search: path.search, hash: path.hash,
                replace(next) { target = next; },
            },
        });
    }
    return target;
}

test('choose the first supported language and default to English', () => {
    expect(redirect('', ['nl-BE'])).toBe('/test/en/');
    expect(redirect('en/', ['nl-BE', 'zh-Hant', 'en'])).toBe('/test/');
    expect(redirect('en/', ['en-GB', 'zh-CN'])).toBeUndefined();
    expect(pairFor('index.md')).toBe(pages.home);
    expect(redirect('index.html', ['zh'])).toBeUndefined();
    expect(redirect('en/index.html', ['en'])).toBeUndefined();
    expect(redirect('en/index.html', ['zh'])).toBe('/test/');
});

test('link override, manual preference and storage fallback', () => {
    expect(redirect('', ['zh-CN'], 'en')).toBe('/test/en/');
    expect(redirect('en/', ['en-US'], 'zh', '?lang=en')).toBeUndefined();
    expect(redirect('', ['zh'], 'zh', '?lang=en')).toBe('/test/en/?lang=en');
    expect(redirect('', ['en'], false)).toBe('/test/en/');
    expect(redirect('', ['zh-CN'], 'xx', '?lang=bad')).toBeUndefined();
});

test('scene links keep the view, route and section without bouncing back', () => {
    const state = '?view=waiting-room&route=line-2&zoom=station#routes';
    expect(redirect(pages.hasselt.zh, ['en'], null, state)).toBe('/test/' + pages.hasselt.en + state);
    expect(redirect(pages.hasselt.en, ['en'], null, state)).toBeUndefined();
});

test('never discard an untranslated page or a guide fragment', () => {
    expect(redirect('docs/zh/roads.md', ['en'])).toBeUndefined();
    expect(redirect(pages.guide.zh, ['en'])).toBe('/test/' + pages.guide.en);
    expect(redirect(pages.guide.en, ['zh'], null, '#drive-a-car')).toBeUndefined();
});
