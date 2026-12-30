use apricus_core::{Color, DisplayCommand};
use apricus_css::value::ViewportSize;
use apricus_html::parse_document;
use apricus_layout::{layout_document_with_fonts, paint_tree, FontDatabase, FontStyle};

fn fixture_fonts() -> FontDatabase {
    let mut fonts = FontDatabase::empty();
    let regular = include_bytes!("fixtures/ApricusTest-Regular.ttf");
    fonts
        .add_face_with_metadata(regular, "Apricus Test", 400, FontStyle::Normal)
        .expect("regular fixture");
    fonts
}

#[test]
fn paints_background_border_and_glyph_paths() {
    let html = "<!doctype html><body style=\"margin: 0\"><div style=\"margin: 10px; width: 100px; height: 40px; background-color: rgb(10, 20, 30); border: 2px solid rgb(200, 100, 50); color: rgb(1, 2, 3); font-family: 'Apricus Test'; font-size: 20px;\">Hello</div>";
    let document = parse_document(html, false);
    let fonts = fixture_fonts();
    let tree = layout_document_with_fonts(
        &document,
        ViewportSize {
            width: 400.0,
            height: 300.0,
        },
        &fonts,
    );
    let commands = paint_tree(&tree, &fonts);

    let background = commands
        .iter()
        .find_map(|command| match command {
            DisplayCommand::FillRect(fill) if fill.color == Color::rgb(10, 20, 30) => {
                Some(fill.rect)
            }
            _ => None,
        })
        .expect("background fill");
    assert_eq!(background.x, 10.0);
    assert_eq!(background.y, 10.0);
    assert_eq!(background.width, 104.0);
    assert_eq!(background.height, 44.0);

    let border = commands
        .iter()
        .find_map(|command| match command {
            DisplayCommand::FillRect(fill) if fill.color == Color::rgb(200, 100, 50) => {
                Some(fill.rect)
            }
            _ => None,
        })
        .expect("border fill");
    assert_eq!(border.x, 10.0);
    assert_eq!(border.y, 10.0);
    assert_eq!(border.width, 104.0);
    assert_eq!(border.height, 2.0);

    let glyphs: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            DisplayCommand::FillPath(path) if path.color == Color::rgb(1, 2, 3) => Some(path),
            _ => None,
        })
        .collect();
    assert!(!glyphs.is_empty(), "expected glyph paths for text");
    for glyph in &glyphs {
        assert!(glyph.points.len() >= 3);
        assert_eq!(glyph.contours.first(), Some(&0));
        for point in &glyph.points {
            assert!(point.x >= 10.0 && point.x <= 114.0);
            assert!(point.y >= 10.0 && point.y <= 54.0);
        }
    }
}

#[test]
fn skips_hidden_elements_and_applies_scroll() {
    let html = "<!doctype html><body style=\"margin: 0\"><div style=\"width: 10px; height: 10px; background-color: green\"></div><div style=\"visibility: hidden; width: 10px; height: 10px; background-color: green\"></div><div style=\"width: 10px; height: 10px; background-color: red\"></div>";
    let document = parse_document(html, false);
    let fonts = fixture_fonts();
    let tree = layout_document_with_fonts(
        &document,
        ViewportSize {
            width: 100.0,
            height: 100.0,
        },
        &fonts,
    );
    let commands = apricus_layout::paint_tree_with_scroll(&tree, &fonts, 0.0, 15.0);
    let green = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                DisplayCommand::FillRect(fill) if fill.color == Color::rgb(0, 128, 0)
            )
        })
        .count();
    assert_eq!(green, 1);
    let red = commands
        .iter()
        .find_map(|command| match command {
            DisplayCommand::FillRect(fill) if fill.color == Color::rgb(255, 0, 0) => {
                Some(fill.rect)
            }
            _ => None,
        })
        .expect("red box");
    assert_eq!(red.y, 5.0);
}
