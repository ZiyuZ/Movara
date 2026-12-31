<h1 align="center"><img src="docs/assets/movara.svg" width="92" alt=""><br>Movara</h1>

<p align="center"><strong>Design the roads. Simulate traffic. Take the wheel.</strong></p>

<p align="center">
  <a href="https://ziyuz.github.io/Movara/demo/"><strong>Open online demo</strong></a> &nbsp;·&nbsp;
  <a href="https://ziyuz.github.io/Movara/docs/en/README.html">User guide</a> &nbsp;·&nbsp;
  <a href="README.zh-CN.md">简体中文</a>
</p>

[![Traffic and pedestrians approaching the square at dusk](docs/assets/home/avenue-dusk.webp)](https://ziyuz.github.io/Movara/demo/)

Movara brings road design, traffic simulation and driving experiments into one workspace. Change a junction, see how drivers, cyclists and pedestrians respond, then drive the same route yourself.

## Explore a scenario

| Open | Try this |
| --- | --- |
| **Harbor Avenue** | Double-click a stopped car to find out why it is waiting. Duplicate the traffic plan and change the signal timing at one junction. |
| **Conflict Lab** | Run the sudden braking experiment. Compare how much time the following driver has to react and whether the cars make contact. |
| **Xinjiekou Square** | Select a car, switch to **Drive** and choose **Take Over**. Follow the route past the monument from behind the wheel. |

The [online demo](https://ziyuz.github.io/Movara/demo/) runs in your browser. Use the project menu at the top left to switch scenes. Export your project before leaving or reloading the page.

## Run locally

For shared sessions across windows or command-line experiments, install stable Rust, a C linker, just, Bun, Node.js and curl on Linux. From the repository root, run

```sh
just
```

Open the [local workbench](http://127.0.0.1:5173/). Press Ctrl+C to stop the services. Keep your own scenes in [projects/](projects/README.md), one folder per project, or share them as `.movara.zip` files.

[Development guide](docs/zh/development.md) · [Command line](docs/zh/cli.md) · [Roadmap](docs/zh/ROADMAP.md) (in Chinese)

## License

Code is licensed under [Apache 2.0](LICENSE). See individual credits for [CARLA characters and cars](app/public/assets/carla/CREDITS.md) and [CC0 models and textures](app/public/assets/cc0/CREDITS.md).
