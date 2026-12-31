<script setup>
import { nextTick, onMounted, ref, watchEffect } from 'vue'
import { languagePreference, pages, savePreference } from '../../languages'
import { pageURL } from './scene'
import LanguagePicker from '../LanguagePicker.vue'
import logo from '../../../content/docs/assets/movara.svg'
import English from '@offline/en.vue'
import Chinese from '@offline/zh.vue'
import '../palette.css'

const language = ref(languagePreference().language)
const dark = ref(matchMedia('(prefers-color-scheme: dark)').matches)
watchEffect(() => {
  document.documentElement.classList.toggle('dark', dark.value)
  document.documentElement.lang = language.value === 'en' ? 'en' : 'zh-CN'
  const status = language.value === 'en' ? 'Preview' : '预览版'
  document.title = 'Hasselt · Dusartplein (' + status + ') | Movara'
})

function scrollToSection(id) {
  if (id) document.getElementById(id)?.scrollIntoView()
}
onMounted(() => scrollToSection(location.hash.slice(1)))
async function change(mode, target) {
  savePreference(mode)
  const url = new URL(location.href)
  if (url.searchParams.has('lang')) {
    url.searchParams.delete('lang')
    try { history.replaceState(history.state, '', url) } catch { /* read-only file URL */ }
  }
  const current = [...document.querySelectorAll('main section')].find(el => el.getBoundingClientRect().bottom > 100)
  const id = current?.getAttribute('aria-labelledby')
  const top = current?.getBoundingClientRect().top
  language.value = target
  await nextTick()
  if (id && top != null) {
    const next = document.getElementById(id)?.closest('section')
    if (next) window.scrollBy(0, next.getBoundingClientRect().top - top)
  }
}
</script>

<template>
  <header class="offline-header">
    <a :href="pageURL(pages.home, language)">
      <img :src="logo" alt="" width="28" height="28">Movara
    </a>
    <button type="button" @click="dark = !dark" :aria-pressed="dark"
      :aria-label="language === 'zh' ? '深色模式' : 'Dark mode'">
      <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor"
        stroke-width="1.8" stroke-linejoin="round" aria-hidden="true">
        <path d="M20 14A9 9 0 0 1 10 3a9 9 0 1 0 10 11Z"/>
      </svg>
    </button>
    <LanguagePicker :language="language" @change="change"/>
  </header>
  <component :is="language === 'zh' ? Chinese : English"/>
</template>

<style>
:root {
  --vp-c-bg: #fff;
  --vp-c-bg-soft: #f6f6f7;
  --vp-c-text-1: #303039;
  --vp-c-text-2: #56565f;
  --vp-c-divider: #dddde3;
}
.dark {
  color-scheme: dark;
  --vp-c-bg: #1b1b1f;
  --vp-c-bg-soft: #252529;
  --vp-c-text-1: #f0f0f4;
  --vp-c-text-2: #bbbcc6;
  --vp-c-divider: #404045;
}
*, *::before, *::after { box-sizing: border-box }
body {
  margin: 0;
  color: var(--vp-c-text-1);
  background: var(--vp-c-bg);
  font-family: var(--vp-font-family-base);
}
a { color: inherit; text-decoration: none }
button { color: inherit; cursor: pointer; appearance: none; border: 0; background: none }
.offline-header {
  display: flex;
  align-items: center;
  height: 64px;
  padding: 0 clamp(12px, 4vw, 48px);
  border-bottom: 1px solid var(--vp-c-divider);
  background: var(--vp-c-bg);
  position: sticky;
  top: 0;
  z-index: 2;
}
.offline-header a, .offline-header > button {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  height: 44px;
  min-width: 44px;
  font-weight: 650;
}
.offline-header a { margin-right: auto }
.offline-header img { padding: 3px; background: #f8fafc; border-radius: 4px }
.offline-header > button:hover { color: var(--vp-c-brand-1) }
</style>
