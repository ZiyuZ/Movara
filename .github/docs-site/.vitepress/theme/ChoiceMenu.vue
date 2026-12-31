<script setup>
import { computed, nextTick, ref, useId, watch } from 'vue'

const props = defineProps({
  label: String,
  modelValue: String,
  options: Array,
  hover: Boolean,
})
const emit = defineEmits(['update:modelValue'])
const id = useId()
const root = ref()
const trigger = ref()
const menu = ref()
const open = ref(false)
let fromHover = false
const current = computed(() => Math.max(0, props.options.findIndex(item => item.value === props.modelValue)))

function close(restore = false) {
  fromHover = false
  open.value = false
  if (restore) trigger.value.focus({ preventScroll: true })
}
function focus(index) {
  fromHover = false
  open.value = true
  nextTick(() => {
    const buttons = menu.value.querySelectorAll('button')
    buttons[(index + buttons.length) % buttons.length]?.focus()
  })
}
function select(value) {
  close(true)
  emit('update:modelValue', value)
}
function toggle(event) {
  if (event.detail === 0) focus(current.value)
  else if (fromHover) fromHover = false
  else open.value = !open.value
}
function hover(event, inside) {
  if (!props.hover || event.pointerType !== 'mouse') return
  if (inside) {
    if (!open.value) fromHover = open.value = true
  }
  else if (!menu.value.contains(document.activeElement)) close()
}
watch(open, (visible, _, cleanup) => {
  if (!visible) return
  function outside(event) {
    if (!root.value.contains(event.target)) close()
  }
  document.addEventListener('pointerdown', outside, true)
  cleanup(() => document.removeEventListener('pointerdown', outside, true))
})
</script>

<template>
  <div class="movara-choice" ref="root" @pointerenter="hover($event, true)" @pointerleave="hover($event, false)"
    @focusout="!root.contains($event.relatedTarget) && close()" @keydown.esc.stop="close(true)">
    <button ref="trigger" type="button" class="choice-trigger" :aria-label="label" aria-haspopup="menu"
      :aria-controls="id" :aria-expanded="open" @click="toggle"
      @keydown.down.prevent="focus(current)" @keydown.up.prevent="focus(current)">
      <slot :selected="options[current]"/>
      <svg aria-hidden="true" class="choice-chevron" viewBox="0 0 16 16" width="14" height="14"><path d="m4 6 4 4 4-4"/></svg>
    </button>
    <Transition name="choice">
      <div v-show="open" ref="menu" class="choice-panel" :id="id" role="menu" :aria-label="label">
        <div v-for="(item, i) in options" :key="item.value" role="none" :class="{ separated: item.separator }">
          <button type="button" role="menuitemradio" :lang="item.lang" :aria-checked="modelValue === item.value"
            tabindex="-1" @click="select(item.value)" @keydown.down.prevent="focus(i + 1)" @keydown.up.prevent="focus(i - 1)"
            @keydown.home.prevent="focus(0)" @keydown.end.prevent="focus(options.length - 1)">
            <span>{{ item.label }}</span>
            <svg v-if="item.value === modelValue" aria-hidden="true" viewBox="0 0 20 20" width="16" height="16">
              <path d="m3 10 4.5 4.5 9-9"/>
            </svg>
          </button>
        </div>
      </div>
    </Transition>
  </div>
</template>

<style scoped>
.movara-choice {
  position: relative;
  font: 500 14px/1.45 var(--vp-font-family-base);
}
.movara-choice button {
  display: flex;
  align-items: center;
  min-height: 44px;
  gap: 6px;
  margin: 0;
  padding: 0 12px;
  color: var(--vp-c-text-1);
  font: inherit;
  border: 0;
  background: transparent;
  border-radius: 6px;
  cursor: pointer;
  text-align: start;
}
.movara-choice svg { fill: none; flex: none; stroke: currentColor; stroke-width: 1.85; stroke-linecap: round; stroke-linejoin: round }
.movara-choice button:focus-visible { outline: 2px solid var(--vp-c-brand-1); outline-offset: -2px }
.choice-trigger[aria-expanded=true], .choice-trigger:hover { color: var(--vp-c-brand-1) }
.choice-trigger[aria-expanded=true] .choice-chevron { transform: rotate(180deg) }
.choice-panel {
  position: absolute;
  z-index: 5;
  top: var(--menu-top, calc(100% + 6px));
  right: 0;
  padding: 12px;
  min-width: 100%;
  width: max-content;
  max-width: min(400px, 90vw);
  max-height: calc(100dvh - 90px);
  overflow-y: auto;
  background: var(--vp-c-bg-elv, var(--vp-c-bg));
  border: 1px solid var(--vp-c-divider);
  border-radius: 12px;
  box-shadow: var(--vp-shadow-3, 0 10px 32px rgb(0 0 0 / 15%), 0 3px 8px rgb(0 0 0 / 8%));
}
.choice-panel button {
  width: 100%;
  justify-content: space-between;
  gap: 18px;
  padding-block: 7px;
  min-height: 36px;
  overflow-wrap: anywhere;
}
.choice-panel button:hover, .choice-panel button:focus-visible {
  background-color: var(--vp-c-default-soft, var(--vp-c-brand-soft));
  color: var(--vp-c-brand-1);
}
.choice-panel button[aria-checked=true] { color: var(--vp-c-brand-1); font-weight: 600 }
.separated { border-top: 1px solid var(--vp-c-divider); padding-top: 7px; margin-top: 7px }
@media (pointer: coarse) {
  .choice-panel button { min-height: 44px }
}
@media (prefers-reduced-motion: no-preference) {
  .choice-enter-active, .choice-leave-active { transition: opacity .18s ease }
  .choice-enter-from, .choice-leave-to { opacity: 0 }
  .choice-chevron { transition: transform .18s ease }
}
</style>
