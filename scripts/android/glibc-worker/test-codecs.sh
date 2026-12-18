#!/usr/bin/env bash
# Only the standalone probe and integration tests require Maven fixtures.
set -euo pipefail
scripts=$(cd -- "$(dirname -- "$0")" && pwd)
cache=${1:?provide a fixture directory}
mkdir -p "$cache"
fixture() {
    bash "$scripts/../fetch-maven.sh" "$1" "$cache/${1##*/}" "$2"
}
fixture org/lz4/lz4-java/1.8.0/lz4-java-1.8.0.jar \
    d74a3334fb35195009b338a951f918203d6bbca3d1d359033dc33edd1cadc9ef
[[ ${2:-} == probe ]] && exit 0
fixture org/xerial/snappy/snappy-java/1.1.10.12/snappy-java-1.1.10.12.jar \
    1c03ce77b3f2e926c25a952612e372404d80bc88c6c8052bede964804fabd732
fixture com/github/luben/zstd-jni/1.5.7-4/zstd-jni-1.5.7-4.jar \
    e7f064bf1eab83fa785cf587f657f09649e3b0af6f27caa5382416953b5a35f8
fixture com/github/luben/zstd-jni/1.5.7-6/zstd-jni-1.5.7-6.jar \
    8d6feb1da335f3ab13c584c613e23c7b3c61b392e37956872057baf8f0ca1d6f
