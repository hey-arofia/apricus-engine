# Contributing to Apricus Engine

Thanks for your interest in contributing to Apricus Engine. This document describes how to set up the project, run tests, and submit changes on Windows, macOS, and Linux.

## Before You Start

- Search existing issues before opening a new one.
- Open an issue to discuss larger changes before starting implementation.
- Keep pull requests focused on a single change or related group of changes.
- Report security vulnerabilities privately as described in [`SECURITY.md`](SECURITY.md) instead of opening a public issue.

## Platform Support

The project is intended to build and run on Windows, macOS, and Linux. The CMake build selects the appropriate Rust system libraries for each platform, and the renderer and shell use portable APIs from Cairo, libpng, and SDL2.

The Windows GNU toolchain with MSYS2 UCRT64 is the configuration currently used by the maintainer. macOS and Linux contributors are welcome; if a platform-specific build issue appears, please open an issue or pull request with your compiler, Rust target, and CMake output.

## Development Setup

### Common Requirements

- Rust toolchain with Cargo
- CMake 3.24 or newer
- Ninja or another CMake generator
- C++20 compiler
- `pkg-config` or `pkgconf`
- Cairo
- libpng
- SDL2

### Windows

The recommended setup uses MSYS2 with the UCRT64 environment and the GNU Rust toolchain.

Install the MSYS2 packages from an MSYS2 UCRT64 shell:

```sh
pacman -S --needed \
  mingw-w64-ucrt-x86_64-gcc \
  mingw-w64-ucrt-x86_64-cmake \
  mingw-w64-ucrt-x86_64-ninja \
  mingw-w64-ucrt-x86_64-pkgconf \
  mingw-w64-ucrt-x86_64-cairo \
  mingw-w64-ucrt-x86_64-libpng \
  mingw-w64-ucrt-x86_64-SDL2
```

Install Rust with the GNU target if it is not already available:

```sh
rustup default stable-x86_64-pc-windows-gnu
```

Run the build and test commands from the MSYS2 UCRT64 shell so that `g++`, `pkg-config`, CMake, and Cargo are all on `PATH`. The CMake build locates the `SDL2` library and links the required Windows system libraries automatically.

The CMake files include MSVC library naming support, but MSVC builds are not currently the primary tested configuration on Windows.

### macOS

Install the dependencies with Homebrew:

```sh
brew install cmake ninja pkgconf cairo libpng sdl2
```

Use a stable Rust toolchain:

```sh
rustup default stable
```

If CMake cannot locate `SDL2` or another Homebrew dependency, add Homebrew's pkg-config directories before configuring:

```sh
export PKG_CONFIG_PATH="$(brew --prefix)/lib/pkgconfig:$(brew --prefix sdl2)/lib/pkgconfig:$PKG_CONFIG_PATH"
```

If CMake still cannot find `SDL2`, pass the Homebrew prefix explicitly:

```sh
cmake -S . -B build -G Ninja -DCMAKE_PREFIX_PATH="$(brew --prefix sdl2)"
```

On Apple Silicon, Homebrew uses `/opt/homebrew`; `brew --prefix` resolves the correct path for the current machine.

### Linux

Install the build tools and dependencies with your distribution's package manager.

Debian or Ubuntu:

```sh
sudo apt update
sudo apt install build-essential cmake ninja-build pkg-config libcairo2-dev libpng-dev libsdl2-dev
```

Fedora:

```sh
sudo dnf install gcc-c++ cmake ninja-build pkgconf-pkg-config cairo-devel libpng-devel SDL2-devel
```

Arch Linux:

```sh
sudo pacman -S --needed base-devel cmake ninja pkgconf cairo libpng sdl2
```

Install Rust with rustup if it is not already installed:

```sh
rustup default stable
```

Windowed mode requires an available display server such as X11 or Wayland. Headless PNG rendering works without a graphical session. On a headless machine with X11 libraries installed, you can run the windowed shell under Xvfb:

```sh
xvfb-run -a ./build/apricus --window
```

## Build

Configure and build from the repository root. These commands are the same on Windows, macOS, and Linux:

```sh
cmake -S . -B build -G Ninja
cmake --build build
```

The CMake build invokes Cargo to build the Rust FFI static library, then links it into the C++ graphics library and executable.

To build and test the Rust workspace directly:

```sh
cargo build --workspace
cargo test --workspace
cargo check --workspace --all-targets
```

## Run

Headless PNG render:

```sh
./build/apricus --headless out.png page.html --width 800 --height 600
```

On Windows, run:

```sh
./build/apricus.exe --headless out.png page.html --width 800 --height 600
```

Windowed preview:

```sh
./build/apricus --window page.html --width 800 --height 600
# The window keeps a live page: clicks go to page scripts, scrolling re-renders, and resizing reflows.
```

On Windows, run:

```sh
./build/apricus.exe --window page.html --width 800 --height 600
# The window keeps a live page: clicks go to page scripts, scrolling re-renders, and resizing reflows.
```

The shell renders HTML documents end to end: `apricus-html` parses the markup, `apricus-css` resolves styles, `apricus-layout` builds the layout tree, shapes text, and paints a display list of rectangles and glyph outlines, and the Cairo renderer rasterizes that list. Input files are limited to 64 MiB, and layout tree depth is capped so deeply nested markup cannot exhaust the stack. Script execution is not implemented yet.

## Tests

Run the full Rust test suite from any platform:

```sh
cargo test --workspace
```

Run the C++ graphics tests:

```sh
ctest --test-dir build --output-on-failure
```

The painting tests in `crates/apricus-layout/tests/paint.rs` and the FFI tests in `crates/apricus-ffi` cover the document-to-display-list pipeline. The HTML parser tests read vendored html5lib fixtures from `crates/apricus-html/tests/html5lib-tests`. To test against another checkout, set `APRICUS_HTML5LIB_TESTS` to its path.

On Windows with PowerShell:

```powershell
$env:APRICUS_HTML5LIB_TESTS = "C:\path\to\html5lib-tests"
cargo test --workspace
```

On macOS, Linux, or an MSYS2 shell:

```sh
export APRICUS_HTML5LIB_TESTS=/path/to/html5lib-tests
cargo test --workspace
```

The CSS tests include unit tests and fixture-backed harnesses for the vendored Web Platform Tests files under `crates/apricus-css/tests/wpt`. The layout tests in `crates/apricus-layout/tests` parse HTML documents, compute styles, and verify formatting trees, box model geometry, margin collapsing, auto margins, sizing modes, inline formatting, shaping and font fallback, alignment, and quirks behavior. The shaping and inline tests use the deterministic `ApricusTest-Regular.ttf`, `ApricusTest-Bold.ttf`, `ApricusTest-Italic.ttf`, and `ApricusTest-Subset.ttf` fixtures under `crates/apricus-layout/tests/fixtures` together with `compute_layout_with_fonts` or `layout_document_with_fonts` so they do not depend on system fonts. They run as part of `cargo test --workspace`; no extra environment variable is required for those fixtures.

## Project Structure

- `crates/apricus-core`: shared display-list and graphics types
- `crates/apricus-css`: CSS tokenizer, parser, selectors, cascade, computed styles, user-agent defaults, and WPT tests
- `crates/apricus-dom`: arena-backed DOM, node storage, attributes, and traversal
- `crates/apricus-ffi`: Rust-to-C++ bridge and viewport state
- `crates/apricus-html`: HTML5 tokenizer and tree builder
- `crates/apricus-layout`: layout tree construction, box model geometry, text shaping and font fallback, inline formatting contexts, block layout, margin collapsing, auto margins, min/max constraints, and quirks layout behavior
- `cpp/gfx`: Cairo renderer, pixel buffers, and PNG writer
- `cpp/shell`: SDL2 window shell and application entry point

## Coding Guidelines

### General

- Keep changes focused and avoid unrelated formatting or refactoring.
- Prefer clear names and small, focused functions over explanatory comments.
- Do not add comments in source, build, or configuration files, including Rust, C++, CMake, TOML, and scripts. Code and tests should be self-explanatory.
- Follow the existing style and conventions in the surrounding code.
- Do not commit build outputs or generated artifacts.

### Rust

- Format Rust code in the crates you modify.
- Keep public APIs explicit and documented through naming and tests rather than doc comments.
- Prefer safe Rust with clear ownership and minimal allocation.
- Keep DOM node identity stable and avoid introducing reference cycles.
- Preserve O(1) insertion, removal, and reparenting behavior in `apricus-dom`.

### HTML Parser

- Follow the current WHATWG HTML parsing specification and existing insertion-mode structure.
- Add or update focused tests in `crates/apricus-html/tests` for behavior changes.
- Run the tokenizer and tree-construction fixture suites before submitting parser changes.
- Do not modify vendored html5lib fixtures or their license file unless updating the vendored test suite itself. Discuss fixture updates in an issue first.
- Keep parser behavior independent of any particular test fixture.

### CSS

- Follow CSS Syntax Level 3 and the relevant CSS specifications for parsing, selector matching, and computed values.
- Preserve custom property token streams and handle CSS-wide keywords consistently across declarations.
- Keep selector matching right-to-left and retain the ancestor Bloom filter path for combinator matching.
- Keep user-agent defaults for HTML block structure, table formatting displays, hidden inputs, and form-control box sizing in the user-agent stylesheet, with quirks-only form-control rules gated on document quirks mode.
- Add focused unit tests in `crates/apricus-css/src` and fixture-backed tests in `crates/apricus-css/tests` for behavior changes.
- Run the CSS unit tests and Web Platform Tests harnesses before submitting CSS changes.
- Do not modify vendored WPT fixtures or their license file unless updating the vendored test suite itself. Discuss fixture updates in an issue first.

### Layout

- Keep layout driven by `ComputedStyle` values from `apricus-css` and DOM structure from `apricus-dom`.
- Preserve the `BlockNode`, `InlineNode`, `AnonymousBlock`, and `TableWrapper` box variants, including `display: none` omission, `display: contents` flattening, and anonymous block grouping for inline runs.
- Keep content, padding, border, and margin box geometry consistent across nested blocks, inline boxes, and translated descendants.
- Preserve `content-box` and `border-box` sizing, percentage padding and margin resolution, min/max constraints, and auto-margin resolution.
- Cover adjacent-sibling and parent-child margin collapsing, negative margins, and collapse-through empty blocks with focused tests.
- Cover quirks-mode percentage-height resolution, absolute-positioned and table boundaries, table-cell height box sizing, and form-control box sizing rules with focused tests.
- Keep text shaping and metrics behind `FontDatabase` so face selection, shaping, fallback, and spacing behavior remain consistent across block and inline layout.
- Keep inline layout split into style resolution, flattening/whitespace/break preprocessing, and line wrapping and commit logic; preserve fragment edge geometry and baseline handling when extending it.
- Cover `white-space` collapsing and preservation, UAX #14 breaks, nested inline and inline-block layout, split fragments, `text-align`, `vertical-align`, and the quirks/limited-quirks empty-inline line-height quirk with focused tests.
- Use the deterministic `ApricusTest-*.ttf` fixtures and the `*_with_fonts` layout APIs in tests rather than depending on system fonts.
- Add focused tests in `crates/apricus-layout/tests` for layout behavior changes.

### C++

- Use C++20 and keep code warning-free with `-Wall -Wextra -Wpedantic`, Apple Clang's equivalent warnings, or the MSVC equivalent.
- Keep rendering code independent of SDL2 where possible so headless rendering remains usable.
- Preserve the separation between pixel storage, rendering, PNG encoding, and the window shell.
- Avoid platform-specific APIs when a portable C++20 or SDL2/Cairo/libpng alternative is available.
- If platform-specific code is necessary, guard it with the appropriate preprocessor macro and keep the non-platform fallback working.

### Rust/C++ FFI

- Keep the `cxx` bridge small and place conversion logic in `crates/apricus-ffi`.
- Remember that `cxx` does not support data-carrying Rust enums directly. Use the existing tagged-struct representation at the boundary and convert to idiomatic Rust enums in the core.
- Update bridge conversion tests when changing display or viewport types.
- Ensure C++ targets link the Rust static library and its required system libraries through the existing CMake imported target.
- Keep Rust system library lists in `CMakeLists.txt` up to date for Windows, macOS, and Linux.

## Testing Expectations

- Add tests for new behavior and bug fixes.
- Keep existing tests passing.
- Run `cargo check --workspace --all-targets` before submitting.
- Run `cargo test --workspace` and `ctest --test-dir build --output-on-failure`.
- For parser changes, confirm all html5lib tokenizer and tree-construction fixtures pass.
- For CSS changes, run the `apricus-css` unit tests and selector and quirks WPT harnesses as part of `cargo test --workspace`.
- For layout changes, verify formatting tree construction, nested content/padding/border/margin geometry, margin collapsing, box-sizing, auto margins, inline layout, min/max constraints, and quirks-mode behavior with `cargo test -p apricus-layout`.
- For DOM changes, verify traversal, detaching, reparenting, and removal behavior with stale IDs.
- For renderer or shell changes, verify both headless PNG output and windowed mode when possible.
- For cross-platform changes, test on your available platform and mention which platforms were tested in the pull request.

## Submitting Changes

1. Create a branch for your work.
2. Make focused commits with clear messages.
3. Ensure tests and builds pass locally.
4. Open a pull request describing what changed and why.
5. Link any related issues and mention the operating system, compiler, and Rust target you tested with.

Please avoid mixing unrelated changes into the same pull request.

## License

By contributing to Apricus Engine, you agree that your contributions will be licensed under the Mozilla Public License 2.0.

Vendored third-party test fixtures remain under their original upstream license. See `crates/apricus-html/tests/html5lib-tests/LICENSE` and `crates/apricus-css/tests/wpt/LICENSE.md`.
