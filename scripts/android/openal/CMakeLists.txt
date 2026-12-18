cmake_minimum_required(VERSION 3.20)
project(BambooOpenAL LANGUAGES C CXX)
option(BAMBOO_OBOE_TEST_OPENSL "Run the standalone probe through Oboe's OpenSL ES backend" OFF)
add_subdirectory("${OPENAL_SOURCE}" openal)
target_include_directories(OpenAL PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../android/game/openal")
target_sources(OpenAL PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../android/game/openal/microphone.c")
target_sources(OpenAL PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../android/game/openal/output_defaults.cpp")
if(BAMBOO_OBOE_TEST_OPENSL)
    target_compile_definitions(oboe PRIVATE OBOE_ENABLE_AAUDIO=0)
endif()
