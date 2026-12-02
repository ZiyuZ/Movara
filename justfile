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

run-client *args="":
    cargo.exe build -p movara-gdext
    godot --path client {{ args }}

verify-godot:
    cargo.exe build -p movara-gdext
    godot --headless --path client -- --verify-slice3
