#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillRect {
    pub rect: Rect,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawBorder {
    pub rect: Rect,
    pub color: Color,
    pub thickness: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawText {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub font_size: f32,
    pub color: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FillPath {
    pub points: Vec<Point>,
    pub contours: Vec<u32>,
    pub color: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawImage {
    pub rect: Rect,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DisplayCommand {
    FillRect(FillRect),
    DrawBorder(DrawBorder),
    DrawText(DrawText),
    FillPath(FillPath),
    DrawImage(DrawImage),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageResource {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub type ImageMap = std::collections::HashMap<String, ImageResource>;

pub type DisplayList = Vec<DisplayCommand>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_constructors_set_alpha() {
        assert_eq!(Color::rgb(1, 2, 3), Color::rgba(1, 2, 3, 255));
    }
}
