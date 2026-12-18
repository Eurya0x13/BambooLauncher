#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "$0")/../../.." && pwd)"
source_dir="$root/android/game/lwjgl2"
patch_dir="$root/android/third_party/lwjgl2"
upstream="$(realpath "${1:?pass the verified LWJGL 2 source archive}")"
stock="$(realpath "${2:?pass the verified Mojang LWJGL 2 JAR}")"
glfw_include="$(realpath "${3:?pass the GLFW include directory}")"
clang="$(realpath -s "${4:?pass the ARM64 Android NDK clang wrapper}")"
native_dir="$(realpath "${5:?pass the game host native directory}")"
library="${6:?pass the packaged LWJGL library name}"
staging="$(mktemp -d "${TMPDIR:-/tmp}/bamboo-lwjgl2.XXXXXX")"
trap 'rm -rf -- "$staging"' EXIT
tar -xf "$upstream" --strip-components 1 -C "$staging"
cd "$staging"

# Generate C only. JDK 17 rejects generating Java classes named after input templates.
GIT_CEILING_DIRECTORIES="$staging" git apply "$patch_dir/native-only-generator.patch"
mkdir -p generated/processor generated/opengl generated/openal generated/headers generated/classes
find src/java/org/lwjgl/util/generator -name '*.java' | sort > generated/generator-sources
javac --release 8 -cp "$stock" -d generated/processor @generated/generator-sources
generator=(--release 8 -proc:only -processor org.lwjgl.util.generator.GeneratorProcessor
    -processorpath "generated/processor:$stock" -cp "generated/processor:$stock:src/templates"
    "-Abinpath=$staging/generated/processor")
javac "${generator[@]}" -d generated/opengl -Atypemap=org.lwjgl.util.generator.opengl.GLTypeMap \
    -Acontextspecific src/templates/org/lwjgl/opengl/*.java
javac "${generator[@]}" -d generated/openal -Atypemap=org.lwjgl.util.generator.openal.ALTypeMap \
    src/templates/org/lwjgl/openal/*.java
javac --release 8 -cp "$stock" -h generated/headers -d generated/classes \
    src/java/org/lwjgl/{BufferUtils,DefaultSysImplementation}.java \
    src/java/org/lwjgl/opengl/{GLContext,CallbackUtil}.java src/java/org/lwjgl/openal/AL.java

native=src/native
common="$native/common"
"$clang" -std=c11 -D_GNU_SOURCE -shared -fPIC -O2 "-Wl,--no-undefined,-soname,$library" \
    -I "$glfw_include" -I "$common" -I "$common/opengl" -I generated/headers \
    "$source_dir/window_jni.c" \
    "$common"/{common_tools,extal,org_lwjgl_BufferUtils,org_lwjgl_openal_AL}.c \
    "$common"/org_lwjgl_openal_ALC10.c "$common"/org_lwjgl_openal_ALC11.c \
    "$common"/opengl/{extgl,org_lwjgl_opengl_GLContext,org_lwjgl_opengl_CallbackUtil}.c \
    "$native/linux/linux_al.c" generated/opengl/*.c generated/openal/*.c \
    -L "$native_dir" -lbamboo_game -llog -ldl -o "$staging/$library"
install -m 644 "$staging/$library" "$native_dir/$library"
install -m 644 doc/LICENSE "$native_dir/LWJGL2-LICENSE.txt"
