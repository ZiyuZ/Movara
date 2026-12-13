<!-- rumdl-disable MD041 -->

<div align="center">
  <img src="docs/assets/movara.svg" alt="Movara Logo" width="150" height="150">
  <h1>Movara</h1>
  <p><strong>A Multi-Agent Interaction Simulator for Autonomous Transportation Systems</strong></p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat-square" alt="Platform: Windows">
    <a href="Cargo.toml"><img src="https://img.shields.io/badge/core-Rust-dea584?style=flat-square" alt="Core: Rust"></a>
    <a href="docs/zh/client/README.md"><img src="https://img.shields.io/badge/client-Godot%204-478CBF?style=flat-square" alt="Client: Godot 4"></a>
    <a href="python/pyproject.toml"><img src="https://img.shields.io/badge/API-Python-3776AB?style=flat-square" alt="API: Python"></a>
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
> Movara is in early design and engineering preparation. Architecture, APIs, and data formats are actively evolving. Complete English documentation will be synced for the first release; active design specifications are currently maintained in Simplified Chinese.

## Overview

Movara is an open simulation platform for autonomous transportation systems, supporting multi-agent interaction among motor vehicles, non-motorized road users, and pedestrians, alongside traffic management and repeatable intervention experiments.

The world is grounded in physical space, object geometry, and continuous motion, while road networks and traffic rules provide navigation and regulatory semantics. Agents participate through configurable perception, communication, memory, behavior policies, and human control, covering normal traffic, violations, incidents, and recovery.

## Repository Layout

| Path | Role |
| --- | --- |
| `crates/movara-core` | Simulation core, road network, agent logic, and recording |
| [`crates/movara-scene`](docs/zh/scene/README.md) | Scene authoring CLI, road compilation and network loading |
| `crates/movara-server` | Standalone headless runner and LAN session host |
| `crates/movara-gdext` | Godot 4 (`gdext`) binding layer |
| `crates/movara-py` | Python (`PyO3`) binding layer |
| `client/` | Godot 4 dual-view client (2D tactical console and 3D view) |
| `python/` | Python API package and experiment scripts |
| `docs/` | Requirements, architecture, roadmap, and diagrams (`zh/` & `en/`) |

## License

Movara is licensed under the [Apache License 2.0](LICENSE).
