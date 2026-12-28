# Movara

Movara simulates road traffic and driving experiments. Design an intersection, watch how drivers, cyclists and pedestrians share it, or take the wheel and replay a close call.

[Online demo](https://ziyuz.github.io/Movara/demo/) · [User guide](https://ziyuz.github.io/Movara/docs/en/README.html) · [简体中文](README.zh-CN.md)

## Start at an intersection

The demo opens on live traffic at Harbor Avenue. Double-click a car to see why it stopped, or switch to **Drive** and select **Take Over**. To compare signal timings, duplicate a traffic plan, change one intersection and run each plan.

The demo runs in your browser. Export your project before refreshing or leaving the page to keep your changes.

## Run locally

Use the local workbench to share a simulation across windows or control experiments from the command line. On Linux, install stable Rust, a C linker, just, Bun, Node.js and curl. Run `just` from the repository root.

Open the [local workbench](http://127.0.0.1:5173/) and choose a map from the project menu. Press Ctrl+C to stop the services. The [development guide](docs/zh/development.md) covers other ways to start Movara.

Keep your own scenes in [projects/](projects/README.md). The local workbench discovers each project folder automatically. Share a project as a `.movara.zip` file.

## License

The code is licensed under [Apache License 2.0](LICENSE). See the credits for [CARLA characters and cars](app/public/assets/carla/CREDITS.md) and [CC0 models and textures](app/public/assets/cc0/CREDITS.md).
