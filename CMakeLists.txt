cmake_minimum_required(VERSION 3.24)
project(apricus VERSION 0.1.0 LANGUAGES CXX)

include(CTest)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(PkgConfig REQUIRED)
pkg_check_modules(CAIRO REQUIRED IMPORTED_TARGET cairo)
pkg_check_modules(PNG REQUIRED IMPORTED_TARGET libpng)
pkg_check_modules(SDL2 REQUIRED IMPORTED_TARGET sdl2)

if(WIN32)
    find_library(SDL2_LIBRARY NAMES SDL2 SDL2d HINTS ${SDL2_LIBRARY_DIRS} REQUIRED)
    set(APRICUS_SDL2_TARGET "${SDL2_LIBRARY}")
else()
    set(APRICUS_SDL2_TARGET PkgConfig::SDL2)
endif()

find_program(CARGO_EXECUTABLE NAMES cargo REQUIRED)

set(APRICUS_CARGO_TARGET_DIR "${CMAKE_BINARY_DIR}/cargo")
if(MSVC)
    set(APRICUS_FFI_LIBRARY_NAME "apricus_ffi.lib")
else()
    set(APRICUS_FFI_LIBRARY_NAME "libapricus_ffi.a")
endif()

set(APRICUS_FFI_LIBRARY "${APRICUS_CARGO_TARGET_DIR}/release/${APRICUS_FFI_LIBRARY_NAME}")
set(APRICUS_FFI_INCLUDE_DIR "${APRICUS_CARGO_TARGET_DIR}/cxxbridge")
set(APRICUS_FFI_BRIDGE_HEADER "${APRICUS_FFI_INCLUDE_DIR}/apricus-ffi/src/lib.rs.h")

file(GLOB_RECURSE APRICUS_RUST_SOURCES CONFIGURE_DEPENDS
    "${CMAKE_SOURCE_DIR}/crates/*.rs"
    "${CMAKE_SOURCE_DIR}/crates/*/Cargo.toml"
)

set(APRICUS_RUST_INPUTS
    "${CMAKE_SOURCE_DIR}/Cargo.toml"
    "${CMAKE_SOURCE_DIR}/Cargo.lock"
    ${APRICUS_RUST_SOURCES}
)

add_custom_command(
    OUTPUT "${APRICUS_FFI_LIBRARY}" "${APRICUS_FFI_BRIDGE_HEADER}"
    COMMAND "${CMAKE_COMMAND}" -E env "CARGO_TARGET_DIR=${APRICUS_CARGO_TARGET_DIR}"
            "${CARGO_EXECUTABLE}" build --release --locked -p apricus-ffi
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    DEPENDS ${APRICUS_RUST_INPUTS}
    COMMENT "Building Rust FFI static library with cxx"
    VERBATIM
)

add_custom_target(apricus_ffi_cargo DEPENDS "${APRICUS_FFI_LIBRARY}" "${APRICUS_FFI_BRIDGE_HEADER}")
set_source_files_properties("${APRICUS_FFI_BRIDGE_HEADER}" PROPERTIES GENERATED TRUE)

if(WIN32)
    set(APRICUS_RUST_SYSTEM_LIBS advapi32 bcrypt cfgmgr32 dbghelp ntdll userenv ws2_32)
elseif(APPLE)
    set(APRICUS_RUST_SYSTEM_LIBS "")
else()
    set(APRICUS_RUST_SYSTEM_LIBS dl pthread m)
endif()

add_library(apricus_ffi STATIC IMPORTED GLOBAL)
set_target_properties(apricus_ffi PROPERTIES
    IMPORTED_LOCATION "${APRICUS_FFI_LIBRARY}"
    INTERFACE_LINK_LIBRARIES "${APRICUS_RUST_SYSTEM_LIBS}"
)
add_dependencies(apricus_ffi apricus_ffi_cargo)

add_subdirectory(cpp)
