use crate::font::FontDatabase;
use crate::geometry::{BoxGeometry, Edges, Rect};
use crate::tree::{LayoutBox, LayoutTree};
use apricus_core::{
    Color, DisplayCommand, DisplayList, DrawImage, DrawText, FillPath, FillRect, ImageResource,
    Point,
};
use std::sync::Arc;
use apricus_css::color::Color as CssColor;
use apricus_css::computed::ComputedStyle;
use std::collections::{HashMap, HashSet};

pub fn paint_tree(tree: &LayoutTree, fonts: &FontDatabase) -> DisplayList {
    paint_tree_with_scroll(tree, fonts, 0.0, 0.0)
}

pub fn paint_tree_with_scroll(
    tree: &LayoutTree,
    fonts: &FontDatabase,
    scroll_x: f64,
    scroll_y: f64,
) -> DisplayList {
    let outlines = build_outlines(tree, fonts);
    let mut painter = Painter {
        commands: Vec::new(),
        scroll_x,
        scroll_y,
        outlines,
    };
    if let Some(root) = &tree.root {
        painter.paint_box(root);
    }
    painter.commands
}

fn build_outlines(
    tree: &LayoutTree,
    fonts: &FontDatabase,
) -> HashMap<(usize, u32), Vec<Vec<(f64, f64)>>> {
    let mut needed: HashMap<usize, HashSet<u32>> = HashMap::new();
    for layout in tree.iter() {
        for fragment in &layout.box_node().text_fragments {
            for glyph in &fragment.glyphs {
                needed
                    .entry(glyph.face)
                    .or_default()
                    .insert(glyph.glyph_id);
            }
        }
    }
    let mut outlines = HashMap::new();
    for (face_index, glyph_ids) in needed {
        let Some((data, index)) = fonts.face_source(face_index) else {
            continue;
        };
        let Ok(face) = ttf_parser::Face::parse(&data, index) else {
            continue;
        };
        let units_per_em = f64::from(face.units_per_em().max(1));
        for glyph_id in glyph_ids {
            let contours = outline_glyph(&face, glyph_id, units_per_em);
            outlines.insert((face_index, glyph_id), contours);
        }
    }
    outlines
}

struct PathBuilder {
    contours: Vec<Vec<(f64, f64)>>,
    current: Vec<(f64, f64)>,
}

impl PathBuilder {
    fn new() -> Self {
        Self {
            contours: Vec::new(),
            current: Vec::new(),
        }
    }

    fn finish(mut self) -> Vec<Vec<(f64, f64)>> {
        if self.current.len() > 1 {
            self.contours.push(self.current);
        }
        self.contours
    }
}

impl ttf_parser::OutlineBuilder for PathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.current.len() > 1 {
            self.contours.push(std::mem::take(&mut self.current));
        } else {
            self.current.clear();
        }
        self.current.push((f64::from(x), f64::from(y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.current.push((f64::from(x), f64::from(y)));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let Some(&start) = self.current.last() else {
            return;
        };
        let control = (f64::from(x1), f64::from(y1));
        let end = (f64::from(x), f64::from(y));
        flatten_quad(start, control, end, 0, &mut self.current);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let Some(&start) = self.current.last() else {
            return;
        };
        let control1 = (f64::from(x1), f64::from(y1));
        let control2 = (f64::from(x2), f64::from(y2));
        let end = (f64::from(x), f64::from(y));
        flatten_cubic(start, control1, control2, end, 0, &mut self.current);
    }

    fn close(&mut self) {
        if self.current.len() > 1 {
            self.contours.push(std::mem::take(&mut self.current));
        } else {
            self.current.clear();
        }
    }
}

const FLATTEN_TOLERANCE: f64 = 1.0;
const MAX_FLATTEN_DEPTH: u32 = 6;

fn flatten_quad(
    start: (f64, f64),
    control: (f64, f64),
    end: (f64, f64),
    depth: u32,
    output: &mut Vec<(f64, f64)>,
) {
    let mid_x = (start.0 + end.0) * 0.5;
    let mid_y = (start.1 + end.1) * 0.5;
    let dx = control.0 - mid_x;
    let dy = control.1 - mid_y;
    if depth >= MAX_FLATTEN_DEPTH || dx * dx + dy * dy <= FLATTEN_TOLERANCE * FLATTEN_TOLERANCE {
        output.push(end);
        return;
    }
    let left = ((start.0 + control.0) * 0.5, (start.1 + control.1) * 0.5);
    let right = ((control.0 + end.0) * 0.5, (control.1 + end.1) * 0.5);
    flatten_quad(start, left, (mid_x, mid_y), depth + 1, output);
    flatten_quad((mid_x, mid_y), right, end, depth + 1, output);
}

fn flatten_cubic(
    start: (f64, f64),
    control1: (f64, f64),
    control2: (f64, f64),
    end: (f64, f64),
    depth: u32,
    output: &mut Vec<(f64, f64)>,
) {
    let dx1 = control1.0 * 3.0 - start.0 * 2.0 - end.0;
    let dy1 = control1.1 * 3.0 - start.1 * 2.0 - end.1;
    let dx2 = control2.0 * 3.0 - end.0 * 2.0 - start.0;
    let dy2 = control2.1 * 3.0 - end.1 * 2.0 - start.1;
    let flatness = (dx1 * dx1 + dy1 * dy1).max(dx2 * dx2 + dy2 * dy2);
    let limit = FLATTEN_TOLERANCE * FLATTEN_TOLERANCE * 16.0;
    if depth >= MAX_FLATTEN_DEPTH || flatness <= limit {
        output.push(end);
        return;
    }
    let p01 = ((start.0 + control1.0) * 0.5, (start.1 + control1.1) * 0.5);
    let p12 = ((control1.0 + control2.0) * 0.5, (control1.1 + control2.1) * 0.5);
    let p23 = ((control2.0 + end.0) * 0.5, (control2.1 + end.1) * 0.5);
    let p012 = ((p01.0 + p12.0) * 0.5, (p01.1 + p12.1) * 0.5);
    let p123 = ((p12.0 + p23.0) * 0.5, (p12.1 + p23.1) * 0.5);
    let mid = ((p012.0 + p123.0) * 0.5, (p012.1 + p123.1) * 0.5);
    flatten_cubic(start, p01, p012, mid, depth + 1, output);
    flatten_cubic(mid, p123, p23, end, depth + 1, output);
}

fn outline_glyph(
    face: &ttf_parser::Face<'_>,
    glyph_id: u32,
    units_per_em: f64,
) -> Vec<Vec<(f64, f64)>> {
    let mut builder = PathBuilder::new();
    if face
        .outline_glyph(ttf_parser::GlyphId(glyph_id as u16), &mut builder)
        .is_none()
    {
        return Vec::new();
    }
    builder
        .finish()
        .into_iter()
        .map(|contour| {
            contour
                .into_iter()
                .map(|(x, y)| (x / units_per_em, y / units_per_em))
                .collect()
        })
        .collect()
}

struct Painter {
    commands: DisplayList,
    scroll_x: f64,
    scroll_y: f64,
    outlines: HashMap<(usize, u32), Vec<Vec<(f64, f64)>>>,
}

impl Painter {
    fn paint_box(&mut self, layout: &LayoutBox) {
        let node = layout.box_node();
        let style = &node.style;
        let visible = !style
            .get_property("visibility")
            .trim()
            .eq_ignore_ascii_case("hidden");
        let is_element = !layout.is_anonymous() && node.text.is_none();
        if visible {
            if is_element {
                if node.fragments.is_empty() {
                    self.paint_background(style, &node.geometry);
                    if let Some(background) = &node.background_image {
                        self.paint_image_resource(background, &node.geometry.border_box);
                    }
                    self.paint_borders(style, &node.used_borders, &node.geometry, true, true);
                } else {
                    for fragment in &node.fragments {
                        self.paint_background(style, &fragment.geometry);
                        if let Some(background) = &node.background_image {
                            self.paint_image_resource(background, &fragment.geometry.border_box);
                        }
                        self.paint_fragment_borders(
                            style,
                            &node.used_borders,
                            &fragment.geometry,
                            fragment.start,
                            fragment.end,
                        );
                    }
                }
                if let Some(image) = &node.image {
                    if let Some(resource) = &image.resource {
                        self.paint_image_resource(resource, &node.geometry.content_box);
                    }
                }
                if let Some(marker) = &node.list_marker {
                    self.paint_list_marker(node, marker);
                }
            }
            self.paint_text(node);
        }
        for child in &node.children {
            self.paint_box(child);
        }
    }

    fn paint_background(&mut self, style: &ComputedStyle, geometry: &BoxGeometry) {
        let color = core_color(style.background_color);
        if color.a == 0 {
            return;
        }
        let rect = geometry.border_box;
        self.commands.push(DisplayCommand::FillRect(FillRect {
            rect: self.core_rect(&rect),
            color,
        }));
    }

    fn paint_borders(
        &mut self,
        style: &ComputedStyle,
        borders: &Edges,
        geometry: &BoxGeometry,
        show_left: bool,
        show_right: bool,
    ) {
        let rect = geometry.border_box;
        let top = borders.top;
        let right = if show_right { borders.right } else { 0.0 };
        let bottom = borders.bottom;
        let left = if show_left { borders.left } else { 0.0 };
        self.paint_border_side(
            style.border_colors[0],
            Rect::new(rect.x, rect.y, rect.width, top),
        );
        self.paint_border_side(
            style.border_colors[1],
            Rect::new(rect.right() - right, rect.y, right, rect.height),
        );
        self.paint_border_side(
            style.border_colors[2],
            Rect::new(rect.x, rect.bottom() - bottom, rect.width, bottom),
        );
        self.paint_border_side(
            style.border_colors[3],
            Rect::new(rect.x, rect.y, left, rect.height),
        );
    }

    fn paint_fragment_borders(
        &mut self,
        style: &ComputedStyle,
        borders: &Edges,
        geometry: &BoxGeometry,
        start: bool,
        end: bool,
    ) {
        self.paint_borders(style, borders, geometry, start, end);
    }

    fn paint_border_side(&mut self, color: CssColor, rect: Rect) {
        let color = core_color(color);
        if color.a == 0 || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        self.commands.push(DisplayCommand::FillRect(FillRect {
            rect: self.core_rect(&rect),
            color,
        }));
    }

    fn paint_list_marker(&mut self, node: &crate::tree::BoxNode, marker: &str) {
        let color = core_color(node.style.color);
        if color.a == 0 {
            return;
        }
        let font_size = node.style.font_size.max(8.0);
        let content = &node.geometry.content_box;
        let cx = content.x - font_size * 0.7;
        let cy = content.y + font_size * 0.55;
        match marker {
            "disc" | "circle" => {
                let radius = font_size * 0.18;
                let mut points = Vec::with_capacity(16);
                for step in 0..16u32 {
                    let angle = std::f64::consts::TAU * f64::from(step) / 16.0;
                    points.push(Point {
                        x: (cx - self.scroll_x + radius * angle.cos()) as f32,
                        y: (cy - self.scroll_y + radius * angle.sin()) as f32,
                    });
                }
                self.commands.push(DisplayCommand::FillPath(FillPath {
                    points,
                    contours: vec![0],
                    color,
                }));
            }
            "square" => {
                let radius = font_size * 0.16;
                self.commands.push(DisplayCommand::FillRect(FillRect {
                    rect: self.core_rect(&Rect::new(
                        cx - radius,
                        cy - radius,
                        radius * 2.0,
                        radius * 2.0,
                    )),
                    color,
                }));
            }
            _ => {
                self.commands.push(DisplayCommand::DrawText(DrawText {
                    x: (content.x - font_size * (0.35 + marker.len() as f64 * 0.4)) as f32,
                    y: (content.y + font_size * 0.85 - self.scroll_y) as f32,
                    text: marker.to_owned(),
                    font_size: font_size as f32,
                    color,
                }));
            }
        }
    }

    fn paint_image_resource(&mut self, resource: &Arc<ImageResource>, rect: &Rect) {
        if rect.width <= 0.0 || rect.height <= 0.0 || resource.width == 0 || resource.height == 0 {
            return;
        }
        let expected = resource.width as usize * resource.height as usize * 4;
        if resource.pixels.len() < expected {
            return;
        }
        self.commands.push(DisplayCommand::DrawImage(DrawImage {
            rect: self.core_rect(rect),
            pixel_width: resource.width,
            pixel_height: resource.height,
            pixels: resource.pixels.clone(),
        }));
    }

    fn paint_text(&mut self, node: &crate::tree::BoxNode) {
        let color = core_color(node.style.color);
        if color.a == 0 {
            return;
        }
        let decoration = node
            .style
            .get_property("text-decoration-line")
            .to_ascii_lowercase();
        let decoration = if decoration.is_empty() || decoration == "none" {
            node.style.get_property("text-decoration").to_ascii_lowercase()
        } else {
            decoration
        };
        if !node.text_fragments.is_empty() && decoration != "none" && !decoration.is_empty() {
            let thickness = (node.style.font_size / 14.0).max(1.0);
            for fragment in &node.text_fragments {
                let rect = &fragment.rect;
                if decoration.contains("underline") {
                    let y = fragment.baseline + fragment.descent * 0.45;
                    self.commands.push(DisplayCommand::FillRect(FillRect {
                        rect: self.core_rect(&Rect::new(rect.x, y, rect.width, thickness)),
                        color,
                    }));
                }
                if decoration.contains("line-through") {
                    let y = fragment.baseline - node.style.font_size * 0.3;
                    self.commands.push(DisplayCommand::FillRect(FillRect {
                        rect: self.core_rect(&Rect::new(rect.x, y, rect.width, thickness)),
                        color,
                    }));
                }
                if decoration.contains("overline") {
                    let y = rect.y.max(0.0);
                    self.commands.push(DisplayCommand::FillRect(FillRect {
                        rect: self.core_rect(&Rect::new(rect.x, y, rect.width, thickness)),
                        color,
                    }));
                }
            }
        }
        let font_size = node.style.font_size;
        for fragment in &node.text_fragments {
            for glyph in &fragment.glyphs {
                let Some(contours) = self.outlines.get(&(glyph.face, glyph.glyph_id)) else {
                    continue;
                };
                let origin_x = glyph.x + glyph.x_offset - self.scroll_x;
                let origin_y = glyph.y - glyph.y_offset - self.scroll_y;
                let mut points = Vec::new();
                let mut starts = Vec::new();
                for contour in contours {
                    if contour.len() < 3 {
                        continue;
                    }
                    starts.push(points.len() as u32);
                    for &(x, y) in contour {
                        points.push(Point {
                            x: (origin_x + x * font_size) as f32,
                            y: (origin_y - y * font_size) as f32,
                        });
                    }
                }
                if points.is_empty() {
                    continue;
                }
                self.commands.push(DisplayCommand::FillPath(FillPath {
                    points,
                    contours: starts,
                    color,
                }));
            }
        }
    }

    fn core_rect(&self, rect: &Rect) -> apricus_core::Rect {
        apricus_core::Rect {
            x: (rect.x - self.scroll_x) as f32,
            y: (rect.y - self.scroll_y) as f32,
            width: rect.width as f32,
            height: rect.height as f32,
        }
    }
}

fn core_color(color: CssColor) -> Color {
    Color::rgba(
        color.r,
        color.g,
        color.b,
        (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}
