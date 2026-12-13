rumdl *paths=".":
    rumdl fmt {{ paths }}
    rumdl check --fix {{ paths }}

diagrams *args="":
    bun.exe run docs/diagrams/build.ts {{ args }}

ui-prototype:
    bun.exe run --tsconfig-override=docs/zh/client/prototype/tsconfig.json docs/zh/client/prototype/build.ts

fmt:
    cargo.exe fmt --all

build:
    cargo.exe build --workspace --locked

check:
    cargo.exe fmt --all -- --check
    cargo.exe check --workspace --all-targets --locked
    cargo.exe clippy --workspace --all-targets --locked -- -D warnings

test:
    cargo.exe test --workspace --locked

verify-traffic:
    cargo.exe test --locked -p movara-scene compiled_network_preserves_traffic_decisions
    cargo.exe test --locked -p movara-core --test carla_reference --test sumo_reference --test sumo_lane_change -- --nocapture --test-threads=1
    cargo.exe test --locked -p movara-core --lib --test phase2_conflict_graph --test phase2q_lane_change --test phase2t_carla_tm_and_crossing --test phase2r_multimodal --test phase2u_scenario_events --test occluded_crossing --test native_braking --test native_lane_change

run-server *args="":
    cargo.exe run -p movara-server -- {{ args }}

[positional-arguments]
import-map *args="":
    cargo.exe build -p movara-gdext --locked
    godot --headless --path client -s tools/import_map.gd -- "$@"

import-humanoids *args="":
    godot --headless --path client -s tools/import_humanoids.gd -- {{ args }}

verify-humanoids: import-humanoids
    godot --headless --path client -s tools/verify_humanoids.gd

run-client *args="":
    cargo.exe build -p movara-gdext
    just import-humanoids
    godot --path client {{ args }}

verify-godot:
    cargo.exe build -p movara-gdext
    just import-humanoids
    godot --headless --path client -s tools/verify_signal_lanes.gd
    godot --headless --path client -s tools/verify_native_inspection.gd
    godot --headless --path client -s tools/verify_road_map.gd
    godot --headless --path client -s tools/verify_client_session.gd
    godot --headless --path client -s tools/verify_road_canvas.gd
    godot --headless --path client -s tools/verify_road_editor.gd
    godot --headless --path client -s tools/verify_vehicle_slots.gd
    godot --headless --path client -s tools/verify_scene_assets.gd
    godot --headless --path client -s tools/verify_scene_library.gd
    godot --headless --path client -s tools/verify_scene_home.gd
    godot --headless --path client -s tools/verify_editable_import.gd
    godot --headless --path client -s tools/verify_frontage.gd
    godot --headless --path client -s tools/verify_streets.gd
    godot --headless --path client -s tools/verify_authoring.gd
    godot --headless --path client -s tools/verify_district.gd
    godot --headless --path client -s tools/verify_procedural.gd
    godot --headless --path client -s tools/verify_sky.gd
