pub mod geometry;
pub mod layout;
pub mod tree;

pub use apricus_css::value::ViewportSize;
pub use geometry::{BoxGeometry, BoxSizing, Edges, Rect};
pub use layout::{
    compute_layout, compute_layout_with_options, layout_document, layout_document_with_viewport,
    layout_with_default_styles, LayoutOptions,
};
pub use tree::{BoxNode, Display, LayoutBox, LayoutBoxIter, LayoutTree};

pub fn build_layout_tree(
    document: &apricus_dom::Document,
    styles: &apricus_css::style::ComputedStyleMap,
    viewport: ViewportSize,
) -> LayoutTree {
    compute_layout(document, styles, viewport)
}
