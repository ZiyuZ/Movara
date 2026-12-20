<!-- rumdl-disable MD041 -->

<div align="center">
  <img src="docs/assets/movara.svg" alt="Movara Logo" width="150" height="150">
  <h1>Movara</h1>
  <p><strong>A Multi-Agent Interaction Simulator for Autonomous Transportation Systems</strong></p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/platform-Linux-333333?style=flat-square" alt="Platform: Linux">
    <a href="Cargo.toml"><img src="https://img.shields.io/badge/core-Rust-dea584?style=flat-square" alt="Core: Rust"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-green?style=flat-square" alt="License: Apache-2.0"></a>
  </p>

  <p>
    <a href="https://ziyuz.github.io/Movara/">Docs Site</a> ·
    <a href="docs/en/README.md">English Docs</a> ·
    <a href="docs/zh/requirements.md">Requirements (ZH)</a> ·
    <a href="docs/zh/ROADMAP.md">Roadmap (ZH)</a>
  </p>
</div>

---

> [!IMPORTANT]
> Movara is in a platform redesign. The headless core and TCP server run a single road network model. Supply a road project, scene package or OpenDRIVE file when starting the server. See the [workbench design](docs/zh/workbench.md). Architecture, APIs, and data formats are actively evolving. Complete English documentation will be synced for the first release. Active design specifications are currently maintained in Simplified Chinese.

## Overview

Movara is an open simulation platform for autonomous transportation systems, supporting multi-agent interaction among motor vehicles, non-motorized road users, and pedestrians, alongside traffic management and repeatable intervention experiments.

The world is grounded in physical space, object geometry, and continuous motion, while road networks and traffic rules provide navigation and regulatory semantics. Agents participate through configurable perception, communication, memory, behavior policies, and human control, covering normal traffic, violations, incidents, and recovery.

## Run on Linux

With stable Rust and a native linker, validate Harbor Avenue and start a lockstep server. See the [development guide](docs/zh/development.md) for test dependencies.

```sh
cargo run --locked -p movara-scene -- assets/maps/HarborAvenue.movara.json validate
cargo run --locked -p movara-server -- --lockstep --scene assets/maps/HarborAvenue.movara.json
```

In Rust, `parse_xodr` reads OpenDRIVE into an `XodrDocument`. Use `RoadNetwork::from_xodr` to build a network or `RoadProject::from_xodr` to create an editable project. Start a simulation with `World::new(network, config, seed)` using a `WorldConfig`. A `Session` tracks the clock and state version. For repeated runs, share an `Arc<CompiledMap>` through `World::from_compiled_map`. Clients can request geometry with `GetNetworkView` and drive a selected vehicle using `ExternalControl`.

## Repository Layout

| Path | Role |
| --- | --- |
| `crates/movara-core` | Simulation core, road network, agent logic, and contact detection |
| [`crates/movara-scene`](docs/zh/scene/README.md) | Scene authoring CLI, road compilation and network loading |
| `crates/movara-server` | Standalone headless runner and LAN session host |
| `scripts/` | Standalone scene and OpenDRIVE tools |
| [`python/`](python/README.md) | Placeholder for the Python API, paused until the core and session interfaces stabilize |
| `docs/` | Requirements, architecture, roadmap, and diagrams (`zh/` & `en/`) |

## License

Movara is licensed under the [Apache License 2.0](LICENSE).
