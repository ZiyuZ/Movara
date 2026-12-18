rumdl *paths="AGENTS.md README.md README.zh-CN.md docs/en docs/zh docs/diagrams":
    rumdl fmt {{ paths }}
    rumdl check --fix {{ paths }}

diagrams *args="":
    bun run docs/diagrams/build.ts {{ args }}

fmt:
    cargo fmt --all

build:
    cargo build --workspace --locked

check:
    cargo fmt --all -- --check
    cargo check --workspace --all-targets --locked
    cargo clippy --workspace --all-targets --locked -- -D warnings

test:
    cargo test --workspace --locked

verify-sumo:
    cargo test --locked -p movara-core --test sumo_reference --test sumo_lane_change -- --nocapture --test-threads=1

verify-sumo-native:
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p .cache
    folder=$(mktemp -d .cache/sumo-check.XXXXXXXX)
    echo "Native SUMO output in $folder"
    source_dir=crates/movara-core/tests/sumo
    mkdir -p "$folder/$source_dir" "$folder/.cache"
    cp "$source_dir"/generate*.py "$folder/$source_dir"
    uv run --no-project --python 3.12 --with eclipse-sumo==1.24.0 --with traci==1.24.0 --with sumolib==1.24.0 \
        bash -e -c 'for script in "$@"; do python "$script"; done' _ "$folder/$source_dir"/generate*.py
    for reference in "$source_dir"/*.csv; do
        cmp "$reference" "$folder/$reference"
        echo "Matched $reference"
    done
    just verify-sumo

verify-traffic:
    cargo test --locked -p movara-scene compiled_network_preserves_traffic_decisions
    cargo test --locked -p movara-core --test carla_reference --test sumo_reference --test sumo_lane_change -- --nocapture --test-threads=1
    cargo test --locked -p movara-core --lib --test phase2_conflict_graph --test phase2q_lane_change --test phase2t_carla_tm_and_crossing --test phase2r_multimodal --test phase2u_scenario_events --test occluded_crossing --test native_braking --test native_lane_change

run-server *args="":
    cargo run -p movara-server -- {{ args }}

test-python:
    cargo build --locked -p movara-server
    cd python && uv sync --locked --no-install-project && uv run --no-sync maturin develop --locked && uv run --no-sync pytest -q tests
    python3 -m unittest discover -s scripts

check-wasm:
    cargo build --locked --target wasm32-unknown-unknown -p movara-core -p movara-scene --lib

import? "workbench/prototype.just"
