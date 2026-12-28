# Movara

道路交通仿真与驾驶实验。你可以设计道路和路口，观察汽车、自行车与行人如何通行，也可以接管车辆，回放一次急刹或避让。

[在线 Demo](https://ziyuz.github.io/Movara/demo/) · [使用指南](https://ziyuz.github.io/Movara/docs/zh/workbench.html) · [English](README.md)

## 从一个路口开始

打开在线 Demo，港湾大道的车流会自动运行。双击一辆车查看它为何停车，或切到「驾驶」点击「接管」。想比较两套信号配时，可以[复制交通方案](docs/zh/traffic.md)，只调整一个路口，再分别运行。

在线 Demo 无需安装。刷新或离开页面前，请从工程菜单导出要保留的修改。

## 在本机运行

需要多个窗口观察同一次仿真，或用[命令行](docs/zh/cli.md)控制实验时，可以在 Linux 上启动本地工作台。准备好 Rust stable、C 链接器、just、Bun、Node.js 和 curl，在仓库根目录运行 `just`。

打开[本地工作台](http://127.0.0.1:5173/)，从工程菜单选择地图。按 Ctrl+C 停止服务。更多启动方式见[开发指南](docs/zh/development.md)。

自建场景放在 [projects/](projects/README.md) 下，每个工程一个目录。工作台会自动列出本地工程，分发时可打包为 `.movara.zip`。

## 许可

代码采用 [Apache License 2.0](LICENSE)。素材来源与许可见 [CARLA 人物与乘用车](app/public/assets/carla/CREDITS.md)和 [CC0 模型与贴图](app/public/assets/cc0/CREDITS.md)。
