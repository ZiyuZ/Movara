<script setup>
import { computed, ref, watch, nextTick } from 'vue'
import { useSwipe } from '@vueuse/core'
import { applicationURL, offline, photo, useSelection } from './scene'
import Icon from './Icon.vue'
import Share from './Share.vue'

const props = defineProps({ zh: Boolean })
const views = [
  ['canopy', 'Under the canopy', 'Outside the glass wall, the roof shelters a second waiting area between the columns.',
    '檐下候车区', '玻璃幕墙外，伸出的屋檐在柱子之间留出一排可以站着等车的位置。'],
  ['waiting-room', 'Inside the shelter', 'Two backless benches run down the middle of the room. The seats and supports are estimates based on street views.',
    '玻璃候车室', '两段无靠背长凳放在站房中央。座面和支撑细节根据街景估算。'],
  ['boarding', 'At the bus door', 'The front door lines up with the passage through the shelter. A recessed glass panel leaves space for passengers at the middle door.',
    '上车口', '公交前门正对贯通站房的通道。中门附近的一段玻璃向内退让，为下车的乘客留出空间。'],
  ['approach', 'Two sides of the island', 'Buses pull in on either side of the glass shelter. Cars stay in the outer lanes.',
    '双向停靠', '两辆公交分别停在玻璃站房两侧，小汽车沿外侧车道通过。'],
  ['turnaround', 'East end', 'Line 2 turns back here, clear of the ramp into the underground car park.',
    '东侧回望', '站房两端是敞开的候车区。2 路在东端回转，绕开地下车库的入口坡道。'],
  ['square', 'Above the square', 'The N702 meets the R70 beside the bus station. The new faculty building stands across the street.',
    '站区鸟瞰', 'R70 和 N702 在广场相接，公交站对面可以看到新院楼。'],
  ['platform', 'Across the platform', 'Steel columns frame a recessed glass wall below the raised centre of the roof.',
    '从广场望向站房', '沿站房正面可以看到内退的玻璃、钢柱和抬高的中央屋顶。'],
  ['gateway', 'Barracks gate', 'An opening beneath the old brick arch leads pedestrians through to the far side of the square.',
    '老兵营门楼', '旧砖拱下保留了通道，行人可以从广场走到门楼另一侧。'],
  ['terraces', 'Café terraces', 'Rows of tables line the western edge of Dusartplein. The middle of the square stays open.',
    '西侧餐馆街', '店铺外的餐桌沿广场西侧排开，广场中间保留一片开阔的铺地。'],
  ['campus', 'On the N702', 'The angular roof of the new UHasselt building meets a row of smaller red-brick houses in the city centre.',
    '沿 N702 的校舍', '位于市区的大学新院楼一侧，连着一排较低的红砖住宅。'],
  ['gatehouse', 'The old prison', 'Two arches flank the gatehouse of the university’s city campus on Martelarenlaan.',
    '旧监狱门楼', '从 Martelarenlaan 看向大学市区校舍，红砖门楼两侧各有一道拱门。'],
  ['east-facade', 'Faculty building', 'The colonnade, diagonal bracing and curved roof follow the published design for the new faculty building.',
    '新院楼东端', '连续的柱廊、斜撑和弧形屋顶参考了校方发布的建筑设计。'],
  ['from-above', 'The platform in plan', 'Look straight down at the two bus bays, the island and the crossings at both ends.',
    '站台平面', '从正上方看公交岛两侧的停靠区和东西两端的过街位置。'],
]
const [selected, choose] = useSelection('station', 'view', views.map(view => view[0]))
const index = computed(() => views.findIndex(view => view[0] === selected.value))
const title = view => view[props.zh ? 3 : 1]
const active = computed(() => views[index.value])
const previous = computed(() => props.zh ? '上一个视角' : 'Previous view')
const next = computed(() => props.zh ? '下一个视角' : 'Next view')
const stage = ref()
const strip = ref()
const dialog = ref()

function step(delta) {
  choose(views[(index.value + delta + views.length) % views.length][0])
}
watch(selected, async () => {
  await nextTick()
  const row = strip.value
  const target = row?.children[index.value]
  if (!target) return
  row.scrollLeft = target.offsetLeft - (row.clientWidth - target.offsetWidth) / 2
})
for (const target of [stage, dialog]) {
  useSwipe(target, {
    onSwipeEnd(_, direction) {
      if (direction === 'left') step(1)
      if (direction === 'right') step(-1)
    },
  })
}
</script>

<template>
  <div class="ds-gallery" @keydown.left.prevent="step(-1)" @keydown.right.prevent="step(1)">
    <figure class="ds-feature">
      <button class="ds-image" ref="stage" type="button" @click="dialog.showModal()"
        :aria-label="(zh ? '放大图片 · ' : 'Enlarge · ') + title(active)">
        <img :src="photo(selected)" width="1600" height="900" :alt="title(active)" loading="lazy">
        <span><Icon name="expand"/></span>
      </button>
      <figcaption>
        <div class="ds-pager">
          <button type="button" :aria-label="previous" @click="step(-1)"><Icon name="left"/></button>
          <span>{{ String(index + 1).padStart(2, '0') }} / {{ views.length }}</span>
          <button type="button" :aria-label="next" @click="step(1)"><Icon name="right"/></button>
        </div>
        <div class="ds-captions" aria-live="polite" aria-atomic="true">
          <div v-for="view in views" :key="view[0]" :aria-hidden="view[0] !== selected">
            <h3>{{ title(view) }}</h3>
            <p>{{ view[zh ? 4 : 2] }}</p>
          </div>
        </div>
        <div class="ds-choices">
          <a :href="applicationURL(zh, 'view', selected)" target="_blank" rel="noopener" class="ds-secondary">
            {{ zh ? '在应用中查看' : 'Open this view' }} <Icon name="arrow"/>
          </a>
          <Share v-if="!offline" :zh="zh" section="station"/>
        </div>
      </figcaption>
    </figure>
    <div ref="strip" class="ds-strip" role="group" :aria-label="zh ? '选择机位' : 'Choose a view'"
      :style="{ '--strip': 'url(' + photo('strip') + ')', '--size': views.length * 100 + '%' }">
      <button v-for="(view, i) in views" :key="view[0]" type="button"
        :style="{ backgroundPosition: (i * 100 / (views.length - 1)) + '% 0' }"
        :aria-pressed="selected === view[0]" :aria-label="title(view)" :title="title(view)" @click="choose(view[0])"/>
    </div>
    <dialog ref="dialog" class="ds-modal" :aria-label="title(active)" @click.self="dialog.close()">
      <img :src="photo(selected)" width="1600" height="900" :alt="title(active)" loading="lazy">
      <div class="ds-pager">
        <button type="button" :aria-label="previous" @click="step(-1)"><Icon name="left"/></button>
        <span aria-live="polite">{{ index + 1 }} / {{ views.length }} · {{ title(active) }}</span>
        <button type="button" :aria-label="next" @click="step(1)"><Icon name="right"/></button>
      </div>
      <button class="ds-close" type="button" :aria-label="zh ? '关闭' : 'Close'" autofocus @click="dialog.close()">
        <Icon name="close"/>
      </button>
    </dialog>
  </div>
</template>
