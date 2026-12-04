#!/usr/bin/env bash
set -euo pipefail

source_dir=$(cd -- "$(dirname -- "$0")" && pwd)
loader=$(realpath "${1:?Fabric Loader JAR}")
snappy=$(realpath "${2:?original Snappy 1.1.10.12 JAR}")
output=$(realpath -m "${3:?test mod output JAR}")
mkdir -p "$(dirname -- "$output")"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

printf '%s  %s\n' 1c03ce77b3f2e926c25a952612e372404d80bc88c6c8052bede964804fabd732 "$snappy" |
    sha256sum --check
mkdir "$work/classes"
javac --release 17 -cp "$loader" -d "$work/classes" "$source_dir/SnappySession.java"
cp -- "$source_dir/fabric.mod.json" "$work/classes/"
cp -- "$snappy" "$(dirname -- "$output")/bamboo-snappy-qa.jar"
jar --create --file "$output" -C "$work/classes" .
