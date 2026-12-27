---
title: Movara
description: 在浏览器中设计道路与路口，调整车流和信号配时，接管车辆并回放交通实验。
layout: home
markdownStyles: false
link: /demo/
---

<script setup>
import { withBase } from 'vitepress'
</script>

<main class="movara-home">
  <section class="home-intro">
    <div>
      <h1>Movara <span>交通仿真与驾驶实验</span></h1>
      <p>在浏览器里设计路口，观察车流变化。<br>接管一辆车，亲自驶过这个路口。</p>
      <div class="home-actions">
        <a :href="withBase($frontmatter.link)" target="_self">在线 Demo</a>
        <a :href="withBase('/docs/zh/workbench.html')">使用指南</a>
      </div>
      <small>在线 Demo 需要至少 960 像素宽的窗口。</small>
    </div>
    <figure>
      <button class="home-shot" aria-label="放大南京新街口街景">
        <img src="./docs/assets/home/xinjiekou.webp" width="960" height="473" fetchpriority="high" alt="跟随一辆轿车驶向南京新街口环岛">
      </button>
      <figcaption>南京 · 新街口广场</figcaption>
    </figure>
  </section>
  <section class="home-guides" aria-label="操作指南">
    <article>
      <button class="home-shot" aria-label="放大道路编辑界面">
        <img src="./docs/assets/home/roundabout.webp" width="1280" height="800" loading="lazy" alt="道路编辑器中选中的新街口环岛和四条连接道路">
      </button>
      <h2><a :href="withBase('/docs/zh/roads.html')">设计道路与路口</a></h2>
      <p>在地图上画出十字路口或环岛，设置车道、标线和转向规则。</p>
    </article>
    <article>
      <button class="home-shot" aria-label="放大信号配时界面">
        <img src="./docs/assets/home/signal.webp" width="1280" height="800" loading="lazy" alt="港湾大道路口的放行路径和信号周期时间轴">
      </button>
      <h2><a :href="withBase('/docs/zh/traffic.html')">调整信号配时</a></h2>
      <p>把南北向绿灯延长五秒，观察东西向的排队变化。</p>
    </article>
    <article>
      <button class="home-shot" aria-label="放大雨中驾驶界面">
        <img src="./docs/assets/home/rain.webp" width="1030" height="655" loading="lazy" alt="雨中驾驶时从车前视角观察前方路况">
      </button>
      <h2><a :href="withBase('/docs/zh/workbench.html#接管车辆、骑行者或行人')">体验雨中驾驶</a></h2>
      <p>切到车前视角，打开雨刷，在雨中跟车、转弯和制动。</p>
    </article>
  </section>
  <aside class="home-study">
    <strong>前车急刹，晚半秒制动会怎样？</strong>
    <a :href="withBase('/docs/zh/experiments.html')">在 Conflict Lab 中做对照实验</a>
  </aside>
</main>
