<script setup>
import { computed, onMounted, ref, watch, watchEffect } from 'vue'
import { useDocumentVisibility, useElementVisibility, useIntervalFn, usePreferredReducedMotion, useSwipe } from '@vueuse/core'
import { useData, withBase } from 'vitepress'

const { frontmatter: page } = useData()
const images = import.meta.glob('../../content/docs/assets/home/*.webp', { eager: true, import: 'default' })
const image = name => images[`../../content/docs/assets/home/${name}.webp`]

const gallery = ref(null)
const current = ref(0)
const slide = computed(() => page.value.slides[current.value])
const visible = useElementVisibility(gallery)
const tab = useDocumentVisibility()
const motion = usePreferredReducedMotion()
const hovering = ref(false)
const playing = ref(true)

function advance(step) {
  const count = page.value.slides.length
  current.value = (current.value + step + count) % count
}

function browse(step) {
  playing.value = false
  advance(step)
}

function pauseForKeyboard(event) {
  if (event.target.matches(':focus-visible')) playing.value = false
}

const timer = useIntervalFn(() => advance(1), 6000, { immediate: false })
onMounted(() => {
  watch(motion, value => { playing.value = value !== 'reduce' }, { immediate: true })
})
watchEffect(() => {
  if (visible.value && tab.value === 'visible' && playing.value && !hovering.value) timer.resume()
  else timer.pause()
})
useSwipe(gallery, {
  onSwipeEnd(_, direction) {
    if (direction === 'left') browse(1)
    if (direction === 'right') browse(-1)
  },
})
</script>

<template>
  <main class="movara-home">
    <section class="home-intro">
      <div>
        <h1>Movara <span>{{ page.headline }}</span></h1>
        <p>{{ page.intro }}<br> {{ page.drive }}</p>
        <div class="home-actions">
          <a :href="withBase(page.link)" target="_self">{{ page.demo }}</a>
          <a :href="withBase(page.guideLink)">{{ page.guide }}</a>
        </div>
        <small>{{ page.narrow }}</small>
      </div>
      <figure ref="gallery" :aria-label="page.gallery"
        @pointerenter="hovering = $event.pointerType === 'mouse'" @pointerleave="hovering = false"
        @focusin="pauseForKeyboard"
        @keydown.left.prevent="browse(-1)" @keydown.right.prevent="browse(1)">
        <button class="home-shot" :aria-label="page.enlarge + ' ' + slide.alt" @click="playing = false">
          <img v-for="(item, i) in page.slides" :key="item.image"
            :src="image(item.image)" :alt="item.alt" width="960" height="473"
            :aria-hidden="current !== i" :fetchpriority="i === 0 ? 'high' : 'low'">
        </button>
        <div class="home-controls">
          <div class="home-pager">
            <button :title="page.previous" :aria-label="page.previous" @click="browse(-1)">
              <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m15 6-6 6 6 6"/></svg>
            </button>
            <span :aria-live="playing ? 'off' : 'polite'">
              {{ current + 1 }} / {{ page.slides.length }}
              <span class="visually-hidden">{{ slide.alt }}</span>
            </span>
            <button :title="page.next" :aria-label="page.next" @click="browse(1)">
              <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg>
            </button>
          </div>
          <button :title="playing ? page.pause : page.play" :aria-label="playing ? page.pause : page.play"
            @click="playing = !playing">
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path v-if="playing" d="M8 5v14M16 5v14" stroke-width="3"/>
              <path v-else d="M6 5v14l13-7z" fill="currentColor"/>
            </svg>
          </button>
        </div>
        <figcaption v-if="slide.caption">{{ slide.caption }}</figcaption>
      </figure>
    </section>
    <a class="home-scene" :href="withBase(page.scene.link)">
      <img :src="withBase('/scenes/hasselt.jpg')" width="1200" height="630" :alt="page.scene.alt">
      <div>
        <h2>{{ page.scene.title }} <span>{{ page.scene.status }}</span></h2>
        <p>{{ page.scene.text }}</p>
      </div>
      <strong>{{ page.scene.action }} <span aria-hidden="true">→</span></strong>
    </a>
    <section class="home-guides" :aria-label="page.guide">
      <article v-for="guide in page.guides" :key="guide.image">
        <button class="home-shot" :aria-label="page.enlarge + ' ' + guide.alt">
          <img :src="image(guide.image)" width="1280" height="800" loading="lazy" :alt="guide.alt">
        </button>
        <h2><a :href="withBase(guide.link)">{{ guide.title }}</a></h2>
        <p>{{ guide.text }}</p>
      </article>
    </section>
    <aside class="home-study">
      <strong>{{ page.question }}</strong>
      <a :href="withBase(page.studyLink)">{{ page.study }}</a>
    </aside>
  </main>
</template>
