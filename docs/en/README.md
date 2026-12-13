# Movara English Documentation

> [!NOTE]
> Movara is currently in early design and architecture preparation. Active specifications are maintained in Simplified Chinese (`docs/zh/`). Complete English documentation will be synced for the first release.

## Overview

Movara is a multi-agent interaction simulator for autonomous transportation systems, supporting motor vehicles, non-motorized road users, and pedestrians across traffic management, mixed-traffic interaction, and repeatable intervention experiments.

- **Simulation Core (`crates/`)**: OpenDRIVE road networks, logical clock, traffic signals, microscopic vehicles and pedestrians, violations, contact detection, recording/replay, checkpoint branching, and LAN synchronization.
- **Unified Client (`client/`)**: Dual-view Godot 4 client combining a 2D tactical console and 3D interactive views with decoupled visual backends.
- **Python Interface (`python/`)**: In-process headless execution via `PyO3` and network attachment to live running sessions.

## Quick Links

- [Repository README (English)](https://github.com/ZiyuZ/Movara/blob/main/README.md)
- [平台需求 (Requirements - ZH)](../zh/requirements.md)
- [核心设计 (Core Architecture - ZH)](../zh/core/core.md)
- [场景制作与编译 (Scene Authoring and Compilation - ZH)](../zh/scene/README.md)
- [客户端设计 (Client Design - ZH)](../zh/client/README.md)
- [Python API (ZH)](../zh/python-api/README.md)
