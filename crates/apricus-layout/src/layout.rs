use crate::font::FontDatabase;
use crate::geometry::{BoxGeometry, BoxSizing, Edges, Rect};
use crate::inline::layout_inline_context;
use crate::tree::{build_structure, BoxNode, Display, LayoutBox, LayoutTree};
use apricus_core::ImageMap;
use apricus_css::computed::ComputedStyle;
use apricus_css::style::{ComputedStyleMap, StyleResolver};
use apricus_css::value::ViewportSize;
use apricus_dom::{Document, QuirksMode};
use std::sync::OnceLock;

const EPSILON: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LayoutFlags {
    pub quirks: bool,
    pub line_height_quirk: bool,
}

impl LayoutFlags {
    pub fn from_mode(mode: QuirksMode) -> Self {
        Self {
            quirks: mode == QuirksMode::Quirks,
            line_height_quirk: matches!(mode, QuirksMode::Quirks | QuirksMode::LimitedQuirks),
        }
    }
}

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
pub(crate) struct ContainingBlock {
    pub width: f64,
    pub height: Option<f64>,
    pub quirky_height: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct LayoutMetrics {
    margin_top: f64,
    margin_bottom: f64,
    border_height: f64,
    collapses_through: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LengthValue {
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

pub(crate) struct InlineMetrics;

pub fn system_fonts() -> &'static FontDatabase {
    static FONTS: OnceLock<FontDatabase> = OnceLock::new();
    FONTS.get_or_init(FontDatabase::system)
}

fn default_fonts() -> &'static FontDatabase {
    system_fonts()
}

pub fn compute_layout(
    document: &Document,
    styles: &ComputedStyleMap,
    viewport: ViewportSize,
) -> LayoutTree {
    compute_layout_with_fonts(document, styles, viewport, default_fonts())
}

pub fn compute_layout_with_fonts(
    document: &Document,
    styles: &ComputedStyleMap,
    viewport: ViewportSize,
    fonts: &FontDatabase,
) -> LayoutTree {
    compute_layout_with_resources(document, styles, viewport, fonts, &ImageMap::new())
}

pub fn compute_layout_with_resources(
    document: &Document,
    styles: &ComputedStyleMap,
    viewport: ViewportSize,
    fonts: &FontDatabase,
    images: &ImageMap,
) -> LayoutTree {
    let mut tree = build_structure(document, styles, viewport, images);
    layout_tree(&mut tree, fonts);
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
    layout_document_with_fonts(document, viewport, default_fonts())
}

pub fn layout_document_with_fonts(
    document: &Document,
    viewport: ViewportSize,
    fonts: &FontDatabase,
) -> LayoutTree {
    let mut resolver = StyleResolver::new();
    resolver.viewport = viewport;
    resolver.media.width = viewport.width;
    resolver.media.height = viewport.height;
    let styles = resolver.resolve(document);
    compute_layout_with_fonts(document, &styles, viewport, fonts)
}

pub fn layout_with_default_styles(document: &Document, viewport: ViewportSize) -> LayoutTree {
    layout_document_with_viewport(document, viewport)
}

fn layout_tree(tree: &mut LayoutTree, fonts: &FontDatabase) {
    let flags = LayoutFlags::from_mode(tree.quirks_mode);
    let viewport = tree.viewport;
    let Some(root) = tree.root.as_mut() else {
        return;
    };
    let cb = ContainingBlock {
        width: viewport.width,
        height: Some(viewport.height),
        quirky_height: Some(viewport.height),
    };
    let metrics = layout_box(root, cb, flags, true, fonts);
    let dx = root.box_node().used_margins.left;
    root.translate(dx, metrics.margin_top);
    let viewport_rect = Rect::new(0.0, 0.0, viewport.width, viewport.height);
    place_out_of_flow(root, viewport_rect, viewport, flags, fonts);
}

fn place_out_of_flow(
    layout: &mut LayoutBox,
    inherited_cb: Rect,
    viewport: ViewportSize,
    flags: LayoutFlags,
    fonts: &FontDatabase,
) {
    let viewport_rect = Rect::new(0.0, 0.0, viewport.width, viewport.height);
    let position = layout
        .box_node()
        .style
        .position
        .trim()
        .to_ascii_lowercase();
    let padding_box = layout.box_node().geometry.padding_box;
    let content_box = layout.box_node().geometry.content_box;
    let child_cb = if position == "static" {
        inherited_cb
    } else {
        padding_box
    };
    let mut children = std::mem::take(layout.children_mut());
    for child in children.iter_mut() {
        let child_position = child
            .box_node()
            .style
            .position
            .trim()
            .to_ascii_lowercase();
        if matches!(child_position.as_str(), "absolute" | "fixed") {
            let containing = if child_position == "fixed" {
                viewport_rect
            } else {
                child_cb
            };
            prepare_absolute_size(child, &containing);
            let cb = ContainingBlock {
                width: containing.width,
                height: Some(containing.height),
                quirky_height: Some(containing.height),
            };
            let node = child.box_node_mut();
            layout_block_node(node, cb, flags, false, true, fonts);
            let style = child.box_node().style.clone();
            let geometry = child.box_node().geometry.border_box;
            let left = resolve_offset(&style, "left", containing.width);
            let right = resolve_offset(&style, "right", containing.width);
            let top = resolve_offset(&style, "top", containing.height);
            let bottom = resolve_offset(&style, "bottom", containing.height);
            let x = if let Some(left) = left {
                containing.x + left
            } else if let Some(right) = right {
                containing.right() - geometry.width - right
            } else {
                containing.x
            };
            let y = if let Some(top) = top {
                containing.y + top
            } else if let Some(bottom) = bottom {
                containing.bottom() - geometry.height - bottom
            } else {
                containing.y
            };
            child.translate(x, y);
            place_out_of_flow(child, containing, viewport, flags, fonts);
        } else {
            if child_position == "relative" {
                let style = &child.box_node().style;
                let dx = resolve_offset(style, "left", content_box.width)
                    .or_else(|| resolve_offset(style, "right", content_box.width).map(|v| -v))
                    .unwrap_or(0.0);
                let dy = resolve_offset(style, "top", content_box.height)
                    .or_else(|| resolve_offset(style, "bottom", content_box.height).map(|v| -v))
                    .unwrap_or(0.0);
                child.translate(dx, dy);
            }
            place_out_of_flow(child, child_cb, viewport, flags, fonts);
        }
    }
    *layout.children_mut() = children;
}

fn prepare_absolute_size(layout: &mut LayoutBox, containing: &Rect) {
    let style = &mut layout.box_node_mut().style;
    let left = resolve_offset(style, "left", containing.width);
    let right = resolve_offset(style, "right", containing.width);
    let top = resolve_offset(style, "top", containing.height);
    let bottom = resolve_offset(style, "bottom", containing.height);
    if matches!(parse_length_value(&style.get_property("width")), LengthValue::Auto) {
        if let (Some(left), Some(right)) = (left, right) {
            let width = (containing.width - left - right).max(0.0);
            style.values.insert("width".to_owned(), format!("{width}px"));
        }
    }
    if matches!(parse_length_value(&style.get_property("height")), LengthValue::Auto) {
        if let (Some(top), Some(bottom)) = (top, bottom) {
            let height = (containing.height - top - bottom).max(0.0);
            style.values.insert("height".to_owned(), format!("{height}px"));
        }
    }
}

fn resolve_offset(style: &ComputedStyle, property: &str, base: f64) -> Option<f64> {
    resolve_length(parse_length_value(&style.get_property(property)), Some(base))
}

fn layout_box(
    layout: &mut LayoutBox,
    cb: ContainingBlock,
    flags: LayoutFlags,
    is_root: bool,
    fonts: &FontDatabase,
) -> LayoutMetrics {
    let display = layout.display().clone();
    let inline_box = matches!(layout, LayoutBox::InlineNode(_))
        && !matches!(
            display,
            Display::InlineBlock | Display::InlineFlex | Display::InlineGrid
        );
    if inline_box {
        layout_inline_node(layout, cb, flags, fonts);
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
    layout_block_node(node, cb, flags, is_root, shrink_to_fit, fonts)
}

fn layout_block_node(
    node: &mut BoxNode,
    cb: ContainingBlock,
    flags: LayoutFlags,
    is_root: bool,
    shrink_to_fit: bool,
    fonts: &FontDatabase,
) -> LayoutMetrics {
    let quirks = flags.quirks;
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
        Some(preferred_width(node, cb.width, fonts))
    } else {
        None
    };
    let intrinsic_width = node.intrinsic_size.and_then(|(width, _)| width);
    let (content_width, margin_left, margin_right) = compute_horizontal(
        &node.style,
        cb.width,
        &borders,
        &paddings,
        width_sizing,
        shrink_to_fit,
        preferred,
        intrinsic_width,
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
    let is_flex = matches!(display, Display::Flex | Display::InlineFlex);
    let is_table_row = display == Display::TableRow;
    let (intrinsic_height, effective_top, effective_bottom, children_through) =
        if is_table_row {
            let height = layout_table_row_children(
                &mut node.children,
                content_width,
                content_x,
                content_y,
                child_cb,
                flags,
                fonts,
            );
            node.baseline = None;
            (height, own_margin_top, own_margin_bottom, false)
        } else if is_flex {
            let root_style = node.style.clone();
            let result = layout_flex_children(
                &mut node.children,
                content_width,
                specified_content_height,
                content_x,
                content_y,
                &root_style,
                child_cb,
                flags,
                fonts,
            );
            node.baseline = None;
            (result.height, own_margin_top, own_margin_bottom, false)
        } else if has_block_children {
            let flow = layout_block_children(
                &mut node.children,
                child_cb,
                flags,
                can_collapse_top,
                can_collapse_bottom,
                own_margin_top,
                own_margin_bottom,
                content_x,
                content_y,
                fonts,
            );
            (
                flow.height,
                flow.effective_top,
                flow.effective_bottom,
                flow.all_through,
            )
        } else if !node.children.is_empty() {
            let root_style = node.style.clone();
            let result = layout_inline_context(
                &mut node.children,
                content_width,
                content_x,
                content_y,
                child_cb,
                flags,
                fonts,
                &root_style,
            );
            node.baseline = result.last_baseline.map(|baseline| content_y + baseline);
            (result.height, own_margin_top, own_margin_bottom, false)
        } else {
            node.baseline = None;
            (0.0, own_margin_top, own_margin_bottom, true)
        };
    let auto_height = node
        .intrinsic_size
        .and_then(|(_, height)| height)
        .filter(|height| *height > 0.0)
        .unwrap_or(intrinsic_height);
    let mut content_height = if let Some(height) = specified_content_height {
        height
    } else {
        clamp_height_content(
            auto_height,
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

fn parse_gap(value: &str, base: f64) -> f64 {
    match parse_length_value(value) {
        LengthValue::Px(px) => px.max(0.0),
        LengthValue::Percent(percent) => (base * percent / 100.0).max(0.0),
        _ => 0.0,
    }
}

fn layout_flex_children(
    children: &mut [LayoutBox],
    content_width: f64,
    specified_height: Option<f64>,
    content_x: f64,
    content_y: f64,
    style: &ComputedStyle,
    cb: ContainingBlock,
    flags: LayoutFlags,
    fonts: &FontDatabase,
) -> FlowResult {
    if children.is_empty() {
        return FlowResult {
            height: 0.0,
            effective_top: 0.0,
            effective_bottom: 0.0,
            all_through: true,
        };
    }
    let direction = style.get_property("flex-direction").trim().to_ascii_lowercase();
    let is_column = direction == "column" || direction == "column-reverse";
    let reverse = direction.ends_with("reverse");
    let justify = style.get_property("justify-content").trim().to_ascii_lowercase();
    let align = style.get_property("align-items").trim().to_ascii_lowercase();
    let column_gap = parse_gap(&style.get_property("column-gap"), content_width);
    let row_gap = parse_gap(&style.get_property("row-gap"), content_width);

    for child in children.iter_mut() {
        let position = child
            .box_node()
            .style
            .position
            .trim()
            .to_ascii_lowercase();
        if matches!(position.as_str(), "absolute" | "fixed") {
            continue;
        }
        let stretch_column = is_column
            && !matches!(align.as_str(), "center" | "flex-end" | "end" | "flex-start" | "start");
        let item_cb = if is_column {
            ContainingBlock {
                width: content_width,
                height: specified_height,
                quirky_height: specified_height,
            }
        } else {
            cb
        };
        let node = child.box_node_mut();
        layout_block_node(node, item_cb, flags, false, !stretch_column || !is_column, fonts);
    }

    struct FlexItem {
        main: f64,
        cross: f64,
        start_margin: f64,
        cross_margin_start: f64,
    }
    let items: Vec<FlexItem> = children
        .iter()
        .filter(|child| {
            let position = child
                .box_node()
                .style
                .position
                .trim()
                .to_ascii_lowercase();
            !matches!(position.as_str(), "absolute" | "fixed")
        })
        .map(|child| {
            let node = child.box_node();
            let geometry = node.geometry.border_box;
            let margins = node.used_margins;
            if is_column {
                FlexItem {
                    main: geometry.height + margins.top + margins.bottom,
                    cross: geometry.width + margins.left + margins.right,
                    start_margin: margins.top,
                    cross_margin_start: margins.left,
                }
            } else {
                FlexItem {
                    main: geometry.width + margins.left + margins.right,
                    cross: geometry.height + margins.top + margins.bottom,
                    start_margin: margins.left,
                    cross_margin_start: margins.top,
                }
            }
        })
        .collect();
    let item_count = items.len();
    let gap = if is_column { row_gap } else { column_gap };
    let total_main: f64 = items.iter().map(|item| item.main).sum::<f64>()
        + gap * (item_count.saturating_sub(1)) as f64;
    let main_available = if is_column {
        specified_height.unwrap_or(total_main)
    } else {
        content_width
    };
    let free = (main_available - total_main).max(0.0);
    let (start_offset, extra_gap) = match justify.as_str() {
        "center" => (free / 2.0, 0.0),
        "flex-end" | "end" | "right" => (free, 0.0),
        "space-between" if item_count > 1 => (0.0, free / (item_count - 1) as f64),
        "space-around" if item_count > 0 => {
            let share = free / item_count as f64;
            (share / 2.0, share)
        }
        "space-evenly" if item_count > 0 => {
            let share = free / (item_count + 1) as f64;
            (share, share)
        }
        _ => (0.0, 0.0),
    };
    let max_cross = items.iter().map(|item| item.cross).fold(0.0, f64::max);
    let cross_available = if is_column {
        content_width
    } else {
        specified_height.unwrap_or(max_cross)
    };
    let mut cursor = start_offset;
    if !reverse {
        let mut item_iter = items.iter();
        for child in children.iter_mut() {
            let position = child
                .box_node()
                .style
                .position
                .trim()
                .to_ascii_lowercase();
            if matches!(position.as_str(), "absolute" | "fixed") {
                continue;
            }
            let item = item_iter.next().unwrap();
            let cross_offset = match align.as_str() {
                "center" => ((cross_available - item.cross) / 2.0).max(0.0),
                "flex-end" | "end" => (cross_available - item.cross).max(0.0),
                _ => 0.0,
            };
            let (dx, dy) = if is_column {
                (
                    content_x + cross_offset + item.cross_margin_start,
                    content_y + cursor + item.start_margin,
                )
            } else {
                (
                    content_x + cursor + item.start_margin,
                    content_y + cross_offset + item.cross_margin_start,
                )
            };
            child.translate(dx, dy);
            cursor += item.main + gap + extra_gap;
        }
    } else {
        let mut cursor_end = main_available - start_offset;
        let mut item_iter = items.iter().rev();
        for child in children.iter_mut().rev() {
            let position = child
                .box_node()
                .style
                .position
                .trim()
                .to_ascii_lowercase();
            if matches!(position.as_str(), "absolute" | "fixed") {
                continue;
            }
            let item = item_iter.next().unwrap();
            let cross_offset = match align.as_str() {
                "center" => ((cross_available - item.cross) / 2.0).max(0.0),
                "flex-end" | "end" => (cross_available - item.cross).max(0.0),
                _ => 0.0,
            };
            cursor_end -= item.main;
            let (dx, dy) = if is_column {
                (
                    content_x + cross_offset + item.cross_margin_start,
                    content_y + cursor_end + item.start_margin,
                )
            } else {
                (
                    content_x + cursor_end + item.start_margin,
                    content_y + cross_offset + item.cross_margin_start,
                )
            };
            child.translate(dx, dy);
            cursor_end -= gap + extra_gap;
        }
    }
    let height = if is_column {
        total_main
    } else {
        max_cross
    };
    FlowResult {
        height: height.max(0.0),
        effective_top: 0.0,
        effective_bottom: 0.0,
        all_through: false,
    }
}

fn layout_table_row_children(
    children: &mut [LayoutBox],
    content_width: f64,
    content_x: f64,
    content_y: f64,
    cb: ContainingBlock,
    flags: LayoutFlags,
    fonts: &FontDatabase,
) -> f64 {
    if children.is_empty() {
        return 0.0;
    }
    struct CellPlan {
        preferred: f64,
        declared: Option<f64>,
        margins: f64,
        margin_left: f64,
        margin_top: f64,
        margin_bottom: f64,
        edges_horizontal: f64,
        edges_vertical: f64,
        border_box: bool,
        height_border_box: bool,
    }
    let in_flow: Vec<usize> = children
        .iter()
        .enumerate()
        .filter_map(|(index, child)| {
            let position = child
                .box_node()
                .style
                .position
                .trim()
                .to_ascii_lowercase();
            (!matches!(position.as_str(), "absolute" | "fixed")).then_some(index)
        })
        .collect();
    let plans: Vec<CellPlan> = in_flow
        .iter()
        .map(|&index| {
            let child = &children[index];
            let node = child.box_node();
            let borders = used_borders(&node.style);
            let paddings = used_paddings(&node.style, content_width);
            let edges_horizontal = borders.horizontal() + paddings.horizontal();
            let edges_vertical = borders.vertical() + paddings.vertical();
            let border_box = matches!(
                BoxSizing::parse(&node.style.get_property("box-sizing")),
                BoxSizing::BorderBox
            );
            let height_border_box = flags.quirks
                && node.display == Display::TableCell
                || border_box;
            let declared = resolve_length(
                parse_length_value(&node.style.get_property("width")),
                Some(content_width),
            )
            .map(|width| {
                if border_box {
                    width.max(edges_horizontal)
                } else {
                    width.max(0.0) + edges_horizontal
                }
            });
            let preferred = preferred_width(node, content_width, fonts);
            let (_, margin_left) =
                resolve_margin(&node.style.get_property("margin-left"), content_width);
            let (_, margin_right) =
                resolve_margin(&node.style.get_property("margin-right"), content_width);
            let (_, margin_top) =
                resolve_margin(&node.style.get_property("margin-top"), content_width);
            let (_, margin_bottom) =
                resolve_margin(&node.style.get_property("margin-bottom"), content_width);
            CellPlan {
                preferred,
                declared,
                margins: (margin_left + margin_right).max(0.0),
                margin_left,
                margin_top,
                margin_bottom,
                edges_horizontal,
                edges_vertical,
                border_box,
                height_border_box,
            }
        })
        .collect();
    let fixed: f64 = plans
        .iter()
        .filter_map(|plan| plan.declared.map(|width| width + plan.margins))
        .sum();

    let auto_available = (content_width - fixed).max(0.0);
    let preferred_total: f64 = plans
        .iter()
        .filter(|plan| plan.declared.is_none())
        .map(|plan| plan.preferred + plan.margins)
        .sum();
    let mut widths: Vec<f64> = plans
        .iter()
        .map(|plan| plan.declared.map_or(0.0, |width| width + plan.margins))
        .collect();
    let mut auto_indices: Vec<usize> = plans
        .iter()
        .enumerate()
        .filter_map(|(index, plan)| plan.declared.is_none().then_some(index))
        .collect();
    if preferred_total > auto_available {
        for &index in &auto_indices {
            widths[index] = plans[index].preferred + plans[index].margins;
        }
    } else {
        let mut available = auto_available;
        while !auto_indices.is_empty() {
            let share = available / auto_indices.len() as f64;
            let oversized = auto_indices
                .iter()
                .copied()
                .find(|&index| plans[index].preferred + plans[index].margins > share);
            let Some(index) = oversized else {
                for index in auto_indices {
                    widths[index] = share;
                }
                break;
            };
            widths[index] = plans[index].preferred + plans[index].margins;
            available -= widths[index];
            auto_indices.retain(|candidate| *candidate != index);
        }
    }
    for (index, (plan, width)) in plans.iter().zip(widths.iter()).enumerate() {
        let child = &mut children[in_flow[index]];
        let border_box_width = (width - plan.margins).max(0.0);
        let css_width = if plan.border_box {
            border_box_width
        } else {
            (border_box_width - plan.edges_horizontal).max(0.0)
        };
        let style = &mut child.box_node_mut().style;
        style
            .values
            .insert("width".to_owned(), format!("{css_width:.2}px"));
        layout_block_node(child.box_node_mut(), cb, flags, false, false, fonts);
    }
    let row_height = in_flow
        .iter()
        .enumerate()
        .map(|(index, &child_index)| {
            let child = &children[child_index];
            let node = child.box_node();
            node.geometry.border_box.height
                + plans[index].margin_top
                + plans[index].margin_bottom
        })
        .fold(0.0, f64::max);
    for (index, &child_index) in in_flow.iter().enumerate() {
        let child = &mut children[child_index];
        let plan = &plans[index];
        let auto_height = matches!(
            parse_length_value(&child.box_node().style.get_property("height")),
            LengthValue::Auto
        );
        if auto_height {
            let target = (row_height - plan.margin_top - plan.margin_bottom).max(0.0);
            let css_height = if plan.height_border_box {
                target
            } else {
                (target - plan.edges_vertical).max(0.0)
            };
            child
                .box_node_mut()
                .style
                .values
                .insert("height".to_owned(), format!("{css_height:.2}px"));
            layout_block_node(child.box_node_mut(), cb, flags, false, false, fonts);
        }
    }
    let mut cursor = 0.0;
    for (index, &child_index) in in_flow.iter().enumerate() {
        let child = &mut children[child_index];
        let plan = &plans[index];
        let used_width = child.box_node().geometry.border_box.width + plan.margins;
        child.translate(
            content_x + cursor + plan.margin_left,
            content_y + plan.margin_top,
        );
        cursor += widths[index].max(used_width);
    }
    row_height
}

fn layout_block_children(
    children: &mut [LayoutBox],
    child_cb: ContainingBlock,
    flags: LayoutFlags,
    can_collapse_top: bool,
    can_collapse_bottom: bool,
    own_margin_top: f64,
    own_margin_bottom: f64,
    content_x: f64,
    content_y: f64,
    fonts: &FontDatabase,
) -> FlowResult {
    let mut has_real = false;
    let mut position = 0.0;
    let mut pending = 0.0;
    let mut leading = 0.0;
    let mut effective_top = own_margin_top;
    let mut effective_bottom = own_margin_bottom;
    let mut all_through = true;
    for child in children.iter_mut() {
        let position_value = child
            .box_node()
            .style
            .position
            .trim()
            .to_ascii_lowercase();
        if matches!(position_value.as_str(), "absolute" | "fixed") {
            continue;
        }
        let metrics = layout_box(child, child_cb, flags, false, fonts);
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

pub(crate) fn layout_inline_item(
    layout: &mut LayoutBox,
    cb: ContainingBlock,
    flags: LayoutFlags,
    fonts: &FontDatabase,
) -> InlineMetrics {
    let display = layout.display().clone();
    let inline_box = matches!(layout, LayoutBox::InlineNode(_))
        && !matches!(
            display,
            Display::InlineBlock | Display::InlineFlex | Display::InlineGrid
        );
    if inline_box {
        return layout_inline_node(layout, cb, flags, fonts);
    }
    let shrink_to_fit = display.is_inline_level();
    let node = layout.box_node_mut();
    layout_block_node(node, cb, flags, false, shrink_to_fit, fonts);
    InlineMetrics
}

pub(crate) fn layout_atomic_inline(
    layout: &mut LayoutBox,
    cb: ContainingBlock,
    flags: LayoutFlags,
    fonts: &FontDatabase,
) -> InlineMetrics {
    layout_inline_item(layout, cb, flags, fonts)
}

fn layout_inline_node(
    layout: &mut LayoutBox,
    cb: ContainingBlock,
    flags: LayoutFlags,
    fonts: &FontDatabase,
) -> InlineMetrics {
    let node = layout.box_node_mut();
    layout_inline_box(node, cb, flags, fonts);
    InlineMetrics
}

fn layout_inline_box(
    node: &mut BoxNode,
    cb: ContainingBlock,
    flags: LayoutFlags,
    fonts: &FontDatabase,
) {
    let quirks = flags.quirks;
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
    let mut last_baseline = None;
    if let Some(text) = node.text.clone() {
        let text_width = measure_text(&text, &node.style, fonts);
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
        let line_width = specified_content_width.unwrap_or(cb.width);
        let child_cb = ContainingBlock {
            width: specified_content_width.unwrap_or(cb.width),
            height: cb.height,
            quirky_height: cb.quirky_height,
        };
        let root_style = node.style.clone();
        let result = layout_inline_context(
            &mut node.children,
            line_width,
            content_x,
            content_y,
            child_cb,
            flags,
            fonts,
            &root_style,
        );
        last_baseline = result.last_baseline;
        content_width = if let Some(width) = specified_content_width {
            width
        } else {
            clamp_width_content(
                result.max_line_width,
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
                result.height,
                &node.style,
                &display,
                cb,
                quirks,
                vertical_edges,
                height_sizing,
            )
        };
    }
    node.baseline = last_baseline.map(|baseline| content_y + baseline);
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
    intrinsic_width: Option<f64>,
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
        let mut content = if let Some(intrinsic_width) = intrinsic_width {
            intrinsic_width.max(0.0)
        } else if shrink_to_fit {
            let preferred_content = preferred
                .map(|preferred| (preferred - horizontal_edges).max(0.0))
                .unwrap_or(available);
            preferred_content.min(available).max(0.0)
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

pub(crate) fn used_borders(style: &ComputedStyle) -> Edges {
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

pub(crate) fn used_paddings(style: &ComputedStyle, cb_width: f64) -> Edges {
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

pub(crate) fn resolve_margin(value: &str, cb_width: f64) -> (bool, f64) {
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

pub(crate) fn parse_length_value(value: &str) -> LengthValue {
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

fn measure_text(text: &str, style: &ComputedStyle, fonts: &FontDatabase) -> f64 {
    let request = crate::inline::font_request(style);
    let white_space = style.get_property("white-space");
    let value = white_space.trim().to_ascii_lowercase();
    let preserve_spaces = matches!(value.as_str(), "pre" | "pre-wrap" | "break-spaces");
    let preserve_newlines = preserve_spaces || value == "pre-line";
    let lines: Vec<String> = if preserve_newlines {
        text.split('\n')
            .map(|line| {
                if preserve_spaces {
                    line.to_owned()
                } else {
                    line.split_whitespace().collect::<Vec<_>>().join(" ")
                }
            })
            .collect()
    } else if preserve_spaces {
        vec![text.to_owned()]
    } else {
        vec![text.split_whitespace().collect::<Vec<_>>().join(" ")]
    };
    lines
        .iter()
        .map(|line| fonts.shape(line, &request).width)
        .fold(0.0, f64::max)
}

fn preferred_width(node: &BoxNode, cb_width: f64, fonts: &FontDatabase) -> f64 {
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
        measure_text(text, style, fonts)
    } else if node.children.is_empty() {
        0.0
    } else if node.children.iter().all(LayoutBox::is_inline_level) {
        node.children
            .iter()
            .map(|child| preferred_outer_width(child, cb_width, fonts))
            .sum()
    } else {
        node.children
            .iter()
            .map(|child| preferred_outer_width(child, cb_width, fonts))
            .fold(0.0, f64::max)
    };
    content_width + horizontal_edges
}

fn preferred_outer_width(layout: &LayoutBox, cb_width: f64, fonts: &FontDatabase) -> f64 {
    let node = layout.box_node();
    let (_, margin_left) = resolve_margin(&node.style.get_property("margin-left"), cb_width);
    let (_, margin_right) = resolve_margin(&node.style.get_property("margin-right"), cb_width);
    preferred_width(node, cb_width, fonts) + margin_left + margin_right
}
