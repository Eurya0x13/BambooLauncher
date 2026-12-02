cmake_minimum_required(VERSION 3.22)
project(BambooGlibcHost LANGUAGES C)

find_package(GlibcWorkerJvmJni CONFIG REQUIRED)

if(BAMBOO_GLIBC_PROBE)
    add_executable(bamboo_glibc_host entry.c bridge.c ../host/jvm.c)
    target_include_directories(bamboo_glibc_host PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
    target_compile_features(bamboo_glibc_host PRIVATE c_std_11)
    target_compile_definitions(bamboo_glibc_host PRIVATE _GNU_SOURCE
        BAMBOO_GUEST_LOADER="libguest_same_thread_loader.so"
        BAMBOO_GUEST_SERVICE="libguest_same_thread_service.so")
    target_compile_options(bamboo_glibc_host PRIVATE -Wall -Wextra)
    target_link_libraries(bamboo_glibc_host PRIVATE glibc_worker::signal_bootstrap glibc_worker::jvm_jni_static log dl)
    set_target_properties(bamboo_glibc_host PROPERTIES OUTPUT_NAME libbamboo_glibc_host.so)
else()
    add_library(bamboo_glibc SHARED bridge.c worker.c)
    target_include_directories(bamboo_glibc PRIVATE "${CMAKE_CURRENT_BINARY_DIR}" "${GW_BOOTSTRAP_INCLUDE}")
    target_compile_features(bamboo_glibc PRIVATE c_std_11)
    target_compile_definitions(bamboo_glibc PRIVATE _GNU_SOURCE
        BAMBOO_GUEST_LOADER="libguest_loader.so" BAMBOO_GUEST_SERVICE="libbamboo_guest_worker.so")
    target_compile_options(bamboo_glibc PRIVATE -Wall -Wextra -fvisibility=hidden)
    target_link_options(bamboo_glibc PRIVATE -Wl,--exclude-libs,ALL)
    target_link_libraries(bamboo_glibc PRIVATE glibc_worker::jvm_jni_static log dl)
endif()
