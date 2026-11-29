rumdl *paths=".":
    rumdl fmt {{ paths }}
    rumdl check --fix {{ paths }}

diagrams *args="":
    bun.exe run docs/diagrams/build.ts {{ args }}

ui-prototype:
    bun.exe run --tsconfig-override=client/docs/zh/prototype/tsconfig.json client/docs/zh/prototype/build.ts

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
