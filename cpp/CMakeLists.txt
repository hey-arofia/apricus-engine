add_library(apricus_gfx STATIC
    gfx/src/pixel_buffer.cpp
    gfx/src/renderer.cpp
    gfx/src/png_writer.cpp
    "${APRICUS_FFI_BRIDGE_HEADER}"
)

target_include_directories(apricus_gfx PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/gfx/include")
target_include_directories(apricus_gfx SYSTEM PUBLIC "${APRICUS_FFI_INCLUDE_DIR}")
target_link_libraries(apricus_gfx PUBLIC PkgConfig::CAIRO PkgConfig::PNG apricus_ffi)

add_executable(apricus
    shell/src/main.cpp
    shell/src/window.cpp
)

target_include_directories(apricus PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/shell/src"
    ${SDL2_INCLUDE_DIRS}
)
target_compile_definitions(apricus PRIVATE SDL_MAIN_HANDLED)
target_link_libraries(apricus PRIVATE apricus_gfx ${APRICUS_SDL2_TARGET})
set_target_properties(apricus PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}")

if(MSVC)
    set(APRICUS_WARNING_FLAGS /W4 /permissive-)
else()
    set(APRICUS_WARNING_FLAGS -Wall -Wextra -Wpedantic)
endif()

target_compile_options(apricus_gfx PRIVATE ${APRICUS_WARNING_FLAGS})
target_compile_options(apricus PRIVATE ${APRICUS_WARNING_FLAGS})

if(BUILD_TESTING)
    add_executable(apricus_gfx_tests gfx/tests/gfx_tests.cpp)
    target_link_libraries(apricus_gfx_tests PRIVATE apricus_gfx)
    target_compile_options(apricus_gfx_tests PRIVATE ${APRICUS_WARNING_FLAGS})
    add_test(NAME gfx_tests COMMAND apricus_gfx_tests)

    add_executable(apricus_keyboard_tests shell/tests/keyboard_tests.cpp)
    target_include_directories(apricus_keyboard_tests PRIVATE
        "${CMAKE_CURRENT_SOURCE_DIR}/shell/src"
        ${SDL2_INCLUDE_DIRS}
    )
    target_link_libraries(apricus_keyboard_tests PRIVATE ${APRICUS_SDL2_TARGET})
    target_compile_options(apricus_keyboard_tests PRIVATE ${APRICUS_WARNING_FLAGS})
    add_test(NAME keyboard_tests COMMAND apricus_keyboard_tests)
endif()
