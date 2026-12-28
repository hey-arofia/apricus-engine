use crate::geometry::{BoxGeometry, BoxSizing, Edges, Rect};
use crate::tree::{build_structure, BoxNode, Display, LayoutBox, LayoutTree};
use apricus_css::computed::ComputedStyle;
use apricus_css::style::{ComputedStyleMap, StyleResolver};
use apricus_css::value::ViewportSize;
use apricus_dom::{Document, QuirksMode};

const EPSILON: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutOptions {
    pub viewport: ViewportSize,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            viewport: ViewportSize::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ContainingBlock {
    width: f64,
    height: Option<f64>,
    quirky_height: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct LayoutMetrics {
    margin_top: f64,
    margin_bottom: f64,
    border_height: f64,
    collapses_through: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum LengthValue {
    Auto,
    None,
    Px(f64),
    Percent(f64),
}

struct FlowResult {
    height: f64,
    effective_top: f64,
    effective_bottom: f64,
    all_through: bool,
}

struct InlineMetrics {
    outer_width: f64,
    outer_height: f64,
}

pub fn compute_layout(
    document: &Document,
    styles: &ComputedStyleMap,
    viewport: ViewportSize,
) -> LayoutTree {
    let mut tree = build_structure(document, styles, viewport);
    layout_tree(&mut tree);
    tree
}

pub fn compute_layout_with_options(
    document: &Document,
    styles: &ComputedStyleMap,
    options: LayoutOptions,
) -> LayoutTree {
    compute_layout(document, styles, options.viewport)
}

pub fn layout_document(document: &Document) -> LayoutTree {
    layout_document_with_viewport(document, ViewportSize::default())
}

pub fn layout_document_with_viewport(document: &Document, viewport: ViewportSize) -> LayoutTree {
    let mut resolver = StyleResolver::new();
    resolver.viewport = viewport;
    resolver.media.width = viewport.width;
    resolver.media.height = viewport.height;
    let styles = resolver.resolve(document);
    compute_layout(document, &styles, viewport)
}

pub fn layout_with_default_styles(document: &Document, viewport: ViewportSize) -> LayoutTree {
    layout_document_with_viewport(document, viewport)
}

fn layout_tree(tree: &mut LayoutTree) {
    let quirks = tree.quirks_mode == QuirksMode::Quirks;
    let viewport = tree.viewport;
    let Some(root) = tree.root.as_mut() else {
        return;
    };
    let cb = ContainingBlock {
        width: viewport.width,
        height: Some(viewport.height),
        quirky_height: Some(viewport.height),
    };
    let metrics = layout_box(root, cb, quirks, true);
    let dx = root.box_node().used_margins.left;
    root.translate(dx, metrics.margin_top);
}

fn layout_box(
    layout: &mut LayoutBox,
    cb: ContainingBlock,
    quirks: bool,
    is_root: bool,
) -> LayoutMetrics {
    let display = layout.display().clone();
    let inline_box = matches!(layout, LayoutBox::InlineNode(_))
        && !matches!(
            display,
            Display::InlineBlock | Display::InlineFlex | Display::InlineGrid
        );
    if inline_box {
        layout_inline_node(layout, cb, quirks);
        let node = layout.box_node();
        return LayoutMetrics {
            margin_top: node.used_margins.top,
            margin_bottom: node.used_margins.bottom,
            border_height: node.geometry.border_box.height,
            collapses_through: false,
        };
    }
    let shrink_to_fit = matches!(
        display,
        Display::InlineBlock | Display::InlineFlex | Display::InlineGrid | Display::InlineTable
    );
    let node = layout.box_node_mut();
    layout_block_node(node, cb, quirks, is_root, shrink_to_fit)
}

fn layout_block_node(
    node: &mut BoxNode,
    cb: ContainingBlock,
    quirks: bool,
    is_root: bool,
    shrink_to_fit: bool,
) -> LayoutMetrics {
    let display = node.display.clone();
    let borders = used_borders(&node.style);
    let paddings = used_paddings(&node.style, cb.width);
    let width_sizing = BoxSizing::parse(&node.style.get_property("box-sizing"));
    let height_sizing = if quirks && display == Display::TableCell {
        BoxSizing::BorderBox
    } else {
        width_sizing
    };
    let (_, own_margin_top) = resolve_margin(&node.style.get_property("margin-top"), cb.width);
    let (_, own_margin_bottom) =
        resolve_margin(&node.style.get_property("margin-bottom"), cb.width);
    let preferred = if shrink_to_fit {
        Some(preferred_width(node, cb.width))
    } else {
        None
    };
    let (content_width, margin_left, margin_right) = compute_horizontal(
        &node.style,
        cb.width,
        &borders,
        &paddings,
        width_sizing,
        shrink_to_fit,
        preferred,
    );
    let content_x = borders.left + paddings.left;
    let content_y = borders.top + paddings.top;
    let vertical_edges = borders.vertical() + paddings.vertical();
    let height_declared = resolve_height_for_style(&node.style, &display, cb, quirks);
    let specified_content_height = height_declared.map(|height| {
        let content = to_content_size(height, vertical_edges, height_sizing);
        clamp_height_content(
            content,
            &node.style,
            &display,
            cb,
            quirks,
            vertical_edges,
            height_sizing,
        )
    });
    let establishes_bfc = establishes_bfc(&node.style, &display);
    let first_block_child = node.children.first().is_some_and(LayoutBox::is_block_level);
    let last_block_child = node.children.last().is_some_and(LayoutBox::is_block_level);
    let can_collapse_top = !is_root
        && borders.top == 0.0
        && paddings.top == 0.0
        && !establishes_bfc
        && first_block_child;
    let height_is_auto = specified_content_height.is_none();
    let can_collapse_bottom = !is_root
        && borders.bottom == 0.0
        && paddings.bottom == 0.0
        && !establishes_bfc
        && height_is_auto
        && last_block_child;
    let child_cb = if let Some(height) = specified_content_height {
        ContainingBlock {
            width: content_width,
            height: Some(height),
            quirky_height: Some(height),
        }
    } else {
        let quirky_height = if allows_quirky_height_pass_through(&node.style, &display) {
            cb.height.or(cb.quirky_height)
        } else {
            None
        };
        ContainingBlock {
            width: content_width,
            height: None,
            quirky_height,
        }
    };
    let has_block_children = node.children.iter().any(LayoutBox::is_block_level);
    let (intrinsic_height, effective_top, effective_bottom, children_through) =
        if has_block_children {
            let flow = layout_block_children(
                &mut node.children,
                child_cb,
                quirks,
                can_collapse_top,
                can_collapse_bottom,
                own_margin_top,
                own_margin_bottom,
                content_x,
                content_y,
            );
            (
                flow.height,
                flow.effective_top,
                flow.effective_bottom,
                flow.all_through,
            )
        } else if !node.children.is_empty() {
            let (height, _) = layout_inline_children(
                &mut node.children,
                content_width,
                content_x,
                content_y,
                child_cb,
                quirks,
            );
            (height, own_margin_top, own_margin_bottom, false)
        } else {
            (0.0, own_margin_top, own_margin_bottom, true)
        };
    let mut content_height = if let Some(height) = specified_content_height {
        height
    } else {
        clamp_height_content(
            intrinsic_height,
            &node.style,
            &display,
            cb,
            quirks,
            vertical_edges,
            height_sizing,
        )
    };
    let mut effective_top = effective_top;
    let mut effective_bottom = effective_bottom;
    let collapses_through = !is_root
        && height_is_auto
        && content_height.abs() <= EPSILON
        && borders.top == 0.0
        && borders.bottom == 0.0
        && paddings.top == 0.0
        && paddings.bottom == 0.0
        && children_through;
    if collapses_through {
        content_height = 0.0;
        let combined = collapse_margins(effective_top, effective_bottom);
        effective_top = combined;
        effective_bottom = combined;
    }
    set_geometry(
        node,
        borders,
        paddings,
        content_width,
        content_height,
        margin_left,
        effective_top,
        margin_right,
        effective_bottom,
    );
    LayoutMetrics {
        margin_top: effective_top,
        margin_bottom: effective_bottom,
        border_height: node.geometry.border_box.height,
        collapses_through,
    }
}

fn layout_block_children(
    children: &mut [LayoutBox],
    child_cb: ContainingBlock,
    quirks: bool,
    can_collapse_top: bool,
    can_collapse_bottom: bool,
    own_margin_top: f64,
    own_margin_bottom: f64,
    content_x: f64,
    content_y: f64,
) -> FlowResult {
    let mut has_real = false;
    let mut position = 0.0;
    let mut pending = 0.0;
    let mut leading = 0.0;
    let mut effective_top = own_margin_top;
    let mut effective_bottom = own_margin_bottom;
    let mut all_through = true;
    for child in children.iter_mut() {
        let metrics = layout_box(child, child_cb, quirks, false);
        let margin_left = child.box_node().used_margins.left;
        let margin_top = metrics.margin_top;
        let margin_bottom = metrics.margin_bottom;
        if metrics.collapses_through {
            if !has_real {
                leading = collapse_margins(leading, margin_top);
                let offset = if can_collapse_top { 0.0 } else { leading };
                child.translate(content_x + margin_left, content_y + offset);
            } else {
                pending = collapse_margins(pending, margin_top);
                let offset = position + pending;
                child.translate(content_x + margin_left, content_y + offset);
            }
            continue;
        }
        all_through = false;
        let offset;
        if !has_real {
            if can_collapse_top {
                effective_top =
                    collapse_margins(own_margin_top, collapse_margins(leading, margin_top));
                offset = 0.0;
            } else {
                offset = collapse_margins(leading, margin_top);
            }
            has_real = true;
            position = offset + metrics.border_height;
            pending = margin_bottom;
        } else {
            let gap = collapse_margins(pending, margin_top);
            offset = position + gap;
            position = offset + metrics.border_height;
            pending = margin_bottom;
        }
        child.translate(content_x + margin_left, content_y + offset);
    }
    let height;
    if has_real {
        if can_collapse_bottom {
            height = position;
            effective_bottom = collapse_margins(own_margin_bottom, pending);
        } else {
            height = (position + pending).max(0.0);
        }
    } else {
        height = 0.0;
        if can_collapse_top {
            effective_top = collapse_margins(own_margin_top, leading);
        }
        if can_collapse_bottom {
            effective_bottom = collapse_margins(own_margin_bottom, leading);
        }
    }
    FlowResult {
        height,
        effective_top,
        effective_bottom,
        all_through,
    }
}

fn layout_inline_children(
    children: &mut [LayoutBox],
    line_width: f64,
    content_x: f64,
    content_y: f64,
    child_cb: ContainingBlock,
    quirks: bool,
) -> (f64, f64) {
    let mut line_x: f64 = 0.0;
    let mut line_y: f64 = 0.0;
    let mut line_height: f64 = 0.0;
    let mut max_line_width: f64 = 0.0;
    for child in children.iter_mut() {
        let metrics = layout_inline_item(child, child_cb, quirks);
        if line_x > EPSILON && line_x + metrics.outer_width > line_width + EPSILON {
            line_y += line_height;
            line_x = 0.0;
            line_height = 0.0;
        }
        let margin_left = child.box_node().used_margins.left;
        let margin_top = child.box_node().used_margins.top;
        child.translate(
            content_x + line_x + margin_left,
            content_y + line_y + margin_top,
        );
        line_x += metrics.outer_width;
        line_height = line_height.max(metrics.outer_height);
        max_line_width = max_line_width.max(line_x);
    }
    (line_y + line_height, max_line_width)
}

fn layout_inline_item(layout: &mut LayoutBox, cb: ContainingBlock, quirks: bool) -> InlineMetrics {
    let display = layout.display().clone();
    let inline_box = matches!(layout, LayoutBox::InlineNode(_))
        && !matches!(
            display,
            Display::InlineBlock | Display::InlineFlex | Display::InlineGrid
        );
    if inline_box {
        return layout_inline_node(layout, cb, quirks);
    }
    let shrink_to_fit = display.is_inline_level();
    let node = layout.box_node_mut();
    layout_block_node(node, cb, quirks, false, shrink_to_fit);
    let geometry = layout.box_node().geometry;
    InlineMetrics {
        outer_width: geometry.margin_box.width.max(0.0),
        outer_height: geometry.margin_box.height.max(0.0),
    }
}

fn layout_inline_node(layout: &mut LayoutBox, cb: ContainingBlock, quirks: bool) -> InlineMetrics {
    let node = layout.box_node_mut();
    layout_inline_box(node, cb, quirks);
    let geometry = node.geometry;
    InlineMetrics {
        outer_width: geometry.margin_box.width.max(0.0),
        outer_height: geometry.margin_box.height.max(0.0),
    }
}

fn layout_inline_box(node: &mut BoxNode, cb: ContainingBlock, quirks: bool) {
    let display = node.display.clone();
    let borders = used_borders(&node.style);
    let paddings = used_paddings(&node.style, cb.width);
    let (margin_left_auto, margin_left_value) =
        resolve_margin(&node.style.get_property("margin-left"), cb.width);
    let (margin_right_auto, margin_right_value) =
        resolve_margin(&node.style.get_property("margin-right"), cb.width);
    let (margin_top_auto, margin_top_value) =
        resolve_margin(&node.style.get_property("margin-top"), cb.width);
    let (margin_bottom_auto, margin_bottom_value) =
        resolve_margin(&node.style.get_property("margin-bottom"), cb.width);
    let margin_left = if margin_left_auto {
        0.0
    } else {
        margin_left_value
    };
    let margin_right = if margin_right_auto {
        0.0
    } else {
        margin_right_value
    };
    let margin_top = if margin_top_auto {
        0.0
    } else {
        margin_top_value
    };
    let margin_bottom = if margin_bottom_auto {
        0.0
    } else {
        margin_bottom_value
    };
    let width_sizing = BoxSizing::parse(&node.style.get_property("box-sizing"));
    let height_sizing = width_sizing;
    let horizontal_edges = borders.horizontal() + paddings.horizontal();
    let vertical_edges = borders.vertical() + paddings.vertical();
    let width_declared = resolve_length(
        parse_length_value(&node.style.get_property("width")),
        Some(cb.width),
    );
    let specified_content_width = width_declared.map(|declared| {
        let content = to_content_size(declared, horizontal_edges, width_sizing);
        clamp_width_content(
            content,
            &node.style,
            cb.width,
            horizontal_edges,
            width_sizing,
        )
    });
    let content_x = borders.left + paddings.left;
    let content_y = borders.top + paddings.top;
    let content_width;
    let content_height;
    if let Some(text) = node.text.clone() {
        let text_width = measure_text(&text, node.style.font_size);
        content_width = if let Some(width) = specified_content_width {
            width
        } else {
            clamp_width_content(
                text_width,
                &node.style,
                cb.width,
                horizontal_edges,
                width_sizing,
            )
        };
        let height_declared = resolve_height_for_style(&node.style, &display, cb, quirks);
        content_height = if let Some(height) = height_declared {
            let content = to_content_size(height, vertical_edges, height_sizing);
            clamp_height_content(
                content,
                &node.style,
                &display,
                cb,
                quirks,
                vertical_edges,
                height_sizing,
            )
        } else {
            clamp_height_content(
                resolve_line_height(&node.style),
                &node.style,
                &display,
                cb,
                quirks,
                vertical_edges,
                height_sizing,
            )
        };
    } else {
        let line_width = specified_content_width.unwrap_or(f64::INFINITY);
        let child_cb = ContainingBlock {
            width: specified_content_width.unwrap_or(cb.width),
            height: cb.height,
            quirky_height: cb.quirky_height,
        };
        let (children_height, max_line_width) = layout_inline_children(
            &mut node.children,
            line_width,
            content_x,
            content_y,
            child_cb,
            quirks,
        );
        content_width = if let Some(width) = specified_content_width {
            width
        } else {
            clamp_width_content(
                max_line_width,
                &node.style,
                cb.width,
                horizontal_edges,
                width_sizing,
            )
        };
        let height_declared = resolve_height_for_style(&node.style, &display, cb, quirks);
        content_height = if let Some(height) = height_declared {
            let content = to_content_size(height, vertical_edges, height_sizing);
            clamp_height_content(
                content,
                &node.style,
                &display,
                cb,
                quirks,
                vertical_edges,
                height_sizing,
            )
        } else {
            clamp_height_content(
                children_height,
                &node.style,
                &display,
                cb,
                quirks,
                vertical_edges,
                height_sizing,
            )
        };
    }
    set_geometry(
        node,
        borders,
        paddings,
        content_width,
        content_height,
        margin_left,
        margin_top,
        margin_right,
        margin_bottom,
    );
}

fn set_geometry(
    node: &mut BoxNode,
    borders: Edges,
    paddings: Edges,
    content_width: f64,
    content_height: f64,
    margin_left: f64,
    margin_top: f64,
    margin_right: f64,
    margin_bottom: f64,
) {
    let padding_box_x = borders.left;
    let padding_box_y = borders.top;
    let padding_box_width = content_width + paddings.left + paddings.right;
    let padding_box_height = content_height + paddings.top + paddings.bottom;
    let border_box_width = padding_box_width + borders.left + borders.right;
    let border_box_height = padding_box_height + borders.top + borders.bottom;
    let content_box = Rect::new(
        padding_box_x + paddings.left,
        padding_box_y + paddings.top,
        content_width,
        content_height,
    );
    let padding_box = Rect::new(
        padding_box_x,
        padding_box_y,
        padding_box_width,
        padding_box_height,
    );
    let border_box = Rect::new(0.0, 0.0, border_box_width, border_box_height);
    let margin_box = Rect::new(
        -margin_left,
        -margin_top,
        border_box_width + margin_left + margin_right,
        border_box_height + margin_top + margin_bottom,
    );
    node.used_margins = Edges::new(margin_top, margin_right, margin_bottom, margin_left);
    node.used_borders = borders;
    node.used_paddings = paddings;
    node.geometry = BoxGeometry {
        content_box,
        padding_box,
        border_box,
        margin_box,
    };
}

fn compute_horizontal(
    style: &ComputedStyle,
    cb_width: f64,
    borders: &Edges,
    paddings: &Edges,
    sizing: BoxSizing,
    shrink_to_fit: bool,
    preferred: Option<f64>,
) -> (f64, f64, f64) {
    let horizontal_edges = borders.horizontal() + paddings.horizontal();
    let (left_auto, left_value) = resolve_margin(&style.get_property("margin-left"), cb_width);
    let (right_auto, right_value) = resolve_margin(&style.get_property("margin-right"), cb_width);
    let width_declared = resolve_length(
        parse_length_value(&style.get_property("width")),
        Some(cb_width),
    );
    if let Some(declared) = width_declared {
        let mut content = to_content_size(declared, horizontal_edges, sizing);
        content = clamp_width_content(content, style, cb_width, horizontal_edges, sizing);
        let mut margin_left = if left_auto { 0.0 } else { left_value };
        let mut margin_right = if right_auto { 0.0 } else { right_value };
        let auto_count = u8::from(left_auto) + u8::from(right_auto);
        let remaining = cb_width - (content + horizontal_edges + margin_left + margin_right);
        if auto_count > 0 && remaining >= 0.0 {
            if auto_count == 2 {
                margin_left = remaining / 2.0;
                margin_right = remaining / 2.0;
            } else if left_auto {
                margin_left = remaining;
            } else {
                margin_right = remaining;
            }
        }
        (content, margin_left, margin_right)
    } else {
        let margin_left = if left_auto { 0.0 } else { left_value };
        let margin_right = if right_auto { 0.0 } else { right_value };
        let available = (cb_width - horizontal_edges - margin_left - margin_right).max(0.0);
        let mut content = if shrink_to_fit {
            preferred.unwrap_or(available).min(available).max(0.0)
        } else {
            available
        };
        content = clamp_width_content(content, style, cb_width, horizontal_edges, sizing);
        (content, margin_left, margin_right)
    }
}

fn clamp_width_content(
    value: f64,
    style: &ComputedStyle,
    cb_width: f64,
    horizontal_edges: f64,
    sizing: BoxSizing,
) -> f64 {
    let mut content = value.max(0.0);
    if let Some(maximum) = resolve_length(
        parse_length_value(&style.get_property("max-width")),
        Some(cb_width),
    ) {
        let limit = to_content_size(maximum, horizontal_edges, sizing);
        content = content.min(limit);
    }
    if let Some(minimum) = resolve_length(
        parse_length_value(&style.get_property("min-width")),
        Some(cb_width),
    ) {
        let limit = to_content_size(minimum, horizontal_edges, sizing);
        content = content.max(limit);
    }
    content.max(0.0)
}

fn clamp_height_content(
    value: f64,
    style: &ComputedStyle,
    display: &Display,
    cb: ContainingBlock,
    quirks: bool,
    vertical_edges: f64,
    sizing: BoxSizing,
) -> f64 {
    let mut content = value.max(0.0);
    if let Some(maximum) = resolve_height_for_property(style, "max-height", display, cb, quirks) {
        let limit = to_content_size(maximum, vertical_edges, sizing);
        content = content.min(limit);
    }
    if let Some(minimum) = resolve_height_for_property(style, "min-height", display, cb, quirks) {
        let limit = to_content_size(minimum, vertical_edges, sizing);
        content = content.max(limit);
    }
    content.max(0.0)
}

fn resolve_height_for_style(
    style: &ComputedStyle,
    display: &Display,
    cb: ContainingBlock,
    quirks: bool,
) -> Option<f64> {
    resolve_height_for_property(style, "height", display, cb, quirks)
}

fn resolve_height_for_property(
    style: &ComputedStyle,
    property: &str,
    display: &Display,
    cb: ContainingBlock,
    quirks: bool,
) -> Option<f64> {
    let value = parse_length_value(&style.get_property(property));
    match value {
        LengthValue::Auto | LengthValue::None => None,
        LengthValue::Px(px) => Some(px),
        LengthValue::Percent(percent) => {
            if let Some(base) = cb.height {
                Some(base * percent / 100.0)
            } else if quirks && quirky_percentage_height_eligible(style, display) {
                cb.quirky_height.map(|base| base * percent / 100.0)
            } else {
                None
            }
        }
    }
}

fn quirky_percentage_height_eligible(style: &ComputedStyle, display: &Display) -> bool {
    matches!(
        style.position.trim().to_ascii_lowercase().as_str(),
        "static" | "relative" | "sticky"
    ) && !matches!(
        display,
        Display::TableRow
            | Display::TableRowGroup
            | Display::TableHeaderGroup
            | Display::TableFooterGroup
            | Display::TableCell
            | Display::TableCaption
    )
}

fn allows_quirky_height_pass_through(style: &ComputedStyle, display: &Display) -> bool {
    let position = style.position.trim().to_ascii_lowercase();
    if matches!(position.as_str(), "absolute" | "fixed") {
        return false;
    }
    matches!(
        display,
        Display::Block | Display::InlineBlock | Display::ListItem | Display::FlowRoot
    )
}

fn to_content_size(declared: f64, edges: f64, sizing: BoxSizing) -> f64 {
    match sizing {
        BoxSizing::ContentBox => declared.max(0.0),
        BoxSizing::BorderBox => (declared - edges).max(0.0),
    }
}

fn used_borders(style: &ComputedStyle) -> Edges {
    Edges::new(
        used_border_side(style, "top"),
        used_border_side(style, "right"),
        used_border_side(style, "bottom"),
        used_border_side(style, "left"),
    )
}

fn used_border_side(style: &ComputedStyle, side: &str) -> f64 {
    let style_value = style.get_property(&format!("border-{side}-style"));
    let trimmed = style_value.trim();
    if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("hidden") {
        return 0.0;
    }
    parse_px(&style.get_property(&format!("border-{side}-width")))
        .unwrap_or(0.0)
        .max(0.0)
}

fn used_paddings(style: &ComputedStyle, cb_width: f64) -> Edges {
    Edges::new(
        resolve_spacing(&style.get_property("padding-top"), cb_width),
        resolve_spacing(&style.get_property("padding-right"), cb_width),
        resolve_spacing(&style.get_property("padding-bottom"), cb_width),
        resolve_spacing(&style.get_property("padding-left"), cb_width),
    )
}

fn resolve_spacing(value: &str, cb_width: f64) -> f64 {
    resolve_length(parse_length_value(value), Some(cb_width))
        .unwrap_or(0.0)
        .max(0.0)
}

fn resolve_margin(value: &str, cb_width: f64) -> (bool, f64) {
    match parse_length_value(value) {
        LengthValue::Auto => (true, 0.0),
        LengthValue::None => (false, 0.0),
        LengthValue::Px(px) => (false, px),
        LengthValue::Percent(percent) => (false, cb_width * percent / 100.0),
    }
}

fn resolve_length(value: LengthValue, base: Option<f64>) -> Option<f64> {
    match value {
        LengthValue::Px(px) => Some(px),
        LengthValue::Percent(percent) => base.map(|base| base * percent / 100.0),
        LengthValue::Auto | LengthValue::None => None,
    }
}

fn parse_length_value(value: &str) -> LengthValue {
    let trimmed = value.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "auto" {
        return LengthValue::Auto;
    }
    if trimmed == "none" {
        return LengthValue::None;
    }
    if let Some(number) = trimmed.strip_suffix('%') {
        if let Ok(percent) = number.trim().parse::<f64>() {
            return LengthValue::Percent(percent);
        }
    }
    if let Some(number) = trimmed.strip_suffix("px") {
        if let Ok(px) = number.trim().parse::<f64>() {
            return LengthValue::Px(px);
        }
    }
    if let Ok(px) = trimmed.parse::<f64>() {
        return LengthValue::Px(px);
    }
    LengthValue::Auto
}

fn parse_px(value: &str) -> Option<f64> {
    match parse_length_value(value) {
        LengthValue::Px(px) => Some(px),
        _ => None,
    }
}

fn collapse_margins(first: f64, second: f64) -> f64 {
    let positive = first.max(0.0).max(second.max(0.0));
    let negative = first.min(0.0).min(second.min(0.0));
    positive + negative
}

fn establishes_bfc(style: &ComputedStyle, display: &Display) -> bool {
    if matches!(
        display,
        Display::FlowRoot
            | Display::InlineBlock
            | Display::Table
            | Display::InlineTable
            | Display::TableCell
            | Display::TableCaption
            | Display::Flex
            | Display::InlineFlex
            | Display::Grid
            | Display::InlineGrid
    ) {
        return true;
    }
    let position = style.position.trim().to_ascii_lowercase();
    if matches!(position.as_str(), "absolute" | "fixed") {
        return true;
    }
    let float_value = style.get_property("float");
    if !float_value.trim().eq_ignore_ascii_case("none") && !float_value.trim().is_empty() {
        return true;
    }
    let overflow = style.get_property("overflow");
    let overflow_x = style.get_property("overflow-x");
    let overflow_y = style.get_property("overflow-y");
    [overflow, overflow_x, overflow_y].iter().any(|value| {
        let value = value.trim().to_ascii_lowercase();
        !value.is_empty() && value != "visible"
    })
}

fn resolve_line_height(style: &ComputedStyle) -> f64 {
    let value = style.get_property("line-height");
    let trimmed = value.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "normal" {
        return style.font_size * 1.2;
    }
    if let Some(number) = trimmed.strip_suffix('%') {
        if let Ok(percent) = number.trim().parse::<f64>() {
            return (style.font_size * percent / 100.0).max(0.0);
        }
    }
    if let Some(number) = trimmed.strip_suffix("px") {
        if let Ok(px) = number.trim().parse::<f64>() {
            return px.max(0.0);
        }
    }
    if let Ok(multiplier) = trimmed.parse::<f64>() {
        return (style.font_size * multiplier).max(0.0);
    }
    style.font_size * 1.2
}

fn measure_text(text: &str, font_size: f64) -> f64 {
    let mut width = 0.0;
    for character in text.chars() {
        if character.is_whitespace() {
            width += font_size * 0.33;
        } else if character.is_ascii() {
            width += font_size * 0.6;
        } else {
            width += font_size;
        }
    }
    width
}

fn preferred_width(node: &BoxNode, cb_width: f64) -> f64 {
    let style = &node.style;
    let borders = used_borders(style);
    let paddings = used_paddings(style, cb_width);
    let horizontal_edges = borders.horizontal() + paddings.horizontal();
    let sizing = BoxSizing::parse(&style.get_property("box-sizing"));
    let declared = resolve_length(
        parse_length_value(&style.get_property("width")),
        Some(cb_width),
    );
    if let Some(width) = declared {
        return to_content_size(width, horizontal_edges, sizing) + horizontal_edges;
    }
    let content_width = if let Some(text) = &node.text {
        measure_text(text, style.font_size)
    } else if node.children.is_empty() {
        0.0
    } else if node.children.iter().all(LayoutBox::is_inline_level) {
        node.children
            .iter()
            .map(|child| preferred_outer_width(child, cb_width))
            .sum()
    } else {
        node.children
            .iter()
            .map(|child| preferred_outer_width(child, cb_width))
            .fold(0.0, f64::max)
    };
    content_width + horizontal_edges
}

fn preferred_outer_width(layout: &LayoutBox, cb_width: f64) -> f64 {
    let node = layout.box_node();
    let (_, margin_left) = resolve_margin(&node.style.get_property("margin-left"), cb_width);
    let (_, margin_right) = resolve_margin(&node.style.get_property("margin-right"), cb_width);
    preferred_width(node, cb_width) + margin_left + margin_right
}
