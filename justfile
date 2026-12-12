set dotenv-load
set quiet := true

# Keep every `just --list` line within 120 columns: short [doc] strings only
# (longer explanations belong in the comment lines above each recipe).

# Rust isn't on the default PATH on this NixOS dev machine (see AGENTS.md),
# so recipes enter the tracked flake's devShell unless already inside one.
nix := if env("IN_NIX_SHELL", "") != "" { "" } else { "nix develop -c" }

# List available recipes.
[private]
default:
    just --list

# Build the whole workspace.
[group('Build')]
build:
    {{nix}} cargo build --workspace

# Build the whole workspace in release mode.
[group('Build')]
build-release:
    {{nix}} cargo build --workspace --release

# Typecheck the whole workspace without building artifacts.
[group('Build')]
check:
    {{nix}} cargo check --workspace

# Run every crate's test suite.
[group('Test')]
test:
    {{nix}} cargo test --workspace

# Run a single crate's tests, e.g. `just test-crate anox-ctc`.
[group('Test')]
test-crate crate:
    {{nix}} cargo test -p "{{crate}}"

# Run anox-render's GPU tests. Parallel GPU tests contend for the
# adapter on this host (documented flake - see MEMORY.md), so the
# default is single-threaded; pass 0 for libtest's default parallelism.
[doc("Run anox-render's GPU tests (single-threaded by default).")]
[group('Test')]
test-render threads="1":
    {{nix}} cargo test -p anox-render -- --test-threads={{threads}}

# Lint with clippy, denying all warnings (matches CI expectations).
[group('Test')]
lint:
    {{nix}} cargo clippy --workspace -- -D warnings

# Check formatting without rewriting files.
[group('Test')]
fmt-check:
    {{nix}} cargo fmt --all -- --check

# Reformat the whole workspace.
[group('Test')]
fmt:
    {{nix}} cargo fmt --all

# Run build + lint + test in a single devShell invocation (pre-commit gate).
# anox-render's GPU tests run via the test-render dependency above
# (single-threaded by default - documented adapter-contention flake).
[group('Test')]
ci: test-render
    {{nix}} bash -euo pipefail -c 'cargo fmt --all -- --check && cargo build --workspace && cargo clippy --workspace -- -D warnings && cargo test --workspace --exclude anox-render'

# Run a single crate's corpus validator against ANOXDATA_PATH (or an explicit path).
# Format crates use `examples/validate.rs`; anox-game runs both of its
# validate_* examples; anox-render has no corpus validator (see render-headless).
[doc("Validate one crate against the retail corpus.")]
[group('Test')]
validate crate target="":
    #!/usr/bin/env bash
    set -euo pipefail
    target="{{target}}"
    examples=(validate)
    if [[ -z "$target" ]]; then
        if [[ -z "${ANOXDATA_PATH:-}" ]]; then
            echo "error: set ANOXDATA_PATH in .env (see .env.example) or pass an explicit path" >&2
            exit 1
        fi
        case "{{crate}}" in
            anox-adat|anox-ape|anox-atd|anox-gfx|anox-sound) target="$ANOXDATA_PATH" ;;
            anox-apd) target="$ANOXDATA_PATH/PARTICLES.dat" ;;
            anox-battle) target="$ANOXDATA_PATH/BATTLE.dat" ;;
            anox-bsp) target="$ANOXDATA_PATH/MAPS.dat" ;;
            anox-ctc|anox-entity|anox-md2|anox-mda) target="$ANOXDATA_PATH/MODELS.dat" ;;
            anox-gdb) target="$ANOXDATA_PATH/OBJECTS.dat" ;;
            anox-script) target="$ANOXDATA_PATH/SCRIPTS.dat" ;;
            anox-game)
                target="$ANOXDATA_PATH"
                examples=(validate_ape_dialogue validate_mystech_crafting)
                ;;
            anox-render)
                echo "error: anox-render has no examples/validate.rs corpus validator;" >&2
                echo "       use 'just render-headless' for a screenshot or 'just test-crate anox-render' for its tests" >&2
                exit 1
                ;;
            *)
                echo "error: unknown crate '{{crate}}'" >&2
                echo "       validatable crates: anox-adat anox-apd anox-ape anox-atd anox-battle anox-bsp anox-ctc anox-entity anox-game anox-gdb anox-gfx anox-md2 anox-mda anox-script anox-sound" >&2
                echo "       (anox-render has no validate example; see 'just render-headless')" >&2
                exit 1
                ;;
        esac
    else
        case "{{crate}}" in
            anox-game) examples=(validate_ape_dialogue validate_mystech_crafting) ;;
            anox-render)
                echo "error: anox-render has no examples/validate.rs corpus validator;" >&2
                echo "       use 'just render-headless' for a screenshot or 'just test-crate anox-render' for its tests" >&2
                exit 1
                ;;
            anox-adat|anox-apd|anox-ape|anox-atd|anox-battle|anox-bsp|anox-ctc|anox-entity|anox-gdb|anox-gfx|anox-md2|anox-mda|anox-script|anox-sound) ;;
            *)
                echo "error: unknown crate '{{crate}}' (see 'just validate anox-bsp' for the validatable list)" >&2
                exit 1
                ;;
        esac
    fi
    for example in "${examples[@]}"; do
        {{nix}} cargo run -p "{{crate}}" --release --example "$example" -- "$target"
    done

# Examples:
#   just render-headless --map zordos.bsp --populate --out shot.png
#   just render-headless --bsp crates/anox-bsp/tests/fixtures/foo.bsp --out shot.png
[doc("Render a headless screenshot via anox-render.")]
[positional-arguments]
[group('Run')]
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
    if [[ "$has_source" -eq 0 ]]; then
        if [[ -z "${ANOXDATA_PATH:-}" ]]; then
            echo "error: set ANOXDATA_PATH in .env (see .env.example) or pass --data-dir <path> / --bsp <path>" >&2
            exit 1
        fi
        extra=(--data-dir "$ANOXDATA_PATH")
    fi
    {{nix}} cargo run -p anox-render --release --example render_headless -- "${extra[@]}" "$@"

# Examples:
#   just interactive --map zordos.bsp --populate
#   just interactive --battle-demo
[doc("Launch the playable Anachronox runtime.")]
[positional-arguments]
[group('Run')]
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
    {{nix}} cargo run -p anox-game --release -- "${extra[@]}" "$@"

# Remove build artifacts.
[group('Build')]
clean:
    {{nix}} cargo clean
