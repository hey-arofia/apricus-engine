mod viewport;

use apricus_core::{
    Color as CoreColor, DisplayCommand as CoreDisplayCommand, DisplayList as CoreDisplayList,
    DrawBorder as CoreDrawBorder, DrawImage as CoreDrawImage, DrawText as CoreDrawText,
    FillPath as CoreFillPath, FillRect as CoreFillRect, Point as CorePoint, Rect as CoreRect,
};
use apricus_css::value::ViewportSize;

pub use viewport::ViewportState;

pub struct PageState {
    page: apricus_engine::Page,
}

#[cxx::bridge(namespace = "apricus_ffi")]
mod ffi {
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Color {
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Point {
        x: f32,
        y: f32,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FillRect {
        rect: Rect,
        color: Color,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct DrawBorder {
        rect: Rect,
        color: Color,
        thickness: f32,
    }

    struct DrawText {
        x: f32,
        y: f32,
        text: String,
        font_size: f32,
        color: Color,
    }

    struct FillPath {
        points: Vec<Point>,
        contours: Vec<u32>,
        color: Color,
    }

    struct DrawImage {
        rect: Rect,
        pixel_width: u32,
        pixel_height: u32,
        pixels: Vec<u8>,
    }

    enum DisplayCommandTag {
        FillRect,
        DrawBorder,
        DrawText,
        FillPath,
        DrawImage,
    }

    struct DisplayCommand {
        tag: DisplayCommandTag,
        fill_rect: FillRect,
        draw_border: DrawBorder,
        draw_text: DrawText,
        fill_path: FillPath,
        draw_image: DrawImage,
    }

    struct DisplayList {
        commands: Vec<DisplayCommand>,
    }

    extern "Rust" {
        type ViewportState;

        fn render_html(
            html: &str,
            width: u32,
            height: u32,
            scroll_x: f32,
            scroll_y: f32,
        ) -> DisplayList;
        fn render_document(
            html: &str,
            base_url: &str,
            width: u32,
            height: u32,
            scroll_x: f32,
            scroll_y: f32,
        ) -> DisplayList;
        fn dump_dom(html: &str) -> String;
        fn new_viewport_state(width: u32, height: u32) -> Box<ViewportState>;
        fn on_resize(self: &mut ViewportState, width: u32, height: u32);
        fn on_scroll(self: &mut ViewportState, delta_x: f32, delta_y: f32);
        fn width(self: &ViewportState) -> u32;
        fn height(self: &ViewportState) -> u32;
        fn scroll_x(self: &ViewportState) -> f32;
        fn scroll_y(self: &ViewportState) -> f32;

        type PageState;

        fn new_page(html: &str, base_url: &str, width: u32, height: u32) -> Box<PageState>;
        fn page_render(self: &PageState) -> DisplayList;
        fn page_resize(self: &mut PageState, width: u32, height: u32);
        fn page_scroll(self: &mut PageState, delta_x: f32, delta_y: f32);
        fn page_click(self: &mut PageState, x: f32, y: f32) -> bool;
        fn page_poll(self: &mut PageState) -> bool;
        fn page_key(self: &mut PageState, key: &str) -> bool;
        fn page_eval(self: &mut PageState, script: &str) -> String;
        fn page_title(self: &PageState) -> String;
        fn page_describe(self: &PageState) -> String;
        fn page_dump_dom(self: &PageState) -> String;
    }
}

pub use ffi::{
    Color, DisplayCommand, DisplayCommandTag, DisplayList, DrawBorder, DrawImage, DrawText,
    FillPath, FillRect, Point, Rect,
};

fn convert_color(color: CoreColor) -> Color {
    Color {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

fn convert_rect(rect: CoreRect) -> Rect {
    Rect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

fn convert_point(point: CorePoint) -> Point {
    Point {
        x: point.x,
        y: point.y,
    }
}

fn default_color() -> Color {
    Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    }
}

fn default_rect() -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    }
}

fn empty_command(tag: DisplayCommandTag) -> DisplayCommand {
    DisplayCommand {
        tag,
        fill_rect: FillRect {
            rect: default_rect(),
            color: default_color(),
        },
        draw_border: DrawBorder {
            rect: default_rect(),
            color: default_color(),
            thickness: 0.0,
        },
        draw_text: DrawText {
            x: 0.0,
            y: 0.0,
            text: String::new(),
            font_size: 0.0,
            color: default_color(),
        },
        fill_path: FillPath {
            points: Vec::new(),
            contours: Vec::new(),
            color: default_color(),
        },
        draw_image: DrawImage {
            rect: default_rect(),
            pixel_width: 0,
            pixel_height: 0,
            pixels: Vec::new(),
        },
    }
}

fn convert_fill_rect(fill: CoreFillRect) -> FillRect {
    FillRect {
        rect: convert_rect(fill.rect),
        color: convert_color(fill.color),
    }
}

fn convert_draw_border(border: CoreDrawBorder) -> DrawBorder {
    DrawBorder {
        rect: convert_rect(border.rect),
        color: convert_color(border.color),
        thickness: border.thickness,
    }
}

fn convert_draw_text(text: CoreDrawText) -> DrawText {
    DrawText {
        x: text.x,
        y: text.y,
        text: text.text,
        font_size: text.font_size,
        color: convert_color(text.color),
    }
}

fn convert_fill_path(path: CoreFillPath) -> FillPath {
    FillPath {
        points: path.points.into_iter().map(convert_point).collect(),
        contours: path.contours,
        color: convert_color(path.color),
    }
}

fn convert_draw_image(image: CoreDrawImage) -> DrawImage {
    DrawImage {
        rect: convert_rect(image.rect),
        pixel_width: image.pixel_width,
        pixel_height: image.pixel_height,
        pixels: image.pixels,
    }
}

fn convert_command(command: CoreDisplayCommand) -> DisplayCommand {
    let mut converted = empty_command(DisplayCommandTag::FillRect);

    match command {
        CoreDisplayCommand::FillRect(fill) => {
            converted.tag = DisplayCommandTag::FillRect;
            converted.fill_rect = convert_fill_rect(fill);
        }
        CoreDisplayCommand::DrawBorder(border) => {
            converted.tag = DisplayCommandTag::DrawBorder;
            converted.draw_border = convert_draw_border(border);
        }
        CoreDisplayCommand::DrawText(text) => {
            converted.tag = DisplayCommandTag::DrawText;
            converted.draw_text = convert_draw_text(text);
        }
        CoreDisplayCommand::FillPath(path) => {
            converted.tag = DisplayCommandTag::FillPath;
            converted.fill_path = convert_fill_path(path);
        }
        CoreDisplayCommand::DrawImage(image) => {
            converted.tag = DisplayCommandTag::DrawImage;
            converted.draw_image = convert_draw_image(image);
        }
    }

    converted
}

fn convert_display_list(display_list: CoreDisplayList) -> DisplayList {
    DisplayList {
        commands: display_list.into_iter().map(convert_command).collect(),
    }
}

pub fn render_html(
    html: &str,
    width: u32,
    height: u32,
    scroll_x: f32,
    scroll_y: f32,
) -> DisplayList {
    render_document(html, "", width, height, scroll_x, scroll_y)
}

pub fn render_document(
    html: &str,
    base_url: &str,
    width: u32,
    height: u32,
    scroll_x: f32,
    scroll_y: f32,
) -> DisplayList {
    if width == 0 || height == 0 {
        return DisplayList {
            commands: Vec::new(),
        };
    }
    let viewport = ViewportSize {
        width: f64::from(width),
        height: f64::from(height),
    };
    let scroll_x = if scroll_x.is_finite() {
        f64::from(scroll_x)
    } else {
        0.0
    };
    let scroll_y = if scroll_y.is_finite() {
        f64::from(scroll_y)
    } else {
        0.0
    };
    let loader: std::sync::Arc<dyn apricus_engine::ResourceLoader> =
        std::sync::Arc::new(apricus_engine::NetworkLoader);
    let options = apricus_engine::RenderOptions {
        viewport,
        base_url: if base_url.trim().is_empty() {
            None
        } else {
            Some(base_url)
        },
        scroll_x,
        scroll_y,
        loader,
        fonts: None,
    };
    let display_list = apricus_engine::render_page(html, &options);
    convert_display_list(display_list)
}

pub fn dump_dom(html: &str) -> String {
    let document = apricus_html::parse_document(html, false);
    apricus_dom::dump_tree(&document)
}

pub fn new_viewport_state(width: u32, height: u32) -> Box<ViewportState> {
    Box::new(ViewportState::new(width, height))
}

fn page_options<'a>(
    base_url: &'a str,
    width: u32,
    height: u32,
) -> apricus_engine::RenderOptions<'a> {
    let loader: std::sync::Arc<dyn apricus_engine::ResourceLoader> =
        std::sync::Arc::new(apricus_engine::NetworkLoader);
    apricus_engine::RenderOptions {
        viewport: ViewportSize {
            width: f64::from(width.max(1)),
            height: f64::from(height.max(1)),
        },
        base_url: if base_url.trim().is_empty() {
            None
        } else {
            Some(base_url)
        },
        scroll_x: 0.0,
        scroll_y: 0.0,
        loader,
        fonts: None,
    }
}

pub fn new_page(html: &str, base_url: &str, width: u32, height: u32) -> Box<PageState> {
    let options = page_options(base_url, width, height);
    Box::new(PageState {
        page: apricus_engine::Page::load(html, &options),
    })
}

impl PageState {
    pub fn page_render(&self) -> DisplayList {
        convert_display_list(self.page.render())
    }

    pub fn page_resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.page.resize(f64::from(width), f64::from(height));
        }
    }

    pub fn page_scroll(&mut self, delta_x: f32, delta_y: f32) {
        self.page
            .scroll_by(f64::from(delta_x), f64::from(delta_y));
    }

    pub fn page_click(&mut self, x: f32, y: f32) -> bool {
        self.page.click(f64::from(x), f64::from(y))
    }

    pub fn page_poll(&mut self) -> bool {
        self.page.poll()
    }

    pub fn page_key(&mut self, key: &str) -> bool {
        self.page.key_press(key)
    }

    pub fn page_eval(&mut self, script: &str) -> String {
        self.page.eval(script)
    }

    pub fn page_title(&self) -> String {
        self.page.title().unwrap_or_default()
    }

    pub fn page_describe(&self) -> String {
        let errors = self.page.script_errors();
        let console = self.page.console();
        let mut output = String::new();
        if !errors.is_empty() {
            output.push_str("script errors: ");
            output.push_str(&errors.join(" | "));
            output.push('\n');
        }
        for line in console {
            output.push_str("console: ");
            output.push_str(&line);
            output.push('\n');
        }
        output
    }

    pub fn page_dump_dom(&self) -> String {
        self.page.dump_dom()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_each_display_command_variant() {
        let converted = convert_display_list(vec![
            CoreDisplayCommand::DrawBorder(CoreDrawBorder {
                rect: CoreRect {
                    x: 1.0,
                    y: 2.0,
                    width: 3.0,
                    height: 4.0,
                },
                color: CoreColor::rgba(5, 6, 7, 8),
                thickness: 2.5,
            }),
            CoreDisplayCommand::DrawText(CoreDrawText {
                x: 10.0,
                y: 20.0,
                text: String::from("Apricus"),
                font_size: 16.0,
                color: CoreColor::rgb(9, 10, 11),
            }),
            CoreDisplayCommand::FillPath(CoreFillPath {
                points: vec![
                    CorePoint { x: 1.0, y: 2.0 },
                    CorePoint { x: 3.0, y: 4.0 },
                    CorePoint { x: 5.0, y: 6.0 },
                ],
                contours: vec![0],
                color: CoreColor::rgb(12, 13, 14),
            }),
            CoreDisplayCommand::DrawImage(CoreDrawImage {
                rect: CoreRect {
                    x: 1.0,
                    y: 2.0,
                    width: 3.0,
                    height: 4.0,
                },
                pixel_width: 1,
                pixel_height: 1,
                pixels: vec![255, 0, 0, 255],
            }),
        ]);

        assert_eq!(converted.commands.len(), 4);

        let border = &converted.commands[0];
        assert!(border.tag == DisplayCommandTag::DrawBorder);
        assert_eq!(border.draw_border.rect.x, 1.0);
        assert_eq!(border.draw_border.rect.height, 4.0);
        assert_eq!(border.draw_border.color.a, 8);
        assert_eq!(border.draw_border.thickness, 2.5);

        let text = &converted.commands[1];
        assert!(text.tag == DisplayCommandTag::DrawText);
        assert_eq!(text.draw_text.x, 10.0);
        assert_eq!(text.draw_text.y, 20.0);
        assert_eq!(text.draw_text.text, "Apricus");
        assert_eq!(text.draw_text.font_size, 16.0);
        assert_eq!(text.draw_text.color.b, 11);

        let path = &converted.commands[2];
        assert!(path.tag == DisplayCommandTag::FillPath);
        assert_eq!(path.fill_path.points.len(), 3);
        assert_eq!(path.fill_path.points[1].x, 3.0);
        assert_eq!(path.fill_path.contours, vec![0]);
        assert_eq!(path.fill_path.color.g, 13);

        let image = &converted.commands[3];
        assert!(image.tag == DisplayCommandTag::DrawImage);
        assert_eq!(image.draw_image.pixel_width, 1);
        assert_eq!(image.draw_image.pixels, vec![255, 0, 0, 255]);
    }

    #[test]
    fn render_html_draws_element_background_box() {
        let display_list = render_html(
            "<!doctype html><body style=\"margin: 0\"><div style=\"background-color: rgb(220, 40, 40); width: 100px; height: 50px; margin-left: 20px; margin-top: 30px;\"></div>",
            400,
            300,
            0.0,
            0.0,
        );
        let fill = display_list
            .commands
            .iter()
            .find(|command| {
                command.tag == DisplayCommandTag::FillRect
                    && command.fill_rect.color.r == 220
                    && command.fill_rect.color.g == 40
            })
            .expect("expected red background fill rect");
        assert_eq!(fill.fill_rect.rect.x, 20.0);
        assert_eq!(fill.fill_rect.rect.y, 30.0);
        assert_eq!(fill.fill_rect.rect.width, 100.0);
        assert_eq!(fill.fill_rect.rect.height, 50.0);
        assert_eq!(fill.fill_rect.color.a, 255);
    }

    #[test]
    fn render_html_scroll_offsets_commands() {
        let html = "<!doctype html><body style=\"margin: 0\"><div style=\"background-color: blue; width: 10px; height: 10px; margin-top: 50px\"></div>";
        let display_list = render_html(html, 200, 200, 0.0, 20.0);
        let fill = display_list
            .commands
            .iter()
            .find(|command| {
                command.tag == DisplayCommandTag::FillRect && command.fill_rect.color.b == 255
            })
            .expect("expected blue fill rect");
        assert_eq!(fill.fill_rect.rect.y, 30.0);
    }

    #[test]
    fn render_html_handles_empty_dimensions_and_deep_markup() {
        assert!(render_html("<p>x</p>", 0, 100, 0.0, 0.0).commands.is_empty());

        let html = format!("<!doctype html>{}", "<div>".repeat(4000));
        let display_list = render_html(&html, 200, 200, 0.0, 0.0);
        assert!(display_list.commands.len() <= 64);
    }

    #[test]
    fn viewport_hooks_are_reachable_through_ffi_functions() {
        let mut viewport = new_viewport_state(800, 600);

        viewport.on_resize(1024, 768);
        viewport.on_scroll(0.0, 32.5);

        assert_eq!(viewport.width(), 1024);
        assert_eq!(viewport.height(), 768);
        assert_eq!(viewport.scroll_x(), 0.0);
        assert_eq!(viewport.scroll_y(), 32.5);
    }

    #[test]
    fn page_state_runs_scripts_clicks_and_evaluates() {
        let html = "<!doctype html><body style=\"margin: 0\"><button id=\"b\" style=\"width: 80px; height: 30px\">Go</button><script>document.getElementById('b').addEventListener('click', function () { document.body.setAttribute('data-clicked', 'yes'); });</script></body>";
        let mut page = new_page(html, "", 200, 120);
        assert!(page.page_click(40.0, 15.0));
        assert!(page.page_dump_dom().contains("data-clicked"));
        assert_eq!(page.page_eval("6 * 7"), "42");
        assert!(page.page_render().commands.iter().any(|command| {
            command.tag == DisplayCommandTag::FillPath
        }));
        page.page_resize(300, 200);
        page.page_scroll(0.0, 10.0);
        assert!(!page.page_render().commands.is_empty());
        assert!(page.page_title().is_empty());
        assert!(page.page_describe().is_empty());
    }

    #[test]
    fn dumps_html_with_no_quirks_and_quirks_modes() {
        assert_eq!(
            dump_dom("<!doctype html><p>x"),
            "quirks-mode: no-quirks\n| <!DOCTYPE html>\n| <html>\n|   <head>\n|   <body>\n|     <p>\n|       \"x\""
        );
        assert_eq!(
            dump_dom("<p>x"),
            "quirks-mode: quirks\n| <html>\n|   <head>\n|   <body>\n|     <p>\n|       \"x\""
        );
    }
}
