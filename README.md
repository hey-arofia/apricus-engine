# Apricus Engine

Apricus Engine is an experimental browser engine written in Rust and C++20. It combines a cache-friendly arena DOM, a WHATWG HTML5 tokenizer and tree builder, a Cairo-based software renderer, and a small SDL2 preview shell behind a `cxx` FFI boundary.

The project is currently at the end of Phase 2: the DOM and HTML parsing stack are implemented and verified against the html5lib test suites, while the rendering pipeline is still driven by a hardcoded display list.

## Current Capabilities

- Arena-backed DOM (`apricus-dom`)
  - Contiguous node storage referenced by `NodeId(u32)`
  - Intrusive parent, child, and sibling links
  - O(1) insertion, removal, detaching, and reparenting
  - Depth-first traversal without reference cycles
  - Interned element and attribute names via `Symbol(u32)`
  - Template content fragments and document quirks-mode state
- HTML5 tokenizer (`apricus-html`)
  - Pull-based WHATWG state machine
  - Character reference decoding, including numeric entities
  - RCDATA, RAWTEXT, script data, CDATA, and XML coercion modes
  - Passes all 14 html5lib tokenizer fixture files
- HTML5 tree builder (`apricus-html`)
  - Insertion modes, stack of open elements, and active formatting elements
  - Adoption agency algorithm and foster parenting
  - Template contents, foreign content, and SVG/MathML integration points
  - DOCTYPE quirks, limited-quirks, and no-quirks classification
  - Passes the full html5lib tree-construction suite
- Rendering and shell
  - Cairo ARGB32 rasterization to straight RGBA8 pixel buffers
  - PNG output via libpng
  - Resizable SDL2 window with 60 FPS pacing
  - Headless and windowed modes with configurable dimensions
- Rust/C++ boundary
  - Static Rust library linked into the CMake target
  - C++ bindings generated with `cxx`
  - Display command conversion from idiomatic Rust enums to a C++-friendly tagged representation

## Project Layout

```text
apricus-engine/
├── Cargo.toml
├── CMakeLists.txt
├── crates/
│   ├── apricus-core/     Core display list and graphics types
│   ├── apricus-dom/      Arena DOM, nodes, attributes, and traversal
│   ├── apricus-ffi/      cxx bridge and viewport state
│   └── apricus-html/     HTML5 tokenizer and tree builder
├── cpp/
│   ├── gfx/              Pixel buffers, Cairo renderer, PNG writer
│   └── shell/            SDL2 window and application entry point
└── LICENSE
