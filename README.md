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
> Movara is in a platform redesign. The HTTP and WebSocket server hosts multiple road projects and shared simulation sessions. Start empty or preload a project, scene package or OpenDRIVE file. See the [workbench design](docs/zh/workbench.md). Architecture, APIs, and data formats are actively evolving. Complete English documentation will be synced for the first release. Active design specifications are currently maintained in Simplified Chinese.

## Overview

Movara is an open simulation platform for autonomous transportation systems, supporting multi-agent interaction among motor vehicles, non-motorized road users, and pedestrians, alongside traffic management and repeatable intervention experiments.

The world is grounded in physical space, object geometry, and continuous motion, while road networks and traffic rules provide navigation and regulatory semantics. Agents participate through configurable perception, communication, memory, behavior policies, and human control, covering normal traffic, violations, incidents, and recovery.

## Run on Linux

With stable Rust, a native linker, just, Bun, Node.js and curl installed, run `just` from the repository root. Open [the workbench](http://127.0.0.1:5173/) and choose a project. Press Ctrl+C to stop both Vite and the simulation server.

To run the backend on its own, use `cargo server`. To validate Harbor Avenue and preload it in lockstep mode, run the following commands. See the [development guide](docs/zh/development.md) for test dependencies.

```sh
cargo run --locked -p movara-scene -- assets/maps/HarborAvenue.movara.json validate
cargo server --lockstep --scene assets/maps/HarborAvenue.movara.json
```

Check `http://127.0.0.1:8765/api/health` and list sessions at `/api/sessions`. Use `--realtime` for automatic stepping. See the [HTTP and WebSocket protocol](docs/zh/platform.md#共享运行服务).

In Rust, `parse_xodr` reads OpenDRIVE into an `XodrDocument`. Use `RoadNetwork::from_xodr` to build a network or `RoadProject::from_xodr` to create an editable project. Start a simulation with `World::new(network, config, seed)` using a `WorldConfig`. A `Session` tracks the clock and state version. For repeated runs, share an `Arc<CompiledMap>` through `World::from_compiled_map`. Clients can request geometry with `GET /api/projects/{id}/network-view`.

Use `SetEgoControlMode` to take over a vehicle. In `ExternalControl`, the core integrates `SetEgoControl` inputs and stops the vehicle on contact. In `ExternalPhysics`, the external simulator sends poses and velocities through `SyncExternalPose`. Include the current `run_id` from the session frame in every WebSocket write and HTTP reset. Read the new ID from the reset frame before sending more commands.

## Repository Layout

| Path | Role |
| --- | --- |
| `crates/movara-core` | Simulation core, road network, agent logic, and contact detection |
| [`crates/movara-scene`](docs/zh/scene/README.md) | Scene authoring CLI, road compilation and network loading |
| `crates/movara-server` | Shared HTTP and WebSocket host for projects and simulation sessions |
| `scripts/` | Standalone scene and OpenDRIVE tools |
| [`python/`](python/README.md) | Placeholder for the Python API, paused until the core and session interfaces stabilize |
| `docs/` | Requirements, architecture, roadmap, and diagrams (`zh/` & `en/`) |

## License

Movara is licensed under the [Apache License 2.0](LICENSE).
