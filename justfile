# Start the simulation server and the web app. Ctrl+C stops both.
[default]
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v curl >/dev/null || { echo "curl is required to check server readiness" >&2; exit 1; }
    (cd app && bun install --frozen-lockfile)

    # Keep each service and its children in a separate process group.
    services=()
    stop_services() {
        for pid in "${services[@]}"; do
            kill -TERM -- "-$pid" 2>/dev/null || true
        done
        wait
    }
    trap stop_services EXIT
    trap 'exit 0' INT
    trap 'exit 143' TERM

    setsid bun scripts/dev-server.ts &
    services+=("$!")
    # A cold Cargo build can take longer than Vite startup.
    until curl -fs --noproxy '*' --max-time 1 http://127.0.0.1:8765/api/health >/dev/null; do
        kill -0 "${services[0]}" 2>/dev/null || { wait "${services[0]}"; exit 1; }
        sleep 0.25
    done
    cd app
    VITE_SERVER_URL='' setsid ./node_modules/.bin/vite --mode integrated --host 127.0.0.1 --port 5173 --strictPort &
    services+=("$!")
    wait -n

rumdl *paths="AGENTS.md README.md README.zh-CN.md docs/en docs/zh docs/diagrams python/README.md":
    rumdl fmt {{ paths }}
    rumdl check --fix {{ paths }}

diagrams *args="":
    bun run docs/diagrams/build.ts {{ args }}

fmt:
    cargo fmt --all

# Opt in once per checkout. Cargo also uses this for direct builds and hot reloads.
setup-cache:
    #!/usr/bin/env bash
    set -eu
    cargo install cargo-autoprune --version '=0.1.2' --locked --root .local/cargo-autoprune
    cat > .local/cargo-autoprune/settings.toml <<'TOML'
    [build]
    rustc-wrapper = "cargo-autoprune/bin/cargo-autoprune"

    [env]
    CARGO_AUTOPRUNE_MAX_SIZE = "4G"
    CARGO_AUTOPRUNE_GRACE = "86400"
    TOML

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

[positional-arguments]
run-server-watch *args:
    bun scripts/dev-server.ts "$@"

[positional-arguments]
run-server *args:
    cargo server "$@"

# Serve a production build and the API in one process on one loopback port.
[positional-arguments]
preview port="8765":
    #!/usr/bin/env bash
    set -euo pipefail
    (cd app && bun install --frozen-lockfile && VITE_SERVER_URL='' bun run vite build --outDir ../.cache/preview-web --emptyOutDir)
    # Optional local companion site. Only expose the explicitly linked export,
    # never the project tree, and keep it out of shipped builds.
    if [[ -L .local/preview-downloads && -f .local/preview-downloads/index.html ]]; then
        ln -s "$PWD/.local/preview-downloads" .cache/preview-web/downloads
    fi
    cargo build --locked --release --bin movara-server
    exec "${CARGO_TARGET_DIR:-.cache/target}/release/movara-server" --listen "127.0.0.1:$1" --web-dir .cache/preview-web

check-wasm:
    cargo build --locked --target wasm32-unknown-unknown -p movara-core -p movara-scene -p movara-wasm --lib

gen-types:
    cargo run --locked -p movara-server --features ts-export --bin export-types

# Prepare a private, standalone actor folder for the WASM demo or --assets-dir.
[positional-arguments]
pack-actors *names:
    bun scripts/pack-actors.ts "$@"

app-check:
    cd app && bun run tsc --noEmit && bun run build

dev-app *args:
    cd app && bun run dev {{ args }}

[positional-arguments]
movara *args:
    cargo movara "$@"

# Build after VitePress, which clears the shared distribution directory.
demo-build:
    #!/usr/bin/env bash
    set -euo pipefail
    export PATH="$PWD/.cache/wasm-tools/bin:$PATH"
    [[ "$(wasm-bindgen --version)" == 'wasm-bindgen 0.2.130' ]] || {
        echo "Install wasm-bindgen-cli 0.2.130 (see docs/zh/development.md)" >&2
        exit 1
    }
    out="$PWD/.local/docs-site/dist/demo"
    glue="$PWD/.cache/demo-engine"
    cargo build --locked --profile demo -p movara-wasm --target wasm32-unknown-unknown
    wasm-bindgen --target web --remove-name-section --remove-producers-section --no-typescript --out-dir "$glue" \
        "${CARGO_TARGET_DIR:-.cache/target}/wasm32-unknown-unknown/demo/movara_wasm.wasm"
    export VITE_WASM_SIZE=$(wc -c < "$glue/movara_wasm_bg.wasm")
    (cd app && bun install --frozen-lockfile && bun run vite build --mode demo \
        --base "${DEMO_BASE:-/Movara/demo/}" --outDir "$out" --emptyOutDir)
    mkdir -p "$out/engine" "$out/maps"
    cp "$glue"/movara_wasm{.js,_bg.wasm} "$out/engine/"
    python3 scripts/demo_maps.py "$out/maps/"

demo-preview port="5219":
    #!/usr/bin/env bash
    set -euo pipefail
    test -f .local/docs-site/dist/demo/index.html || { echo "Run just demo-build first" >&2; exit 1; }
    mkdir -p .cache/demo-preview
    ln -sfn "$PWD/.local/docs-site/dist" .cache/demo-preview/Movara
    echo "http://127.0.0.1:{{port}}/Movara/demo/"
    exec python3 -m http.server {{port}} --bind 127.0.0.1 --directory .cache/demo-preview
