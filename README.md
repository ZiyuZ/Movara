<!-- rumdl-disable MD041 -->

<div align="center">
  <img src="docs/assets/movara.svg" alt="Movara Logo" width="150" height="150">
  <h1>Movara</h1>
  <p><strong>Unified Multi-Agent Traffic &amp; Human-in-the-Loop 3D Driving/Pedestrian Simulation Platform</strong></p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat-square" alt="Platform: Windows">
    <a href="Cargo.toml"><img src="https://img.shields.io/badge/core-Rust-dea584?style=flat-square" alt="Core: Rust"></a>
    <a href="client/docs/zh/README.md"><img src="https://img.shields.io/badge/client-Godot%204-478CBF?style=flat-square" alt="Client: Godot 4"></a>
    <a href="python/pyproject.toml"><img src="https://img.shields.io/badge/API-Python%20(PyO3)-3776AB?style=flat-square" alt="API: Python"></a>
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
> Movara is in early design and engineering preparation. Architecture, APIs, and data formats are actively evolving. Full English documentation will be synced for the first release; active design documents are currently maintained in Simplified Chinese.

## Overview

Movara unifies **microscopic multi-agent traffic simulation** and **lightweight 3D human-in-the-loop driving and pedestrian simulation** into a single open-source platform:

- **Single Authoritative Rust Core (`crates/`)**: Pure Rust engine responsible for OpenDRIVE road networks, logical clock, traffic signals, microscopic vehicles and pedestrians, traffic violations, contact detection, recording/replay, checkpoint branching, LAN state sync, and Windows DirectInput steering force feedback.
- **Unified Dual-View Godot 4 Client (`client/`)**: Single application seamlessly switching between a modern **2D tactical console** and **3D driving/pedestrian/3DGS views** via `godot-rust` (`gdext`). Uses Jolt Physics for human-driven ego vehicles while keeping visual rendering decoupled (glTF 2.0, 3D Gaussian Splatting, and future world-model streams).
- **High-Speed Python Interface (`python/`)**: Zero-copy in-process headless execution via `PyO3` for batch experiments and reinforcement learning, alongside network attachment to live running sessions.

## Repository Layout

| Path | Role |
| --- | --- |
| `crates/movara-core` | Authoritative simulation core, road network, agent logic, recording |
| `crates/movara-server` | Standalone headless server and CLI runner |
| `crates/movara-gdext` | Thin `godot-rust` (`gdext`) binding layer |
| `crates/movara-py` | Thin `PyO3` binding layer |
| `client/` | Godot 4 unified dual-view client and UI design baseline |
| `python/` | Python API package, typing stubs, and experiment scripts |
| `docs/` | Platform requirements, architecture, roadmap, and guides (`zh/` & `en/`) |

## License

Movara is licensed under the [Apache License 2.0](LICENSE).
