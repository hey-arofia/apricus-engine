use crate::font::ShapedGlyph;
use crate::geometry::{BoxGeometry, Edges, Rect};
use apricus_css::computed::ComputedStyle;
use apricus_css::style::ComputedStyleMap;
use apricus_core::{ImageMap, ImageResource};
use apricus_css::value::ViewportSize;
use apricus_dom::{Document, NodeId, NodeKind, QuirksMode};
use std::sync::Arc;

const MAX_TREE_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Display {
    None,
    Block,
    Inline,
    InlineBlock,
    ListItem,
    FlowRoot,
    Table,
    InlineTable,
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    TableCell,
    TableColumnGroup,
    TableColumn,
    TableCaption,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    Contents,
    Other(String),
}

impl Display {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Self::None,
            "block" => Self::Block,
            "inline" => Self::Inline,
            "inline-block" => Self::InlineBlock,
            "list-item" => Self::ListItem,
            "flow-root" => Self::FlowRoot,
            "table" => Self::Table,
            "inline-table" => Self::InlineTable,
            "table-row-group" => Self::TableRowGroup,
            "table-header-group" => Self::TableHeaderGroup,
            "table-footer-group" => Self::TableFooterGroup,
            "table-row" => Self::TableRow,
            "table-cell" => Self::TableCell,
            "table-column-group" => Self::TableColumnGroup,
            "table-column" => Self::TableColumn,
            "table-caption" => Self::TableCaption,
            "flex" | "-webkit-box" | "-ms-flexbox" | "-webkit-flex" | "-moz-box" => {
                Self::Flex
            }
            "inline-flex" | "-webkit-inline-box" | "-ms-inline-flexbox"
            | "-webkit-inline-flex" | "-moz-inline-box" => Self::InlineFlex,
            "grid" => Self::Grid,
            "inline-grid" => Self::InlineGrid,
            "contents" => Self::Contents,
            _ => Self::Other(value.trim().to_ascii_lowercase()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::None => "none",
            Self::Block => "block",
            Self::Inline => "inline",
            Self::InlineBlock => "inline-block",
            Self::ListItem => "list-item",
            Self::FlowRoot => "flow-root",
            Self::Table => "table",
            Self::InlineTable => "inline-table",
            Self::TableRowGroup => "table-row-group",
            Self::TableHeaderGroup => "table-header-group",
            Self::TableFooterGroup => "table-footer-group",
            Self::TableRow => "table-row",
            Self::TableCell => "table-cell",
            Self::TableColumnGroup => "table-column-group",
            Self::TableColumn => "table-column",
            Self::TableCaption => "table-caption",
            Self::Flex => "flex",
            Self::InlineFlex => "inline-flex",
            Self::Grid => "grid",
            Self::InlineGrid => "inline-grid",
            Self::Contents => "contents",
            Self::Other(value) => value,
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    pub fn is_contents(&self) -> bool {
        matches!(self, Self::Contents)
    }

    pub fn is_table_wrapper(&self) -> bool {
        matches!(self, Self::Table | Self::InlineTable)
    }

    pub fn is_inline_level(&self) -> bool {
        matches!(
            self,
            Self::Inline
                | Self::InlineBlock
                | Self::InlineTable
                | Self::InlineFlex
                | Self::InlineGrid
        )
    }

    pub fn is_inline_box(&self) -> bool {
        matches!(
            self,
            Self::Inline | Self::InlineBlock | Self::InlineFlex | Self::InlineGrid
        )
    }

    pub fn is_internal_table(&self) -> bool {
        matches!(
            self,
            Self::TableRowGroup
                | Self::TableHeaderGroup
                | Self::TableFooterGroup
                | Self::TableRow
                | Self::TableCell
                | Self::TableColumnGroup
                | Self::TableColumn
                | Self::TableCaption
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct InlineFragment {
    pub line: usize,
    pub geometry: BoxGeometry,
    pub start: bool,
    pub end: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextFragment {
    pub line: usize,
    pub rect: Rect,
    pub baseline: f64,
    pub ascent: f64,
    pub descent: f64,
    pub glyphs: Vec<ShapedGlyph>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageNode {
    pub url: String,
    pub resource: Option<Arc<ImageResource>>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoxNode {
    pub node: Option<NodeId>,
    pub style: ComputedStyle,
    pub display: Display,
    pub geometry: BoxGeometry,
    pub children: Vec<LayoutBox>,
    pub text: Option<String>,
    pub used_margins: Edges,
    pub used_borders: Edges,
    pub used_paddings: Edges,
    pub fragments: Vec<InlineFragment>,
    pub text_fragments: Vec<TextFragment>,
    pub is_line_break: bool,
    pub baseline: Option<f64>,
    pub image: Option<ImageNode>,
    pub background_image: Option<Arc<ImageResource>>,
    pub intrinsic_size: Option<(Option<f64>, Option<f64>)>,
    pub list_marker: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayoutBox {
    BlockNode(BoxNode),
    InlineNode(BoxNode),
    AnonymousBlock(BoxNode),
    TableWrapper(BoxNode),
}

impl LayoutBox {
    pub fn box_node(&self) -> &BoxNode {
        match self {
            Self::BlockNode(node)
            | Self::InlineNode(node)
            | Self::AnonymousBlock(node)
            | Self::TableWrapper(node) => node,
        }
    }

    pub fn box_node_mut(&mut self) -> &mut BoxNode {
        match self {
            Self::BlockNode(node)
            | Self::InlineNode(node)
            | Self::AnonymousBlock(node)
            | Self::TableWrapper(node) => node,
        }
    }

    pub fn node(&self) -> Option<NodeId> {
        self.box_node().node
    }

    pub fn node_id(&self) -> Option<NodeId> {
        self.box_node().node
    }

    pub fn style(&self) -> &ComputedStyle {
        &self.box_node().style
    }

    pub fn display(&self) -> &Display {
        &self.box_node().display
    }

    pub fn geometry(&self) -> &BoxGeometry {
        &self.box_node().geometry
    }

    pub fn geometry_mut(&mut self) -> &mut BoxGeometry {
        &mut self.box_node_mut().geometry
    }

    pub fn content_box(&self) -> &crate::geometry::Rect {
        &self.box_node().geometry.content_box
    }

    pub fn padding_box(&self) -> &crate::geometry::Rect {
        &self.box_node().geometry.padding_box
    }

    pub fn border_box(&self) -> &crate::geometry::Rect {
        &self.box_node().geometry.border_box
    }

    pub fn margin_box(&self) -> &crate::geometry::Rect {
        &self.box_node().geometry.margin_box
    }

    pub fn children(&self) -> &[LayoutBox] {
        &self.box_node().children
    }

    pub fn children_mut(&mut self) -> &mut Vec<LayoutBox> {
        &mut self.box_node_mut().children
    }

    pub fn text(&self) -> Option<&str> {
        self.box_node().text.as_deref()
    }

    pub fn used_margins(&self) -> &Edges {
        &self.box_node().used_margins
    }

    pub fn used_borders(&self) -> &Edges {
        &self.box_node().used_borders
    }

    pub fn used_paddings(&self) -> &Edges {
        &self.box_node().used_paddings
    }

    pub fn is_anonymous(&self) -> bool {
        matches!(self, Self::AnonymousBlock(_))
    }

    pub fn is_table_wrapper(&self) -> bool {
        matches!(self, Self::TableWrapper(_))
    }

    pub fn is_block_level(&self) -> bool {
        match self {
            Self::BlockNode(_) | Self::AnonymousBlock(_) => true,
            Self::TableWrapper(node) => !node.display.is_inline_level(),
            Self::InlineNode(_) => false,
        }
    }

    pub fn is_inline_level(&self) -> bool {
        !self.is_block_level()
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        let node = self.box_node_mut();
        node.geometry.translate(dx, dy);
        for fragment in &mut node.fragments {
            fragment.geometry.translate(dx, dy);
        }
        for fragment in &mut node.text_fragments {
            fragment.rect.translate(dx, dy);
            fragment.baseline += dy;
            for glyph in &mut fragment.glyphs {
                glyph.x += dx;
                glyph.y += dy;
            }
        }
        for child in &mut node.children {
            child.translate(dx, dy);
        }
    }

    pub fn fragments(&self) -> &[InlineFragment] {
        &self.box_node().fragments
    }

    pub fn text_fragments(&self) -> &[TextFragment] {
        &self.box_node().text_fragments
    }

    pub fn is_line_break(&self) -> bool {
        self.box_node().is_line_break
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutTree {
    pub viewport: ViewportSize,
    pub quirks_mode: QuirksMode,
    pub root: Option<LayoutBox>,
}

impl LayoutTree {
    pub fn root(&self) -> Option<&LayoutBox> {
        self.root.as_ref()
    }

    pub fn root_mut(&mut self) -> Option<&mut LayoutBox> {
        self.root.as_mut()
    }

    pub fn find(&self, node: NodeId) -> Option<&LayoutBox> {
        self.root.as_ref().and_then(|root| find_box(root, node))
    }

    pub fn find_mut(&mut self, node: NodeId) -> Option<&mut LayoutBox> {
        self.root.as_mut().and_then(|root| find_box_mut(root, node))
    }

    pub fn box_for_node(&self, node: NodeId) -> Option<&LayoutBox> {
        self.find(node)
    }

    pub fn iter(&self) -> LayoutBoxIter<'_> {
        LayoutBoxIter {
            stack: self.root.iter().collect(),
        }
    }

    pub fn boxes(&self) -> Vec<&LayoutBox> {
        self.iter().collect()
    }

    pub fn build(document: &Document, styles: &ComputedStyleMap, viewport: ViewportSize) -> Self {
        crate::layout::compute_layout(document, styles, viewport)
    }

    pub fn layout(document: &Document, styles: &ComputedStyleMap, viewport: ViewportSize) -> Self {
        Self::build(document, styles, viewport)
    }
}

pub struct LayoutBoxIter<'a> {
    stack: Vec<&'a LayoutBox>,
}

impl<'a> Iterator for LayoutBoxIter<'a> {
    type Item = &'a LayoutBox;

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.stack.pop()?;
        self.stack.extend(current.children().iter().rev());
        Some(current)
    }
}

fn find_box(current: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
    if current.node() == Some(node) {
        return Some(current);
    }
    current
        .children()
        .iter()
        .find_map(|child| find_box(child, node))
}

fn find_box_mut(current: &mut LayoutBox, node: NodeId) -> Option<&mut LayoutBox> {
    if current.node() == Some(node) {
        return Some(current);
    }
    for child in current.children_mut() {
        if let Some(found) = find_box_mut(child, node) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn build_structure(
    document: &Document,
    styles: &ComputedStyleMap,
    viewport: ViewportSize,
    images: &ImageMap,
) -> LayoutTree {
    let mut top_level = Vec::new();
    let root_style = ComputedStyle::initial();
    for child in document.children(document.root()) {
        append_dom_node(document, styles, &root_style, child, 0, images, &mut top_level);
    }
    let root = if top_level.len() == 1 && top_level[0].is_block_level() {
        top_level.pop()
    } else if top_level.is_empty() {
        None
    } else {
        let style = anonymous_style(&root_style);
        let children = group_children(top_level, &style);
        Some(make_layout_box(
            None,
            style,
            Display::Block,
            None,
            children,
            BoxKind::Anonymous,
        ))
    };
    LayoutTree {
        viewport,
        quirks_mode: document.quirks_mode(),
        root,
    }
}

fn append_dom_node(
    document: &Document,
    styles: &ComputedStyleMap,
    parent_style: &ComputedStyle,
    node: NodeId,
    depth: usize,
    images: &ImageMap,
    output: &mut Vec<LayoutBox>,
) {
    if depth > MAX_TREE_DEPTH {
        return;
    }
    match document.kind(node) {
        Some(NodeKind::Element(_)) => {
            output.extend(build_element_boxes(document, styles, node, depth, images));
        }
        Some(NodeKind::Text(text)) => {
            if text.is_empty() {
                return;
            }
            let style = text_style(parent_style);
            let box_node = BoxNode {
                node: Some(node),
                style,
                display: Display::Inline,
                geometry: BoxGeometry::default(),
                children: Vec::new(),
                text: Some(text.clone()),
                used_margins: Edges::default(),
                used_borders: Edges::default(),
                used_paddings: Edges::default(),
                fragments: Vec::new(),
                text_fragments: Vec::new(),
                is_line_break: false,
                baseline: None,
                image: None,
                background_image: None,
                intrinsic_size: None,
                list_marker: None,
            };
            output.push(LayoutBox::InlineNode(box_node));
        }
        _ => {}
    }
}

fn build_element_boxes(
    document: &Document,
    styles: &ComputedStyleMap,
    node: NodeId,
    depth: usize,
    images: &ImageMap,
) -> Vec<LayoutBox> {
    let Some(style) = styles.get(node).cloned() else {
        return Vec::new();
    };
    let element_name = document
        .element(node)
        .filter(|element| element.namespace == apricus_dom::Namespace::Html)
        .map(|element| document.resolve(element.name).to_ascii_lowercase())
        .unwrap_or_default();
    let position = style.get_property("position").trim().to_ascii_lowercase();
    let display = Display::parse(&style.display);
    if display.is_none() {
        return Vec::new();
    }
    let display = if matches!(position.as_str(), "absolute" | "fixed")
        && display.is_inline_level()
    {
        Display::Block
    } else {
        display
    };
    let mut children = Vec::new();
    for child in document.children(node) {
        append_dom_node(document, styles, &style, child, depth + 1, images, &mut children);
    }
    if element_name == "img" {
        children.clear();
    }
    if let Some(label) = control_label(document, node, &element_name) {
        children = vec![generated_text_box(label, &style)];
    }
    if display.is_contents() {
        return children;
    }
    if display == Display::TableRow {
        children = group_table_row_children(children, &style);
    } else if !matches!(display, Display::Inline) {
        children = group_children(children, &style);
    }
    let kind = if display.is_table_wrapper() {
        BoxKind::TableWrapper
    } else if display.is_inline_box() {
        BoxKind::Inline
    } else {
        BoxKind::Block
    };
    let is_line_break = document.element(node).is_some_and(|element| {
        element.namespace == apricus_dom::Namespace::Html
            && document.resolve(element.name).eq_ignore_ascii_case("br")
    });
    let (image, intrinsic_size) = element_replaced_info(document, node, &style, images);
    let background_image = style
        .get_property("background-image")
        .as_str()
        .pipe(extract_css_url)
        .and_then(|url| images.get(&url).cloned())
        .map(Arc::new);
    let list_marker = compute_list_marker(document, node, &style);
    let mut layout_box = make_layout_box(Some(node), style, display, None, children, kind);
    {
        let box_node = layout_box.box_node_mut();
        box_node.is_line_break = is_line_break;
        box_node.image = image;
        box_node.background_image = background_image;
        box_node.intrinsic_size = intrinsic_size;
        box_node.list_marker = list_marker;
    }
    vec![layout_box]
}

fn group_table_row_children(children: Vec<LayoutBox>, parent_style: &ComputedStyle) -> Vec<LayoutBox> {
    let mut grouped = Vec::new();
    let mut inline_run = Vec::new();
    for child in children {
        if child.is_block_level() {
            flush_table_cell(&mut grouped, &mut inline_run, parent_style);
            grouped.push(child);
        } else {
            inline_run.push(child);
        }
    }
    flush_table_cell(&mut grouped, &mut inline_run, parent_style);
    grouped
}

fn flush_table_cell(output: &mut Vec<LayoutBox>, run: &mut Vec<LayoutBox>, parent_style: &ComputedStyle) {
    if run.is_empty() {
        return;
    }
    if run.iter().all(box_is_collapsible_whitespace) {
        run.clear();
        return;
    }
    let mut style = anonymous_style(parent_style);
    style.display = "table-cell".to_owned();
    output.push(make_layout_box(
        None,
        style,
        Display::TableCell,
        None,
        std::mem::take(run),
        BoxKind::Anonymous,
    ));
}

fn generated_text_box(text: String, parent_style: &ComputedStyle) -> LayoutBox {
    let style = text_style(parent_style);
    let box_node = BoxNode {
        node: None,
        style,
        display: Display::Inline,
        geometry: BoxGeometry::default(),
        children: Vec::new(),
        text: Some(text),
        used_margins: Edges::default(),
        used_borders: Edges::default(),
        used_paddings: Edges::default(),
        fragments: Vec::new(),
        text_fragments: Vec::new(),
        is_line_break: false,
        baseline: None,
        image: None,
        background_image: None,
        intrinsic_size: None,
        list_marker: None,
    };
    LayoutBox::InlineNode(box_node)
}

fn collect_text(document: &Document, node: NodeId) -> String {
    let mut text = String::new();
    for child in document.descendants(node) {
        if let Some(NodeKind::Text(value)) = document.kind(child) {
            text.push_str(value);
        }
    }
    text
}

fn control_label(document: &Document, node: NodeId, name: &str) -> Option<String> {
    match name {
        "input" => {
            let kind = document
                .attribute(node, "type")
                .unwrap_or("text")
                .trim()
                .to_ascii_lowercase();
            match kind.as_str() {
                "hidden" | "checkbox" | "radio" | "file" | "image" | "range" | "color" => None,
                "submit" => Some(
                    document
                        .attribute(node, "value")
                        .filter(|value| !value.is_empty())
                        .unwrap_or("Submit")
                        .to_owned(),
                ),
                "reset" => Some(
                    document
                        .attribute(node, "value")
                        .filter(|value| !value.is_empty())
                        .unwrap_or("Reset")
                        .to_owned(),
                ),
                "button" => document.attribute(node, "value").map(str::to_owned),
                _ => {
                    let value = document.attribute(node, "value").unwrap_or("").to_owned();
                    if value.is_empty() {
                        return document
                            .attribute(node, "placeholder")
                            .map(str::to_owned);
                    }
                    Some(value)
                }
            }
        }
        "textarea" => {
            let text = collect_text(document, node);
            if text.is_empty() {
                None
            } else {
                Some(text)
            }
        }
        "select" => {
            let mut options = Vec::new();
            for candidate in document.descendants(node) {
                if document.is_html_element_named(candidate, "option") {
                    options.push(candidate);
                }
            }
            let selected = options
                .iter()
                .copied()
                .find(|option| document.attribute(*option, "selected").is_some())
                .or_else(|| options.first().copied())?;
            let label = collect_text(document, selected).trim().to_owned();
            if label.is_empty() {
                None
            } else {
                Some(label)
            }
        }
        _ => None,
    }
}

fn compute_list_marker(
    document: &Document,
    node: NodeId,
    style: &ComputedStyle,
) -> Option<String> {
    if style.display.trim() != "list-item" {
        return None;
    }
    let kind = style.get_property("list-style-type").trim().to_ascii_lowercase();
    if kind.is_empty() || kind == "none" {
        return None;
    }
    match kind.as_str() {
        "disc" => Some("disc".to_owned()),
        "circle" => Some("circle".to_owned()),
        "square" => Some("square".to_owned()),
        "decimal" | "lower-alpha" | "upper-alpha" | "lower-latin" | "upper-latin" => {
            let parent = document.parent(node)?;
            let mut ordinal = 0usize;
            for sibling in document.children(parent) {
                if document.element(sibling).is_some()
                    && document.is_html_element_named(sibling, "li")
                {
                    ordinal += 1;
                }
                if sibling == node {
                    break;
                }
            }
            if ordinal == 0 {
                ordinal = 1;
            }
            let text = match kind.as_str() {
                "lower-alpha" | "lower-latin" => alpha_marker(ordinal, false),
                "upper-alpha" | "upper-latin" => alpha_marker(ordinal, true),
                _ => format!("{ordinal}."),
            };
            Some(text)
        }
        _ => Some("disc".to_owned()),
    }
}

fn alpha_marker(mut ordinal: usize, upper: bool) -> String {
    let base = if upper { b'A' } else { b'a' };
    ordinal = ordinal.max(1);
    let mut letters = Vec::new();
    while ordinal > 0 {
        ordinal -= 1;
        letters.push((base + (ordinal % 26) as u8) as char);
        ordinal /= 26;
    }
    let result: String = letters.into_iter().rev().collect();
    format!("{result}.")
}

trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}

impl<T> Pipe for T {}

fn extract_css_url(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let start = lower.find("url(")? + 4;
    let rest = &value[start..];
    let end = rest.find(')')?;
    let inner = rest[..end].trim().trim_matches(['\'', '"']).trim();
    if inner.is_empty() {
        None
    } else {
        Some(inner.to_owned())
    }
}

fn parse_dimension_attribute(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    let digits: String = trimmed
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == '.')
        .collect();
    let parsed = digits.parse::<f64>().ok()?;
    if parsed > 0.0 && parsed.is_finite() {
        Some(parsed)
    } else {
        None
    }
}

fn element_replaced_info(
    document: &Document,
    node: NodeId,
    style: &ComputedStyle,
    images: &ImageMap,
) -> (Option<ImageNode>, Option<(Option<f64>, Option<f64>)>) {
    let Some(element) = document.element(node) else {
        return (None, None);
    };
    if element.namespace != apricus_dom::Namespace::Html {
        return (None, None);
    }
    let name = document.resolve(element.name).to_ascii_lowercase();
    match name.as_str() {
        "img" => {
            let src = document.attribute(node, "src").unwrap_or("").trim();
            let resource = images.get(src).cloned().map(Arc::new);
            let natural = resource
                .as_ref()
                .map(|image| (f64::from(image.width), f64::from(image.height)))
                .filter(|(width, height)| *width > 0.0 && *height > 0.0);
            let mut width = document
                .attribute(node, "width")
                .and_then(parse_dimension_attribute);
            let mut height = document
                .attribute(node, "height")
                .and_then(parse_dimension_attribute);
            if width.is_none() && height.is_none() {
                if let Some((natural_width, natural_height)) = natural {
                    width = Some(natural_width);
                    height = Some(natural_height);
                }
            } else if let Some((natural_width, natural_height)) = natural {
                match (width, height) {
                    (Some(width_value), None) => {
                        height = Some(width_value * natural_height / natural_width);
                    }
                    (None, Some(height_value)) => {
                        width = Some(height_value * natural_width / natural_height);
                    }
                    _ => {}
                }
            }
            let image = if src.is_empty() {
                None
            } else {
                Some(ImageNode {
                    url: src.to_owned(),
                    resource,
                    width,
                    height,
                })
            };
            let size = if width.is_some() || height.is_some() {
                Some((width, height))
            } else {
                None
            };
            (image, size)
        }
        "canvas" | "video" | "iframe" | "embed" | "object" => {
            (None, Some((Some(300.0), Some(150.0))))
        }
        "input" => {
            let kind = document
                .attribute(node, "type")
                .unwrap_or("text")
                .trim()
                .to_ascii_lowercase();
            let size = match kind.as_str() {
                "checkbox" | "radio" => Some((Some(13.0), Some(13.0))),
                "submit" | "reset" | "button" | "color" | "file" => None,
                "range" => Some((Some(129.0), Some(16.0))),
                _ => Some((Some(153.0), Some(16.0))),
            };
            let _ = style;
            (None, size)
        }
        "select" => (None, Some((Some(130.0), Some(18.0)))),
        "textarea" => (None, Some((Some(160.0), Some(40.0)))),
        _ => (None, None),
    }
}

enum BoxKind {
    Block,
    Inline,
    Anonymous,
    TableWrapper,
}

fn make_layout_box(
    node: Option<NodeId>,
    style: ComputedStyle,
    display: Display,
    text: Option<String>,
    children: Vec<LayoutBox>,
    kind: BoxKind,
) -> LayoutBox {
    let box_node = BoxNode {
        node,
        style,
        display,
        geometry: BoxGeometry::default(),
        children,
        text,
        used_margins: Edges::default(),
        used_borders: Edges::default(),
        used_paddings: Edges::default(),
        fragments: Vec::new(),
        text_fragments: Vec::new(),
        is_line_break: false,
        baseline: None,
        image: None,
        background_image: None,
        intrinsic_size: None,
        list_marker: None,
    };
    match kind {
        BoxKind::Block => LayoutBox::BlockNode(box_node),
        BoxKind::Inline => LayoutBox::InlineNode(box_node),
        BoxKind::Anonymous => LayoutBox::AnonymousBlock(box_node),
        BoxKind::TableWrapper => LayoutBox::TableWrapper(box_node),
    }
}

fn group_children(children: Vec<LayoutBox>, parent_style: &ComputedStyle) -> Vec<LayoutBox> {
    if !children.iter().any(LayoutBox::is_block_level) {
        return children;
    }
    let anonymous_style = anonymous_style(parent_style);
    let mut grouped = Vec::new();
    let mut inline_run = Vec::new();
    for child in children {
        if child.is_block_level() {
            flush_anonymous(&mut grouped, &mut inline_run, &anonymous_style);
            grouped.push(child);
        } else {
            inline_run.push(child);
        }
    }
    flush_anonymous(&mut grouped, &mut inline_run, &anonymous_style);
    grouped
}

fn flush_anonymous(output: &mut Vec<LayoutBox>, run: &mut Vec<LayoutBox>, style: &ComputedStyle) {
    if run.is_empty() {
        return;
    }
    if run.iter().all(box_is_collapsible_whitespace) {
        run.clear();
        return;
    }
    let children = std::mem::take(run);
    output.push(make_layout_box(
        None,
        style.clone(),
        Display::Block,
        None,
        children,
        BoxKind::Anonymous,
    ));
}

fn box_is_collapsible_whitespace(layout: &LayoutBox) -> bool {
    let node = layout.box_node();
    if let Some(text) = &node.text {
        return text.chars().all(char::is_whitespace);
    }
    if node.image.is_some() || node.intrinsic_size.is_some() || node.list_marker.is_some() {
        return false;
    }
    matches!(layout, LayoutBox::InlineNode(_))
        && node.children.iter().all(box_is_collapsible_whitespace)
}

fn text_style(parent: &ComputedStyle) -> ComputedStyle {
    let mut style = parent.clone();
    reset_generated_style(&mut style, "inline");
    style
}

fn anonymous_style(parent: &ComputedStyle) -> ComputedStyle {
    let mut style = parent.clone();
    reset_generated_style(&mut style, "block");
    style
}

fn reset_generated_style(style: &mut ComputedStyle, display: &str) {
    style.display = display.to_owned();
    let entries = [
        ("display", display),
        ("position", "static"),
        ("float", "none"),
        ("clear", "none"),
        ("overflow", "visible"),
        ("overflow-x", "visible"),
        ("overflow-y", "visible"),
        ("box-sizing", "content-box"),
        ("width", "auto"),
        ("height", "auto"),
        ("min-width", "auto"),
        ("min-height", "auto"),
        ("max-width", "none"),
        ("max-height", "none"),
        ("margin-top", "0px"),
        ("margin-right", "0px"),
        ("margin-bottom", "0px"),
        ("margin-left", "0px"),
        ("padding-top", "0px"),
        ("padding-right", "0px"),
        ("padding-bottom", "0px"),
        ("padding-left", "0px"),
        ("border-top-width", "0px"),
        ("border-right-width", "0px"),
        ("border-bottom-width", "0px"),
        ("border-left-width", "0px"),
        ("border-top-style", "none"),
        ("border-right-style", "none"),
        ("border-bottom-style", "none"),
        ("border-left-style", "none"),
        ("background-image", "none"),
    ];
    for (name, value) in entries {
        style.values.insert(name.to_owned(), value.to_owned());
    }
}
