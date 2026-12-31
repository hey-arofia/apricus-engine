# Apricus Engine v1.2.0

Apricus Engine is an embeddable browser engine written in Rust and C++20. It combines a cache-friendly arena DOM, a WHATWG HTML5 tokenizer and tree builder, a CSS parser with selector matching, cascade, and computed styles, a layout engine with formatting trees and box model geometry, an embedded JavaScript engine with DOM bindings, a Cairo-based software renderer, and a small SDL2 preview shell behind a `cxx` FFI boundary.

The DOM, HTML parsing, CSS style computation, layout engine, scripting, and software rendering stacks are connected end to end. HTML documents are parsed, scripted, styled, laid out, converted into a display list of backgrounds, borders, images, and shaped glyph outlines, and rasterized to a pixel buffer or PNG image. The pipeline is verified against the html5lib test suites, vendored Web Platform Tests fixtures, and focused layout, scripting, painting, and graphics tests.

## Status and Limits

Apricus Engine 1.2.0 is a general-purpose embedded browser engine for browser projects. The shell and FFI load local files and `http://` or `https://` resources with TLS, and the `Page` API supports live scripts, clicks, keyboard events, resizing, scrolling, and evaluation. Links and HTML forms navigate between pages, including GET query strings and POST form bodies.

It does not match Chromium or Gecko. Layout supports block, inline, flexbox, table cells in rows, replaced elements, forms, lists, relative positioning, and basic absolute and fixed positioning. Table column widths are resolved per row, so columns in different rows can differ in width. Floats, CSS grid, animations, web fonts, canvas, iframes, and non-blocking networking are not implemented. DNS, cookies across pages, same-origin policy, and sandboxing are missing. Some modern sites will render differently or fail scripts that use unimplemented APIs.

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
- CSS engine (`apricus-css`)
  - CSS Syntax Level 3 tokenizer and recursive-descent stylesheet and inline-style parser
  - Custom property token-stream preservation with `var()` substitution, fallbacks, inheritance, and cycle handling
  - Selector parsing and right-to-left matching with combinators, attribute selectors, logical pseudo-classes, child-indexed pseudo-classes, and state pseudo-classes
  - Specificity `(a, b, c)`, origin and `!important` cascade ordering, inline styles, and source-order resolution
  - Ancestor tag and class Bloom filters for fast selector rejection
  - Parallel declaration matching and computed-style resolution using Rayon
  - `ComputedStyle` output per `NodeId`, including inherited properties, CSS-wide keywords, and shorthand serialization
  - Quirks-mode class and ID ASCII case-insensitive matching, hashless hex colors, and unitless lengths on WHATWG-whitelisted properties
  - User-agent defaults for block structure, table formatting displays, hidden inputs, standards/quirks form-control box sizing, body spacing, heading sizes, emphasis, paragraph/list margins, and monospace code
  - Unit tests plus Web Platform Tests harnesses for selectors and quirks-mode behavior
- Layout engine (`apricus-layout`)
  - Layout tree construction from computed styles with `BlockNode`, `InlineNode`, `AnonymousBlock`, and `TableWrapper` boxes
  - Basic flexbox layout with row and column directions, reverse order, `gap`, `justify-content`, and `align-items`
  - Table row layout that places cells side by side, honors declared cell widths, and stretches auto-height cells to a shared row height
  - Replaced element sizing for images, form controls, and media elements, including HTML `width` and `height` attributes and image aspect ratios
  - Relative positioning and basic absolute and fixed positioning with `top`, `right`, `bottom`, and `left` offsets
  - List item markers for disc, circle, square, decimal, and alphabetic list styles
  - `display: none` omission, `display: contents` flattening, and anonymous block grouping for inline runs between block-level siblings
  - Box model geometry for content, padding, border, and margin boxes with `content-box` and `border-box` sizing
  - Percentage padding and margin resolution, min/max constraints, and resolved auto margins
  - Adjacent-sibling and parent-child margin collapsing, including negative margins and collapse-through empty blocks
  - Text shaping and metrics through `rustybuzz` and `ttf-parser`, including kerning, ligatures, letter spacing, and word spacing
  - Deterministic face selection from `font-family`, `font-size`, `font-weight`, and `font-style`, with family-list, generic-family, and per-character fallback plus an approximate fallback when no fonts are available
  - White-space collapsing and preservation for `normal`, `nowrap`, `pre`, `pre-wrap`, `pre-line`, and `break-spaces`, with `unicode-linebreak` UAX #14 break opportunities and forced line breaks
  - Inline formatting contexts mixing text, nested inline boxes, inline-blocks, and line breaks, with split inline fragments that retain left/right borders, padding, and margins across wrapped lines
  - `text-align` handling for `start`, `end`, `left`, `right`, `center`, and `justify` on wrapped lines
  - `vertical-align` handling for `baseline`, `middle`, `top`, `bottom`, `text-top`, `text-bottom`, `sub`, `super`, lengths, and percentages
  - Shrink-to-fit inline-block sizing, nested inline geometry translation, and text/atomic fragment glyph placement
  - The WHATWG empty-inline `line-height` quirk in quirks and limited-quirks modes when an inline has no content and zero used horizontal margins, borders, and padding
  - Quirks-mode percentage-height resolution through auto-height ancestors to the nearest definite block container or viewport, with absolute-positioned and table boundaries
  - Quirks-mode table-cell height box sizing and standards/quirks form-control box sizing rules
  - Integration helpers that compute styles and layout trees from HTML documents or existing computed style maps, including `*_with_fonts` variants for deterministic font databases
  - Focused tests for nested geometry, box sizing, margin collapsing, auto margins, formatting trees, shaping and font fallback, inline layout and fragment splitting, alignment, min/max constraints, and quirks behavior
- Rendering and shell
  - Image decoding for PNG, JPEG, GIF, and WebP, used by `<img>` and CSS `background-image`
  - Cairo ARGB32 rasterization to straight RGBA8 pixel buffers, including scaled image drawing
  - PNG output via libpng
  - Resizable SDL2 window with 60 FPS pacing, reflow on resize, and wheel scrolling
  - Headless, windowed, and DOM dump modes with configurable viewport dimensions
  - Bounded input file reading with clear errors for missing, unreadable, or oversized files
  - Document rendering from HTML through layout and painting to a display list
  - Backgrounds, per-side borders, visibility handling, and scroll offsets in painting
  - Text painted from shaped glyph outlines using the same font faces selected during layout
  - Layout tree depth limit that prevents stack exhaustion on maliciously nested markup
- Page engine and scripting (`apricus-engine`)
  - Live `Page` API for loading, rendering, resizing, scrolling, clicking elements, evaluating scripts, reading the title, and dumping the DOM
  - Resource loading from files, memory, `data:` URLs, and `http://` or `https://` URLs with TLS, redirects, gzip, and a 16 MiB response limit
  - Browser APIs for `classList`, `matches`, `closest`, `contains`, `getElementsByClassName`, `localStorage`, `sessionStorage`, `document.cookie`, `innerWidth`, `innerHeight`, `devicePixelRatio`, and keyboard events
  - DOM events that bubble from the target through ancestors to `window`, with `preventDefault`, `stopPropagation`, `defaultPrevented`, `addEventListener`, and inline `on*` handler attributes
  - Synchronous `fetch` and `XMLHttpRequest` backed by the page resource loader, plus a minimal `navigator` object
  - Link activation and form submission: GET forms append an encoded query string, POST forms send an encoded body, and the page navigates to the result
  - Linked, imported, inline, and `@supports`/`@media` stylesheet collection in document order
  - JavaScript execution through an embedded ECMAScript engine (Boa) with Annex B legacy syntax support
  - Inline and external scripts in document order, with runtime loop and recursion limits and per-script error isolation
  - DOM bindings for element lookup, selectors, creation, attributes, tree changes, `innerHTML`, events, timers, and console output
  - Inline style and `getComputedStyle` bindings
  - Synchronous style and layout updates when scripts read layout values such as `offsetWidth`, `offsetHeight`, and `getBoundingClientRect`
- Rust/C++ boundary
  - Static Rust library linked into the CMake target
  - C++ bindings generated with `cxx`
  - Display command conversion from idiomatic Rust enums to a C++-friendly tagged representation, including filled vector paths for glyph outlines
  - `render_html` entry point that runs parsing, styling, layout, and painting for the shell
  - Stateful `PageState` FFI for live rendering, resizing, scrolling, clicking, keyboard input, script evaluation, DOM dumps, and script diagnostics
  - Viewport state and hooks exposed through the FFI layer

## Building and Testing

Configure and build with CMake, then run the Rust and C++ test suites:

```sh
cmake -S . -B build -G Ninja
cmake --build build
cargo check --workspace --all-targets
cargo test --workspace
ctest --test-dir build --output-on-failure
```

See `CONTRIBUTING.md` for platform-specific setup on Windows, macOS, and Linux, dependency installation, CLI usage, and testing details.

## Project Layout

```text
apricus-engine/
├── Cargo.toml
├── CMakeLists.txt
├── CONTRIBUTING.md
├── SECURITY.md
├── crates/
│   ├── apricus-core/     Core display list and graphics types
│   ├── apricus-css/      CSS parser, selectors, cascade, computed styles, UA defaults, WPT tests
│   ├── apricus-dom/      Arena DOM, nodes, attributes, and traversal
│   ├── apricus-engine/   Resource loading, stylesheet collection, page pipeline, and DOM scripting
│   ├── apricus-ffi/      cxx bridge and viewport state
│   ├── apricus-html/     HTML5 tokenizer and tree builder
│   └── apricus-layout/   Layout tree construction, box model, block and inline layout, margin collapsing, quirks layout
├── cpp/
│   ├── gfx/              Pixel buffers, Cairo renderer, PNG writer
│   └── shell/            SDL2 window and application entry point
└── LICENSE
```

## License

Apricus Engine is licensed under the Mozilla Public License 2.0. See `LICENSE` for the full text.

Vendored third-party test fixtures remain under their original upstream licenses:

- html5lib tokenizer and tree-construction fixtures: `crates/apricus-html/tests/html5lib-tests/LICENSE`
- Web Platform Tests selector and quirks fixtures: `crates/apricus-css/tests/wpt/LICENSE.md`
- Deterministic layout shaping fixtures: `crates/apricus-layout/tests/fixtures/ApricusTest-*.ttf`
