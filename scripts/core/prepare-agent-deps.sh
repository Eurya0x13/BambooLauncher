#!/usr/bin/env bash
set -euo pipefail
cache=${1:?pass the dependency cache directory}
mkdir -p "$cache"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
while read -r url && read -r name && read -r digest; do
    if ! printf '%s  %s\n' "$digest" "$cache/$name" | sha256sum --check --status 2>/dev/null; then
        curl -fsSL --retry 3 --retry-all-errors \
            --connect-timeout 15 --max-time 120 "$url" -o "$stage/$name"
        printf '%s  %s\n' "$digest" "$stage/$name" | sha256sum --check --status
        install -m 644 "$stage/$name" "$cache/$name"
    fi
done <<'EOF'
https://maven.fabricmc.net/org/ow2/asm/asm/9.11.1/asm-9.11.1.jar
asm-9.11.1.jar
ae4e6e10d59d0a1500317764b21881ad883f8550e33c66e6142f7032c6fb566c
https://maven.fabricmc.net/org/ow2/asm/asm-tree/9.11.1/asm-tree-9.11.1.jar
asm-tree-9.11.1.jar
2b15c3c1b288a9fad3bb2cd6d988ba9521554914ed1f2a2029141fa3f483154a
https://maven.fabricmc.net/org/ow2/asm/asm-commons/9.11.1/asm-commons-9.11.1.jar
asm-commons-9.11.1.jar
6a5095ec53726156a78b2cd2efd45bc4e877754eca7c234f61224a53d6bfa661
https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar
lwjgl-3.3.3.jar
dc9c7b2d48e8396d68895f8902ffa01e46253de44dfe927533ff09457ebfeec4
https://libraries.minecraft.net/org/lwjgl/lwjgl-opengl/3.3.3/lwjgl-opengl-3.3.3.jar
lwjgl-opengl-3.3.3.jar
5062da750e5f7ec89e27e8b67b7d40fa8c4b16890159e35f828116ce6c8eca1e
EOF
