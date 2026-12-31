<h1 align="center"><img src="docs/assets/movara.svg" width="92" alt=""><br>Movara</h1>

<p align="center"><strong>设计道路，模拟车流，亲自驾驶。</strong></p>

<p align="center">
  <a href="https://ziyuz.github.io/Movara/demo/"><strong>打开在线 Demo</strong></a> &nbsp;·&nbsp;
  <a href="https://ziyuz.github.io/Movara/docs/zh/workbench.html">使用指南</a> &nbsp;·&nbsp;
  <a href="README.md">English</a>
</p>

[![黄昏时分，新街口广场的车流与沿街行人](docs/assets/home/avenue-dusk.webp)](https://ziyuz.github.io/Movara/demo/)

Movara 将道路设计、交通仿真与驾驶实验放在同一个工作台。改造一个路口，观察机动车、骑行者和行人如何相互影响，再接管一辆车，亲自开过这个路口。

## 从一个场景开始

| 打开场景 | 可以试试 |
| --- | --- |
| **港湾大道** | 双击一辆停下的车，查看它在等什么。再[复制交通方案](docs/zh/traffic.md)，调整一个路口的信号配时，比较排队变化。 |
| **冲突实验室** | 运行[前车急刹实验](docs/zh/experiments.md)，改变后车驾驶员的反应时间，看看什么时候还能刹住。 |
| **新街口广场** | 选中一辆车，切到「驾驶」并点击「接管」，从车前视角驶过广场中央的铜像。 |

[在线 Demo](https://ziyuz.github.io/Movara/demo/) 无需安装。用左上角的工程菜单切换场景，刷新或离开页面前，请导出要保留的工程。

## 在本机运行

需要多窗口观察同一次仿真，或通过命令行批量运行实验时，可在 Linux 上准备好 Rust stable、C 链接器、just、Bun、Node.js 和 curl。在仓库根目录运行以下命令。

```sh
just
```

打开[本地工作台](http://127.0.0.1:5173/)，按 Ctrl+C 停止服务。自建场景放在 [projects/](projects/README.md) 下，每个工程一个目录，也可打包为 `.movara.zip` 分享。

[开发指南](docs/zh/development.md) · [命令行](docs/zh/cli.md) · [路线图](docs/zh/ROADMAP.md)

## 许可

代码采用 [Apache License 2.0](LICENSE)。素材来源与许可见 [CARLA 人物与乘用车](app/public/assets/carla/CREDITS.md)和 [CC0 模型与贴图](app/public/assets/cc0/CREDITS.md)。
