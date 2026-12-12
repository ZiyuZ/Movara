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
    godot --headless --path client -- --verify-slice3
