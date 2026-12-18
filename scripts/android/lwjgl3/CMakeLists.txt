cmake_minimum_required(VERSION 3.18)
project(BambooLwjgl C CXX)

set(bindings "${LWJGL_SOURCE}/modules/lwjgl")
set(core "${bindings}/core/src")
file(GLOB core_sources
    "${core}/main/c/*.c"
    "${core}/generated/c/*.c"
    "${core}/generated/c/linux/*.c")
# io_uring is a desktop Linux binding. The Android host uses the system event loop.
list(FILTER core_sources EXCLUDE REGEX "_liburing_")
file(GLOB gl_sources "${bindings}/opengl/src/generated/c/*.c")
list(FILTER gl_sources EXCLUDE REGEX "_WGL[.]c$")
file(GLOB vma_sources "${bindings}/vma/src/generated/c/*.cpp")

add_library(lwjgl SHARED ${core_sources})
add_library(lwjgl_opengl SHARED ${gl_sources})
add_library(lwjgl_vma SHARED ${vma_sources})
foreach(library IN ITEMS lwjgl lwjgl_opengl lwjgl_vma)
    target_compile_features(${library} PRIVATE c_std_11 cxx_std_20)
    target_compile_definitions(${library} PRIVATE LWJGL_LINUX LWJGL_arm64 _GNU_SOURCE
        _FILE_OFFSET_BITS=64)
    target_compile_options(${library} PRIVATE -fvisibility=hidden)
    target_include_directories(${library} PRIVATE "${core}/main/c" "${core}/main/c/linux")
    target_link_options(${library} PRIVATE -Wl,--no-undefined)
endforeach()
target_include_directories(lwjgl PRIVATE "${LIBFFI_BUILD}/include")
target_link_libraries(lwjgl PRIVATE "${LIBFFI_BUILD}/.libs/libffi.a" dl m)
target_link_options(lwjgl PRIVATE -Wl,--exclude-libs,libffi.a)
target_include_directories(lwjgl_opengl PRIVATE "${bindings}/opengl/src/main/c")
target_include_directories(lwjgl_vma PRIVATE "${bindings}/vma/src/main/c"
    "${bindings}/vulkan/src/main/c")
