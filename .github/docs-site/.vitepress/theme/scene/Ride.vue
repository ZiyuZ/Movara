<script setup>
import { ref } from 'vue'
import { clock, photo } from './scene'
import ride from '../../../content/docs/assets/scenes/hasselt/line-20a.mp4'
import Icon from './Icon.vue'

defineProps({ zh: Boolean })
const video = ref(null)
const started = ref(false)
const time = ref(0)
const chapters = [
  [0, 'Shelter', '候车室'],
  [7, 'Inner ring', '小环线'],
  [20.5, 'Turn in', '转入站区'],
  [42.5, 'Boarding', '停靠上客'],
  [52.5, 'Departure', '发车'],
]
function jump(second) {
  started.value = true
  const player = video.value
  player.currentTime = second
  player.play().catch(() => { /* Native controls remain available if autoplay is blocked. */ })
}
</script>

<template>
  <figure class="ds-ride" :aria-label="zh ? '20a 路实跑剪辑，无声' : 'Bus 20a, silent simulation footage'">
    <div class="ds-screen">
      <video ref="video" width="1024" height="576" :src="ride" preload="none" playsinline
        :controls="started" :poster="photo('approach')" aria-describedby="ride-description"
        @timeupdate="time = $event.target.currentTime" @ended="started = false"/>
      <button v-if="!started" class="ds-play" type="button" @click="jump(0)">
        <span><Icon name="play"/>{{ zh ? '播放实跑视频' : 'Ride bus 20a' }}<small>01:04</small></span>
      </button>
    </div>
    <figcaption id="ride-description" class="ds-hidden">
      {{ zh ? '无声剪辑。从候车室切换到公交车后方和车前，沿小环线北行、右转进入站台，上客后向东驶过车库入口。'
        : 'Silent footage cuts from the waiting room to views behind the bus and over the hood. It heads north, turns right into the island platform, picks up passengers and continues east past the car park entrance.' }}
    </figcaption>
    <div class="ds-chapters">
      <button type="button" v-for="([second, en, cn], i) in chapters" :key="second"
        :aria-current="started && time >= second && time < (chapters[i + 1]?.[0] ?? Infinity) ? 'true' : undefined"
        @click="jump(second)">
        <small>{{ clock(second) }}</small>{{ zh ? cn : en }}
      </button>
    </div>
  </figure>
</template>
