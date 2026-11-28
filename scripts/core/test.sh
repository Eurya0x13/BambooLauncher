#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
cd -- "$root"
exec cargo test -p bamboo-core "$@"
