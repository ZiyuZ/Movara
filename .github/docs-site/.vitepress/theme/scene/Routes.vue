<script setup>
import { computed, ref, watchPostEffect } from 'vue'
import { useIntersectionObserver } from '@vueuse/core'
import geometry from '../../../content/docs/assets/scenes/hasselt/routes.json'
import { applicationURL, offline, photo, useSelection } from './scene'
import ChoiceMenu from '../ChoiceMenu.vue'
import Icon from './Icon.vue'
import Share from './Share.vue'

const props = defineProps({ zh: Boolean })
const options = [
  ['20a-out', '20a', 'Towards Diepenbeek', '往大学主校区方向'],
  ['20a-in', '20a', 'Towards the railway station', '往火车站方向'],
  ['line-2', '2', 'Dusartplein turnaround', '广场回转'],
  ['ring', 'R70', 'Along the inner ring', '沿小环线北行'],
  ['maastrichtersteenweg', 'R70', 'From Maastrichtersteenweg', '从 Maastrichtersteenweg 转入'],
  ['n702-out', 'N702', 'Out of the centre', '出城'],
  ['n702-in', 'N702', 'Into the centre', '进城'],
]
const [selected, choose] = useSelection('routes', 'route', options.map(item => item[0]))
const [background, setBackground] = useSelection('routes', 'map', ['aerial', 'diagram'])
const [zoom, setZoom] = useSelection('routes', 'zoom', ['full', 'station'])
const aerial = computed(() => background.value === 'aerial')
const close = computed(() => zoom.value === 'station')
const map = ref()
const loadImage = ref(offline)
const { stop } = useIntersectionObserver(map, ([entry]) => {
  if (entry?.isIntersecting) {
    loadImage.value = true
    stop()
  }
}, { rootMargin: '360px' })
const data = computed(() => geometry.routes[selected.value])
const title = item => item[props.zh ? 3 : 2]
const choices = computed(() => options.map((item, index) => ({
  value: item[0],
  label: (index < 3 ? (props.zh ? '公交 ' : 'Bus ') : (props.zh ? '汽车 ' : 'Car ')) + item[1] + ' · ' + title(item),
  separator: index === 3,
})))
const active = computed(() => options.find(option => option[0] === selected.value))
const points = computed(() => data.value.path.split(' ').map(p => p.split(',').map(Number)))
const start = computed(() => points.value[0])
const end = computed(() => points.value.at(-1))
const path = ref()
const arrows = ref([])

// Regular distances along the driven path keep the two directions legible in the turn.
watchPostEffect(() => {
  if (!path.value) return
  const spacing = close.value ? 54 : 190
  const length = path.value.getTotalLength()
  const transforms = []
  for (let s = spacing / 2; s < length - spacing / 3; s += spacing) {
    const a = path.value.getPointAtLength(s - 1)
    const b = path.value.getPointAtLength(s + 1)
    const angle = Math.atan2(b.y - a.y, b.x - a.x) * 180 / Math.PI
    transforms.push(`translate(${(a.x + b.x) / 2} ${(a.y + b.y) / 2}) rotate(${angle})`)
  }
  arrows.value = transforms
})
</script>

<template>
  <div class="ds-routes">
    <div class="ds-options" role="group" :aria-label="zh ? '选择行驶路线' : 'Select a route'">
      <template v-for="(item, index) in options" :key="item[0]">
        <h3 v-if="index === 0">{{ zh ? '公交车' : 'By bus' }}</h3>
        <h3 v-if="index === 3">{{ zh ? '小客车' : 'By car' }}</h3>
        <button type="button" :aria-pressed="selected === item[0]" @click="choose(item[0])">
          <b :class="{ bus: index < 3 }">{{ item[1] }}</b>
          <span>{{ title(item) }}</span>
          <small>{{ geometry.routes[item[0]].metres }} m</small>
        </button>
      </template>
    </div>
    <ChoiceMenu class="ds-route-picker" :label="zh ? '选择行驶路线' : 'Select a route'"
      :options="choices" :model-value="selected" @update:model-value="choose" v-slot="{ selected: route }">
      <span>{{ route.label }}</span>
    </ChoiceMenu>
    <figure ref="map" class="ds-map">
      <div class="ds-cartography">
        <svg :viewBox="close ? '-127 -246 270 270' : '-355 -440 974 974'"
          role="img" :aria-label="active[1] + ' · ' + title(active)" width="560" height="560">
          <image v-if="loadImage" :href="photo('ortho')" :opacity="aerial ? .71 : 0" x="-768" y="-768" width="1536" height="1536"/>
          <g fill="none" stroke-linecap="round" stroke-linejoin="round">
            <path :d="geometry.roads" stroke="#122532" :stroke-width="close ? 3.5 : 8"/>
            <path :d="geometry.roads" stroke="#c0e3e7" :stroke-width="close ? 1.8 : 4.2"/>
            <polyline :points="data.path" stroke="#132430" :stroke-width="close ? 4 : 16"/>
            <polyline :key="selected" ref="path" :points="data.path" stroke="#ffd25f" :stroke-width="close ? 2.4 : 9"/>
            <g v-for="transform in arrows" :key="transform" :transform="transform">
              <path d="M-7 -8 4 0-7 8" stroke="#132430" stroke-width="10" :transform="close ? 'scale(.28)' : ''"/>
              <path d="M-7 -8 4 0-7 8" stroke="#ffd25f" stroke-width="5" :transform="close ? 'scale(.28)' : ''"/>
            </g>
          </g>
          <g fill="#fff" stroke="#112332" stroke-width="7" paint-order="stroke" stroke-linejoin="round"
            font-size="28" font-weight="650">
            <template v-if="!close">
              <text x="297" y="-303">N702</text>
              <text x="109" y="208">R70</text>
              <text x="-34" y="-186">Dusartplein</text>
              <circle :cx="start[0]" :cy="start[1]" r="16" fill="#34e3c1"/>
              <rect :x="end[0]-15" :y="end[1]-15" width="30" height="30" fill="#fff" rx="2"/>
            </template>
            <g v-else font-size="8" stroke-width="2">
              <text x="-60" y="-161">R70</text>
              <text x="80" y="-205">N702</text>
              <text x="14" y="-55">Dusartplein</text>
            </g>
          </g>
          <g :transform="close ? 'translate(99 -7) scale(.25)' : 'translate(459 456)'"
            fill="white" stroke="#112332" stroke-width="6" paint-order="stroke" stroke-linejoin="round">
            <text x="50" y="-10" text-anchor="middle" font-size="25">{{ close ? 25 : 100 }} m</text>
            <path d="M0 0h100v6H0z"/>
          </g>
        </svg>
        <div class="ds-map-bar">
          <button type="button" @click="setZoom(close ? 'full' : 'station')">
            {{ close ? (zh ? '查看全程' : 'Full route') : (zh ? '放大站区' : 'Zoom to station') }}
          </button>
          <button type="button" @click="setBackground(aerial ? 'diagram' : 'aerial')">
            {{ aerial ? (zh ? '切换示意图' : 'Diagram') : (zh ? '切换航拍' : 'Aerial') }}
          </button>
        </div>
        <span v-if="aerial" class="ds-source">Bron: Luchtopnamen Digitaal Vlaanderen · 2025</span>
      </div>
      <figcaption>
        <div aria-live="polite" aria-atomic="true">
          <strong>{{ active[1] }} · {{ title(active) }}</strong>
          <span>{{ data.metres }} m · {{ Math.floor(data.seconds / 60) }}{{ zh ? ' 分 ' : ' min ' }}{{ data.seconds % 60 }}{{ zh ? ' 秒' : ' s' }}</span>
        </div>
        <div class="ds-choices">
          <a :href="applicationURL(zh, 'route', selected)" target="_blank" rel="noopener" class="ds-secondary">
            {{ zh ? '驾驶这条路线' : 'Drive this route' }} <Icon name="arrow"/>
          </a>
          <Share v-if="!offline" :zh="zh" section="routes"/>
        </div>
      </figcaption>
      <div v-if="!close" class="ds-key">
        <span>{{ zh ? '起点' : 'Start' }}</span><span>{{ zh ? '终点' : 'End' }}</span>
        <span>{{ zh ? '所选路线' : 'Selected route' }}</span>
        <span>{{ zh ? '建模道路' : 'Modelled roads' }}</span>
      </div>
    </figure>
  </div>
</template>
