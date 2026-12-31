<script setup>
import DefaultTheme from 'vitepress/theme'
import { useData, withBase } from 'vitepress'
import { computed } from 'vue'
import { pages, pairFor, savePreference } from '../languages'
import LanguagePicker from './LanguagePicker.vue'

const { page, lang } = useData()
const language = computed(() => lang.value === 'en' ? 'en' : 'zh')

function change(mode, target) {
  const saved = savePreference(mode)
  const pair = pairFor(page.value.relativePath)
  const url = new URL(location.href)
  if (target !== language.value) {
    url.pathname = withBase('/' + (pair || pages.home)[target])
    if (pair !== pages.hasselt) url.hash = ''
    if (!pair) url.search = ''
  }
  if (saved) url.searchParams.delete('lang')
  else url.searchParams.set('lang', target)
  if (url.href !== location.href) location.replace(url)
}
</script>

<template>
  <DefaultTheme.Layout>
    <template #nav-bar-content-after>
      <LanguagePicker :key="page.relativePath" :language="language" @change="change"/>
    </template>
  </DefaultTheme.Layout>
</template>
