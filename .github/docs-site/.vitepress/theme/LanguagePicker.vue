<script setup>
import { computed, onMounted, ref } from 'vue'
import { languagePreference } from '../languages'
import ChoiceMenu from './ChoiceMenu.vue'

const props = defineProps({ language: { type: String, required: true } })
const emit = defineEmits(['change'])
const mode = ref('auto')
const zh = computed(() => props.language === 'zh')
const options = computed(() => [
  { value: 'auto', label: zh.value ? '跟随浏览器' : 'Use browser language' },
  { value: 'zh', label: '简体中文', lang: 'zh-CN', separator: true },
  { value: 'en', label: 'English', lang: 'en' },
])
onMounted(() => {
  const choice = languagePreference()
  mode.value = choice.language === props.language ? choice.mode : props.language
})
function change(value) {
  mode.value = value
  emit('change', value, value === 'auto' ? languagePreference().detected : value)
}
</script>

<template>
  <ChoiceMenu class="movara-language" hover :label="zh ? '选择语言' : 'Language'"
    :options="options" :model-value="mode" @update:model-value="change">
    <svg aria-hidden="true" viewBox="0 0 24 24" width="17" height="17">
      <circle cx="12" cy="12" r="9.5"/><ellipse cx="12" cy="12" rx="4.5" ry="9.5"/><path d="M3 12h18"/>
    </svg>
    <span aria-hidden="true">{{ zh ? '中文' : 'EN' }}</span>
  </ChoiceMenu>
</template>

<style>
.movara-language {
  --menu-top: calc(50% + 20px);
  height: var(--vp-nav-height, 64px);
  display: flex;
  align-items: center;
}
.movara-language .choice-trigger { padding-inline: 8px }
.movara-language .choice-trigger svg {
  fill: none;
  stroke: currentColor;
  stroke-width: 1.65;
  stroke-linecap: round;
  stroke-linejoin: round;
}
@media (min-width: 768px) {
  /* VitePress gives the last built-in control a negative end margin. */
  .VPNavBar .VPNavBarExtra.extra, .VPNavBar .VPSocialLinks.social-links { margin-right: 0 }
  .movara-language::before {
    content: "";
    height: 24px;
    width: 1px;
    margin: 0 6px;
    background: var(--vp-c-divider);
  }
}
</style>
