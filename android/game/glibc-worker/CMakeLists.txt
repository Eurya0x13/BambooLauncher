cmake_minimum_required(VERSION 3.22)
project(BambooGlibcHost LANGUAGES C)

if(NOT ANDROID_ABI STREQUAL "arm64-v8a")
    message(FATAL_ERROR "The BambooJDK borrowed carrier requires Android ARM64")
endif()

add_compile_options("$<$<CONFIG:Release>:-g0>")

add_library(android_jni SHARED IMPORTED)
set_target_properties(android_jni PROPERTIES
    IMPORTED_LOCATION "${BAMBOO_ANDROID_JNI_SDK}/libglibc_bridge.so"
    INTERFACE_INCLUDE_DIRECTORIES
        "${BAMBOO_ANDROID_JNI_SDK}/include;${BAMBOO_ANDROID_JNI_SDK}/include/internal")

add_library(bamboo_glibc SHARED bridge.c)
target_compile_features(bamboo_glibc PRIVATE c_std_11)
target_compile_definitions(bamboo_glibc PRIVATE _GNU_SOURCE)
target_compile_options(bamboo_glibc PRIVATE -Wall -Wextra -fvisibility=hidden)
target_link_libraries(bamboo_glibc PRIVATE android_jni dl)
target_link_options(bamboo_glibc PRIVATE "-Wl,-rpath,$ORIGIN")

if(BAMBOO_GLIBC_PROBE)
    add_executable(bamboo_glibc_host entry.c ../host/jvm.c)
    target_compile_features(bamboo_glibc_host PRIVATE c_std_11)
    target_compile_definitions(bamboo_glibc_host PRIVATE _GNU_SOURCE)
    target_compile_options(bamboo_glibc_host PRIVATE -Wall -Wextra)
    target_link_libraries(bamboo_glibc_host PRIVATE android_jni log dl)
    target_link_options(bamboo_glibc_host PRIVATE "-Wl,-rpath,$ORIGIN")
    set_target_properties(bamboo_glibc_host PROPERTIES OUTPUT_NAME libbamboo_glibc_host.so)
endif()
