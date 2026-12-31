import geometry from '../../../content/docs/assets/scenes/hasselt/routes.json'
import { onMounted, onUnmounted, ref } from 'vue'

export const offline = import.meta.env.MODE === 'standalone'
export function pageURL(pair, lang) {
  return import.meta.env.BASE_URL + pair[lang] + (offline ? '?lang=' + lang : '')
}
// Pass the authored name, never a mutable array index or a local file path.
export function applicationURL(zh, kind, key) {
  const params = new URLSearchParams({ sample: 'Hasselt' })
  if (kind === 'tour') params.set('tour', '1')
  params.set('lang', zh ? 'zh' : 'en')
  if (kind === 'view') params.set(kind, geometry.views[key])
  if (kind === 'route') params.set(kind, geometry.routes[key].name)
  return import.meta.env.BASE_URL + 'demo/?' + params
}

export const clock = seconds => [Math.floor(seconds / 60), Math.floor(seconds % 60)]
  .map(n => String(n).padStart(2, '0')).join(':')

const images = import.meta.glob('../../../content/docs/assets/scenes/hasselt/*.webp', {
  eager: true, import: 'default',
})
export const photo = key => images[`../../../content/docs/assets/scenes/hasselt/${key}.webp`]

// Keep scene choices across reloads, language switches and shared deep links.
// Replacing the URL avoids making the Back button step through a gallery.
export function useSelection(section, key, choices) {
  const selected = ref(choices[0])
  function restore() {
    const value = new URLSearchParams(location.search).get(key)
    selected.value = choices.includes(value) ? value : choices[0]
  }
  onMounted(() => {
    restore()
    window.addEventListener('popstate', restore)
  })
  onUnmounted(() => window.removeEventListener('popstate', restore))
  function choose(value) {
    selected.value = value
    const url = new URL(location.href)
    url.hash = section
    if (value === choices[0]) url.searchParams.delete(key)
    else url.searchParams.set(key, value)
    try { history.replaceState(history.state, '', url) } catch { /* read-only file URL */ }
  }
  return [selected, choose]
}
