<script setup>
import { computed } from 'vue'
import { pages } from '../../languages'
import { applicationURL, offline, pageURL } from './scene'
import Ride from './Ride.vue'
import Gallery from './Gallery.vue'
import Routes from './Routes.vue'
import Share from './Share.vue'
import Icon from './Icon.vue'
import './scene.css'

const props = defineProps({ lang: String })
const download = import.meta.env.BASE_URL + 'scenes/Hasselt.html'
const zh = computed(() => props.lang === 'zh')
</script>

<template>
  <main class="ds-page">
    <section class="ds-hero" aria-labelledby="dusartplein">
      <div class="ds-intro">
        <div class="ds-place">
          <a href="#coverage" class="ds-preview">{{ zh ? '预览版' : 'Preview' }}</a>
          <span>{{ zh ? '比利时 · 林堡省 · 哈瑟尔特' : 'Hasselt, Limburg · Belgium' }}</span>
        </div>
        <slot name="intro"/>
        <nav :aria-label="zh ? '场景导览' : 'Explore the scene'">
          <div class="ds-entry">
            <a class="ds-primary ds-launch" :href="applicationURL(zh, 'tour')" target="_blank" rel="noopener">
              {{ zh ? '在 Movara 中体验' : 'Open in Movara' }} <Icon name="arrow"/>
            </a>
            <a class="ds-secondary ds-explore" :href="applicationURL(zh)" target="_blank" rel="noopener">
              <Icon name="compass"/> {{ zh ? '自由探索' : 'Explore freely' }}
            </a>
          </div>
          <div class="ds-browse">
            <a href="#station" class="ds-link"><Icon name="photo"/>{{ zh ? '环顾车站' : 'Station views' }}</a>
            <a href="#routes" class="ds-link"><Icon name="map"/>{{ zh ? '路线图' : 'Route map' }}</a>
          </div>
          <div class="ds-links">
            <a v-if="offline" class="ds-link" :href="pageURL(pages.hasselt, lang)">
              <Icon name="arrow"/>{{ zh ? '查看在线介绍' : 'View online' }}
            </a>
            <template v-else>
              <Share :zh="zh" section=""/>
              <a class="ds-link" :href="download" download="Hasselt.html" target="_self">
                <Icon name="download"/>{{ zh ? '下载离线版' : 'Save offline' }}
              </a>
            </template>
          </div>
        </nav>
        <small class="ds-width-hint">{{ zh ? '交互仿真需要至少 960 像素宽的窗口。' : 'Use a window at least 960 px wide for the simulation.' }}</small>
      </div>
      <Ride :zh="zh"/>
    </section>
    <section class="ds-scope" aria-labelledby="coverage">
      <slot name="coverage"/>
    </section>
    <section class="ds-section" aria-labelledby="station">
      <slot name="station"/>
      <Gallery :zh="zh"/>
    </section>
    <section class="ds-section" aria-labelledby="routes">
      <slot name="routes"/>
      <Routes :zh="zh"/>
    </section>
    <section class="ds-notes" aria-labelledby="details">
      <div><slot name="details"/></div>
      <aside aria-labelledby="drive">
        <slot name="next"/>
        <div class="ds-end">
          <a class="ds-primary" :href="applicationURL(zh, 'route', '20a-out')" target="_blank" rel="noopener">
            {{ zh ? '驾驶 20a 路' : 'Drive bus 20a' }} <Icon name="arrow"/>
          </a>
          <a class="ds-link" :href="pageURL(pages.home, lang)">
            <Icon name="back"/>{{ zh ? '了解 Movara' : 'Explore Movara' }}
          </a>
          <a class="ds-link" :href="pageURL(pages.guide, lang)">
            {{ zh ? '使用指南' : 'User guide' }} <Icon name="arrow"/>
          </a>
        </div>
      </aside>
    </section>
    <details class="ds-credits">
      <summary>{{ zh ? '地图、影像与模型来源' : 'Maps, imagery and model credits' }}</summary>
      <p>Bron: <a href="https://www.vlaanderen.be/digitaal-vlaanderen/onze-diensten-en-platformen/basiskaart-vlaanderen-grb/grb-webdiensten">Grootschalig Referentie Bestand Vlaanderen</a>,
        <a href="https://metadata.vlaanderen.be/srv/api/records/a1debebc-157e-4336-b798-8104d322f06a">Luchtopnamen Digitaal Vlaanderen (2025)</a>,
        Digitaal Hoogtemodel Vlaanderen II, Digitaal Vlaanderen ·
        <a href="https://www.vlaanderen.be/datavindplaats/catalogus/wfs-agentschap-wegen-en-verkeer">Agentschap Wegen en Verkeer</a> ·
        <a href="https://www.openstreetmap.org/copyright">© OpenStreetMap contributors (ODbL 1.0)</a>.
      </p>
      <p>
        {{ zh ? '车站和建筑参考' : 'Station and building references' }} ·
        <a href="https://www.delijn.be/nl/haltes/403041/">De Lijn</a> ·
        <a href="https://www.google.com/maps/@50.9326869,5.3434993,3a,37y,306h,90t/data=!3m4!1e1!3m2!1sCIABIhAoLSi1ceNaSBJxw3ACbJRS!2e10">Renzo Berghs (2026)</a> ·
        <a href="https://www.uhasselt.be/nl/faculteiten/faculteit-bedrijfseconomische-wetenschappen/tijdlijn-nieuwbouw">UHasselt</a>.
      </p>
      <p>
        {{ zh ? '人物模型和动画由 Movara 改编自' : 'Pedestrian models and animations adapted by Movara from' }}
        <a href="https://github.com/carla-simulator/carla#licenses">CARLA Team (CC BY)</a> ·
        <a href="https://tevy.dev/models/city-bicycle">City Bicycle (CC0)</a>.
        {{ zh ? '公交车采用 Movara 的 Higer A10 模型，重新制作涂装和方向牌。' :
          'The bus uses Movara’s Higer A10 model with a custom livery and destination boards.' }}
      </p>
    </details>
  </main>
</template>
