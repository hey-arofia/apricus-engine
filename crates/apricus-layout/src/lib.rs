pub mod font;
pub mod geometry;
mod inline;
pub mod layout;
pub mod paint;
pub mod tree;

pub use apricus_css::value::ViewportSize;
pub use font::{
    FontDatabase, FontFace, FontMetrics, FontRequest, FontStyle, ShapedGlyph, ShapedRun,
};
pub use geometry::{BoxGeometry, BoxSizing, Edges, Rect};
pub use layout::{
    compute_layout, compute_layout_with_fonts, compute_layout_with_options,
    compute_layout_with_resources, layout_document, layout_document_with_fonts,
    layout_document_with_viewport, layout_with_default_styles, system_fonts, LayoutOptions,
};
pub use paint::{paint_tree, paint_tree_with_scroll};
pub use tree::{
    BoxNode, Display, ImageNode, InlineFragment, LayoutBox, LayoutBoxIter, LayoutTree,
    TextFragment,
};

pub fn build_layout_tree(
    document: &apricus_dom::Document,
    styles: &apricus_css::style::ComputedStyleMap,
    viewport: ViewportSize,
) -> LayoutTree {
    compute_layout(document, styles, viewport)
}
