---
title: Movara
description: 在浏览器中设计道路与路口，调整车流和信号配时，接管车辆并回放交通实验。
layout: home
markdownStyles: false
link: /demo/
headline: 交通仿真与驾驶实验
intro: 在浏览器里设计路口，观察车流变化。
drive: 接管一辆车，亲自驶过这个路口。
demo: 在线 Demo
guide: 使用指南
guideLink: /docs/zh/workbench.html
narrow: 在线 Demo 需要至少 960 像素宽的窗口。
gallery: 驾驶场景
previous: 上一张
next: 下一张
pause: 暂停轮播
play: 开始轮播
slides:
  - image: xinjiekou
    caption: 南京 · 新街口广场
    alt: 跟随一辆轿车驶向南京新街口环岛
  - image: avenue-dusk
    alt: 黄昏时分，车流驶向广场，行人走过沿街商铺和停放的自行车
  - image: dusk
    alt: 从驾驶视角望向黄昏中的城市街道
  - image: night
    alt: 夜间驶近斑马线，右侧有一名骑行者
enlarge: 放大
scene:
  title: Hasselt · Dusartplein
  status: 预览版
  text: 在比利时的市中心公交站，跟随 20a 路靠站、上下客，再驶入 N702。
  action: 探索场景
  link: /docs/zh/scenes/hasselt.html
  alt: 从小环线望向广场中央的公交站台
guides:
  - title: 设计道路与路口
    text: 在地图上画出十字路口或环岛，设置车道、标线和转向规则。
    link: /docs/zh/roads.html
    image: roundabout
    alt: 道路编辑器中选中的新街口环岛和四条连接道路
  - title: 调整信号配时
    text: 把南北向绿灯延长五秒，观察东西向的排队变化。
    link: /docs/zh/traffic.html
    image: signal
    alt: 港湾大道路口的放行路径和信号周期时间轴
  - title: 体验雨中驾驶
    text: 切到车前视角，打开雨刷，在雨中跟车、转弯和制动。
    link: /docs/zh/workbench.html#接管车辆、骑行者或行人
    image: rain
    alt: 雨中驾驶时从车前视角观察前方路况
question: 前车急刹，晚半秒制动会怎样？
study: 在 Conflict Lab 中做对照实验
studyLink: /docs/zh/experiments.html
---

<script setup>
import Home from '@theme/Home.vue'
</script>

<Home />
