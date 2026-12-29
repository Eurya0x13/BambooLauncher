#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
cd -- "$root"
prepare=()
for arg in "$@"; do
    case "$arg" in
        --offline|--frozen) prepare=(--offline) ;;
        --) break ;;
    esac
done
cargo build-platform prepare "${prepare[@]}"
packages=(-p bamboo-core)

for manifest in crates/*/Cargo.toml; do
    name="$(basename "$(dirname "$manifest")")"

    case "$name" in
        design|ui-*) continue ;;
    esac

    packages+=(-p "bamboo-$name")
done

exec cargo test --profile fast "${packages[@]}" "$@"
