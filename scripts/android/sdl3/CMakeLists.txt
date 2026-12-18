cmake_minimum_required(VERSION 3.18)
project(BambooSDL C CXX)

add_subdirectory("${SDL_SOURCE}" sdl)
target_sources(SDL3-static PRIVATE "${BAMBOO_SDL_DRIVER}")
set_property(SOURCE "${BAMBOO_SDL_DRIVER}" TARGET_DIRECTORY SDL3-static
    PROPERTY INCLUDE_DIRECTORIES "${GLFW_INCLUDE}")
target_compile_definitions(SDL3-static PRIVATE SDL_VIDEO_DRIVER_PRIVATE=1 BAMBOO_ANDROID_SDL3=1
    BAMBOO_ANDROID_SWAPPY=0 BAMBOO_ANDROID_VULKAN_GAME=$<BOOL:${BAMBOO_VULKAN_GAME}>)
target_include_directories(SDL3-static PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../android/game/host")
