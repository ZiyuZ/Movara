<script setup>
import { ref, onUnmounted, nextTick } from 'vue'
import Icon from './Icon.vue'

const props = defineProps({ zh: Boolean, section: String })
const copied = ref(false)
const fallback = ref('')
const input = ref()
let timer
onUnmounted(() => clearTimeout(timer))
async function share() {
  const url = new URL(location.href)
  url.hash = props.section
  const keys = props.section === 'station' ? ['view'] : props.section === 'routes' ? ['route', 'zoom', 'map'] : []
  for (const key of [...url.searchParams.keys()]) {
    if (!keys.includes(key)) url.searchParams.delete(key)
  }
  try {
    await navigator.clipboard.writeText(url.href)
    copied.value = true
    clearTimeout(timer)
    timer = setTimeout(() => { copied.value = false }, 2200)
  } catch {
    fallback.value = url.href
    await nextTick()
    input.value.select()
  }
}
</script>

<template>
  <div class="ds-share">
    <button class="ds-link" type="button" @click="share" aria-live="polite">
      <Icon :name="copied ? 'done' : 'share'"/>
      {{ copied ? (zh ? '已复制' : 'Copied') : (zh ? '复制链接' : 'Copy link') }}
    </button>
    <input v-if="fallback" ref="input" readonly :aria-label="zh ? '链接' : 'Link'"
      :value="fallback" @focus="$event.target.select()" @blur="fallback = ''">
  </div>
</template>
