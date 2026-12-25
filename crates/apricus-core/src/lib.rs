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
pub enum DisplayCommand {
    FillRect(FillRect),
    DrawBorder(DrawBorder),
    DrawText(DrawText),
}

pub type DisplayList = Vec<DisplayCommand>;

const STUB_RECT: Rect = Rect {
    x: 100.0,
    y: 100.0,
    width: 600.0,
    height: 400.0,
};

const STUB_COLOR: Color = Color::rgb(251, 146, 60);

pub fn render_stub() -> DisplayList {
    vec![DisplayCommand::FillRect(FillRect {
        rect: STUB_RECT,
        color: STUB_COLOR,
    })]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_contains_single_hardcoded_rectangle() {
        let display_list = render_stub();

        assert_eq!(
            display_list,
            vec![DisplayCommand::FillRect(FillRect {
                rect: Rect {
                    x: 100.0,
                    y: 100.0,
                    width: 600.0,
                    height: 400.0,
                },
                color: Color::rgba(251, 146, 60, 255),
            })]
        );
    }

    #[test]
    fn color_constructors_set_alpha() {
        assert_eq!(Color::rgb(1, 2, 3), Color::rgba(1, 2, 3, 255));
    }
}
