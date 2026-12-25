#[derive(Debug, Clone, PartialEq)]
pub struct ViewportState {
    width: u32,
    height: u32,
    scroll_x: f32,
    scroll_y: f32,
}

impl ViewportState {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            scroll_x: 0.0,
            scroll_y: 0.0,
        }
    }

    pub fn on_resize(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
    }

    pub fn on_scroll(&mut self, delta_x: f32, delta_y: f32) {
        self.scroll_x += delta_x;
        self.scroll_y += delta_y;
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn scroll_x(&self) -> f32 {
        self.scroll_x
    }

    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_updates_dimensions_without_resetting_scroll() {
        let mut viewport = ViewportState::new(800, 600);
        viewport.on_scroll(0.0, 24.0);

        viewport.on_resize(1280, 720);

        assert_eq!(viewport.width(), 1280);
        assert_eq!(viewport.height(), 720);
        assert_eq!(viewport.scroll_x(), 0.0);
        assert_eq!(viewport.scroll_y(), 24.0);
    }

    #[test]
    fn scroll_accumulates_both_axes() {
        let mut viewport = ViewportState::new(800, 600);

        viewport.on_scroll(1.5, -8.0);
        viewport.on_scroll(-0.5, 20.0);

        assert_eq!(viewport.scroll_x(), 1.0);
        assert_eq!(viewport.scroll_y(), 12.0);
    }
}
