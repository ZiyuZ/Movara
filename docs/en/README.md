# Movara English Documentation

> [!NOTE]
> Movara is currently in its early design and architecture phase. Active design specifications are maintained in Simplified Chinese (`docs/zh/`, `client/docs/zh/`, and `python/docs/zh/`). Complete English documentation will be synced and published for the first release.

## Platform Summary

Movara is an open-source platform unifying **microscopic multi-agent traffic simulation** and **lightweight 3D human-in-the-loop driving and pedestrian simulation**:

1. **Authoritative Rust Core (`crates/`)**
   - Manages OpenDRIVE road networks, spatial queries, logical time, traffic signals, microscopic vehicles and pedestrians, traffic violations, contact detection, recording/replay, checkpoint branching, LAN synchronization, and Windows DirectInput force feedback.
   - Supports both **deterministic lockstep mode** (headless batch runs, RL, branching experiments) and **real-time interactive mode** (human-in-the-loop driving and multi-terminal sessions).
2. **Unified Godot 4 Client (`client/`)**
   - Single application connecting in-process via `godot-rust` (`gdext`) or over LAN.
   - Seamlessly switches between a **2D tactical console** and **3D driving/pedestrian/3DGS views**.
   - Delegates human-driven ego vehicle dynamics to Jolt Physics while allowing kinematic visual proxying for non-human or RL-driven agents.
   - Decouples logical/physical ground truth from pluggable visual backends (RoadRunner glTF 2.0, 3D Gaussian Splatting, and future world-model streams).
3. **Python API (`python/`)**
   - Provides zero-copy in-process headless execution via `PyO3` as well as network attachment to running sessions for research scripts, policy integration, and batch evaluation.

## Quick Links

- [Repository README (English)](https://github.com/ZiyuZ/Movara/blob/main/README.md)
- [中文文档入口 (Requirements)](../zh/requirements.md)
- [Core Architecture (ZH)](../zh/core/core.md)
- [Godot Client Design (ZH)](../../client/docs/zh/README.md)
- [Python API (ZH)](../../python/docs/zh/README.md)
