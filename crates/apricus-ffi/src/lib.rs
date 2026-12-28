mod viewport;

use apricus_core::{
    Color as CoreColor, DisplayCommand as CoreDisplayCommand,
    DisplayList as CoreDisplayList, DrawBorder as CoreDrawBorder, DrawText as CoreDrawText,
    FillRect as CoreFillRect, Rect as CoreRect,
};

pub use viewport::ViewportState;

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

    enum DisplayCommandTag {
        FillRect,
        DrawBorder,
        DrawText,
    }

    struct DisplayCommand {
        tag: DisplayCommandTag,
        fill_rect: FillRect,
        draw_border: DrawBorder,
        draw_text: DrawText,
    }

    struct DisplayList {
        commands: Vec<DisplayCommand>,
    }

    extern "Rust" {
        type ViewportState;

        fn render_stub() -> DisplayList;
        fn dump_dom(html: &str) -> String;
        fn new_viewport_state(width: u32, height: u32) -> Box<ViewportState>;
        fn on_resize(&mut self, width: u32, height: u32);
        fn on_scroll(&mut self, delta_x: f32, delta_y: f32);
        fn width(&self) -> u32;
        fn height(&self) -> u32;
        fn scroll_x(&self) -> f32;
        fn scroll_y(&self) -> f32;
    }
}

pub use ffi::{
    Color, DisplayCommand, DisplayCommandTag, DisplayList, DrawBorder, DrawText, FillRect, Rect,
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

fn empty_command(tag: DisplayCommandTag) -> DisplayCommand {
    DisplayCommand {
        tag,
        fill_rect: FillRect {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
            color: Color {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            },
        },
        draw_border: DrawBorder {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
            color: Color {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            },
            thickness: 0.0,
        },
        draw_text: DrawText {
            x: 0.0,
            y: 0.0,
            text: String::new(),
            font_size: 0.0,
            color: Color {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            },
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
    }

    converted
}

fn convert_display_list(display_list: CoreDisplayList) -> DisplayList {
    DisplayList {
        commands: display_list.into_iter().map(convert_command).collect(),
    }
}

pub fn render_stub() -> DisplayList {
    convert_display_list(apricus_core::render_stub())
}

pub fn dump_dom(html: &str) -> String {
    let document = apricus_html::parse_document(html, false);
    apricus_dom::dump_tree(&document)
}

pub fn new_viewport_state(width: u32, height: u32) -> Box<ViewportState> {
    Box::new(ViewportState::new(width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_encodes_hardcoded_rectangle_in_tagged_union() {
        let display_list = render_stub();

        assert_eq!(display_list.commands.len(), 1);

        let command = &display_list.commands[0];
        assert!(command.tag == DisplayCommandTag::FillRect);
        assert_eq!(command.fill_rect.rect.x, 100.0);
        assert_eq!(command.fill_rect.rect.y, 100.0);
        assert_eq!(command.fill_rect.rect.width, 600.0);
        assert_eq!(command.fill_rect.rect.height, 400.0);
        assert_eq!(command.fill_rect.color.r, 251);
        assert_eq!(command.fill_rect.color.g, 146);
        assert_eq!(command.fill_rect.color.b, 60);
        assert_eq!(command.fill_rect.color.a, 255);
    }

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
        ]);

        assert_eq!(converted.commands.len(), 2);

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
