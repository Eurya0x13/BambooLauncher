#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cache=${BAMBOO_PIXEL_TEST_CACHE:-$root/target/pixel-test-dependencies}
mkdir -p "$cache"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

while read -r artifact digest; do
    module=${artifact%%-3.3.3*}
    file="$cache/$artifact"
    if ! printf '%s  %s\n' "$digest" "$file" | sha256sum --check --status 2>/dev/null; then
        curl -fsSL --retry 3 --retry-all-errors \
            "https://repo.maven.apache.org/maven2/org/lwjgl/$module/3.3.3/$artifact" -o "$stage/download"
        printf '%s  %s\n' "$digest" "$stage/download" | sha256sum --check --status
        mv "$stage/download" "$file"
    fi
done <<'EOF'
lwjgl-3.3.3.jar dc9c7b2d48e8396d68895f8902ffa01e46253de44dfe927533ff09457ebfeec4
lwjgl-3.3.3-natives-linux.jar e663738c519a06f6d659882fa8e4e09af7f10e921929ee5cc54a7587f62ed4c9
lwjgl-glfw-3.3.3.jar bedc757fd2b1b255146db26b74b9cbd1fcf5644b89b47b104fa721c741604259
lwjgl-glfw-3.3.3-natives-linux.jar b8306062b17741f34269088751421f1ac21a597bfbbd0c6c61226301cde744b8
lwjgl-opengl-3.3.3.jar 5062da750e5f7ec89e27e8b67b7d40fa8c4b16890159e35f828116ce6c8eca1e
lwjgl-opengl-3.3.3-natives-linux.jar d823a92c6a2810b5112da304dcc6abcd4cb102706f74f7e934a223cea2051250
EOF
mkdir -p "$stage/classes"
javac --release 17 -cp "$cache/*" -sourcepath core/java:test/core/java -d "$stage/classes" \
    test/core/java/TerrainFacingPixelsTest.java
java -ea -Xverify:all -cp "$stage/classes:$cache/*" dev.bamboo.terrain.TerrainFacingPixelsTest
