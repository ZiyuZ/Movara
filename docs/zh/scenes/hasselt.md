---
layout: page
sidebar: false
aside: false
title: Hasselt · Dusartplein 场景预览版
description: 比利时哈瑟尔特市区的局部预览。走进玻璃候车室，跟随 20a 路进站，沿七条实跑路线穿过 Dusartplein 广场。
---

<script setup>
import Hasselt from '@theme/scene/Hasselt.vue'
</script>

<Hasselt lang="zh">
<template #intro>

# Dusartplein {#dusartplein}

跟随实时演示走进 Kolonel Dusartplein 公交站的玻璃候车室，看 20a 路停靠岛式站台，再随车驶上 N702。

</template>
<template #coverage>

## Hasselt 预览版覆盖范围 {#coverage}

市区仍在制作中。这一版可以体验公交站、广场，以及 R70 小环线和 N702 的部分路段。站牌上的目的地表示行驶方向，路线开到模型边界就结束。

- **小环线及老城** R70 环内大部分街道还没建模，小环线也只做了广场附近的一段。
- **沿街建筑** 站房和附近立面做得比较细，外围街区仍以简化模型为主。
- **Hasselt 火车站** 火车站和站前公交枢纽尚未制作。
- **哈瑟尔特大学** 广场旁能看到市区校舍，Diepenbeek 主校区和通往校区的后续路段尚未制作。

</template>
<template #station>

## 公交站内外 {#station}

屋檐伸出玻璃外墙，乘客可以站在檐下候车。室内两段无靠背长凳之间留出一条横向通道，方便乘客直接穿过站房。

</template>
<template #routes>

## 穿过广场的七条路线 {#routes}

选一条公交或小客车路线，在地图上查看走向。里程和用时来自各自的一次仿真实跑，包含停靠和等红灯的时间。

</template>
<template #details>

## 站台上的一小时 {#details}

在一小时的仿真里，公交车共**停靠 40 次**，**37 人上车**，**38 人下车**。有一人排队约 108 秒，仿真结束时还有一人在等车。

道路采用 **2025 年 5 月 15 日当地时间上午 10 时 30 分**的布局。站房参考了较晚的街景，大学新院楼依据校方设计资料还原了建成外观。地下车库只做到入口坡道。车流、信号配时和班次均为仿真设置。

</template>
<template #next>

## 在 Movara 中驾驶 {#drive}

点击「在 Movara 中体验」，跟着约一分半钟的实时演示，看乘客登上 20a 路，再随车驶离广场。演示结束后可以直接接管这辆车。

演示途中可以暂停、跳到驾驶，或按 **Esc** 退出。想从一开始就自己控制镜头，选择「自由探索」。

在路线图里选一条路线，点击「驾驶这条路线」，车辆会停在起点等你。点击「接管出发」亲自驾驶，点击「交还」恢复自动控制。

</template>
</Hasselt>
