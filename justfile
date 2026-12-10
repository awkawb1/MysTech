set dotenv-load
set quiet := true

# Rust isn't on the default PATH on this NixOS dev machine (see AGENTS.md),
# so recipes enter the tracked flake's devShell unless already inside one.
nix := if env("IN_NIX_SHELL", "") != "" { "" } else { "nix develop -c" }

# List available recipes.
default:
    just --list

# Build the whole workspace.
build:
    {{nix}} cargo build --workspace

# Build the whole workspace in release mode.
build-release:
    {{nix}} cargo build --workspace --release

# Typecheck the whole workspace without building artifacts.
check:
    {{nix}} cargo check --workspace

# Run every crate's test suite.
test:
    {{nix}} cargo test --workspace

# Run a single crate's tests, e.g. `just test-crate anox-ctc`.
test-crate crate:
    {{nix}} cargo test -p "{{crate}}"

# Lint with clippy, denying all warnings (matches CI expectations).
lint:
    {{nix}} cargo clippy --workspace -- -D warnings

# Check formatting without rewriting files.
fmt-check:
    {{nix}} cargo fmt --all -- --check

# Reformat the whole workspace.
fmt:
    {{nix}} cargo fmt --all

# Run build + lint + test in a single devShell invocation (pre-commit gate).
ci:
    {{nix}} bash -euo pipefail -c 'cargo build --workspace && cargo clippy --workspace -- -D warnings && cargo test --workspace'

# Run a crate's `examples/validate.rs` against ANOXDATA_PATH (or an explicit path).
[doc("Run a crate's `examples/validate.rs` against ANOXDATA_PATH (or an explicit path).")]
validate crate target="":
    #!/usr/bin/env bash
    set -euo pipefail
    target="{{target}}"
    if [[ -z "$target" ]]; then
        if [[ -z "${ANOXDATA_PATH:-}" ]]; then
            echo "error: set ANOXDATA_PATH in .env (see .env.example) or pass an explicit path" >&2
            exit 1
        fi
        case "{{crate}}" in
            anox-adat|anox-atd|anox-gfx|anox-sound) target="$ANOXDATA_PATH" ;;
            anox-apd) target="$ANOXDATA_PATH/PARTICLES.dat" ;;
            anox-ape) target="$ANOXDATA_PATH/GAMEFLOW.dat" ;;
            anox-battle) target="$ANOXDATA_PATH/BATTLE.dat" ;;
            anox-bsp) target="$ANOXDATA_PATH/MAPS.dat" ;;
            anox-ctc|anox-entity|anox-md2|anox-mda) target="$ANOXDATA_PATH/MODELS.dat" ;;
            anox-gdb) target="$ANOXDATA_PATH/OBJECTS.dat" ;;
            anox-script) target="$ANOXDATA_PATH/SCRIPTS.dat" ;;
            *)
                echo "error: no default retail target for '{{crate}}'; pass an explicit path" >&2
                exit 1
                ;;
        esac
    fi
    {{nix}} cargo run -p "{{crate}}" --release --example validate -- "$target"

# Examples:
#   just render-headless --map zordos.bsp --populate --out shot.png
#   just render-headless --bsp crates/anox-bsp/tests/fixtures/foo.bsp --out shot.png
[doc("Render a headless screenshot via anox-viewer (uses ANOXDATA_PATH unless --data-dir/--bsp is passed).")]
[positional-arguments]
render-headless *args:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "${1:-}" == "--" ]]; then shift; fi
    has_source=0
    for arg in "$@"; do
        if [[ "$arg" == "--data-dir" || "$arg" == "--bsp" ]]; then
            has_source=1
            break
        fi
    done
    extra=()
    if [[ "$has_source" -eq 0 && -n "${ANOXDATA_PATH:-}" ]]; then
        extra=(--data-dir "$ANOXDATA_PATH")
    fi
    {{nix}} cargo run -p anox-viewer --release --example render_headless -- "${extra[@]}" "$@"

# Examples:
#   just interactive --map zordos.bsp --populate
#   just interactive --battle-demo
[doc("Launch the live windowed viewer (uses ANOXDATA_PATH unless --data-dir is passed).")]
[positional-arguments]
interactive *args:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "${1:-}" == "--" ]]; then shift; fi
    has_data_dir=0
    for arg in "$@"; do
        if [[ "$arg" == "--data-dir" ]]; then
            has_data_dir=1
            break
        fi
    done
    extra=()
    if [[ "$has_data_dir" -eq 0 ]]; then
        if [[ -z "${ANOXDATA_PATH:-}" ]]; then
            echo "error: set ANOXDATA_PATH in .env (see .env.example) or pass --data-dir <path>" >&2
            exit 1
        fi
        extra=(--data-dir "$ANOXDATA_PATH")
    fi
    {{nix}} cargo run -p anox-viewer --release --example interactive -- "${extra[@]}" "$@"

# Remove build artifacts.
clean:
    {{nix}} cargo clean
