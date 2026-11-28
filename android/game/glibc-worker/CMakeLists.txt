cmake_minimum_required(VERSION 3.22)
project(BambooGlibcHost LANGUAGES C)

find_package(GlibcWorkerJvmJni CONFIG REQUIRED)

add_executable(bamboo_glibc_host entry.c ../host/jvm.c)
target_include_directories(bamboo_glibc_host PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
target_compile_features(bamboo_glibc_host PRIVATE c_std_11)
target_compile_definitions(bamboo_glibc_host PRIVATE _GNU_SOURCE)
target_compile_options(bamboo_glibc_host PRIVATE -Wall -Wextra)
target_link_libraries(bamboo_glibc_host PRIVATE
    glibc_worker::signal_bootstrap glibc_worker::jvm_jni_static log dl)
set_target_properties(bamboo_glibc_host PROPERTIES OUTPUT_NAME libbamboo_glibc_host.so)
