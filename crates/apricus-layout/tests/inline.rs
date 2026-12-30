use apricus_css::style::compute_document_styles;
use apricus_css::value::ViewportSize;
use apricus_dom::{Document, NodeId, NodeKind};
use apricus_html::parse_document;
use apricus_layout::{
    compute_layout_with_fonts, layout_document_with_fonts, FontDatabase, FontRequest, FontStyle,
    LayoutTree,
};

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-4,
        "expected {expected}, got {actual}"
    );
}

fn fixture_fonts() -> FontDatabase {
    let mut fonts = FontDatabase::empty();
    let regular = include_bytes!("fixtures/ApricusTest-Regular.ttf");
    let bold = include_bytes!("fixtures/ApricusTest-Bold.ttf");
    let italic = include_bytes!("fixtures/ApricusTest-Italic.ttf");
    fonts
        .add_face_with_metadata(regular, "Apricus Test", 400, FontStyle::Normal)
        .expect("regular fixture");
    fonts
        .add_face_with_metadata(bold, "Apricus Test", 700, FontStyle::Normal)
        .expect("bold fixture");
    fonts
        .add_face_with_metadata(italic, "Apricus Test", 400, FontStyle::Italic)
        .expect("italic fixture");
    fonts
}

fn request(font_size: f64) -> FontRequest<'static> {
    FontRequest {
        family: "Apricus Test",
        weight: 400,
        style: FontStyle::Normal,
        font_size,
        letter_spacing: 0.0,
        word_spacing: 0.0,
    }
}

fn shape_width(fonts: &FontDatabase, text: &str, font_size: f64) -> f64 {
    fonts.shape(text, &request(font_size)).width
}

fn element_by_id(document: &Document, id: &str) -> NodeId {
    document
        .descendants_inclusive(document.root())
        .find(|node| document.attribute(*node, "id") == Some(id))
        .expect("element with id")
}

fn text_node(document: &Document, element: NodeId) -> NodeId {
    document
        .children(element)
        .find(|node| matches!(document.kind(*node), Some(NodeKind::Text(_))))
        .expect("text child")
}

fn layout_document(html: &str, width: f64, fonts: &FontDatabase) -> (Document, LayoutTree) {
    let document = parse_document(html, false);
    let tree = layout_document_with_fonts(
        &document,
        ViewportSize {
            width,
            height: 600.0,
        },
        fonts,
    );
    (document, tree)
}

fn layout_with_styles(html: &str, width: f64, fonts: &FontDatabase) -> (Document, LayoutTree) {
    let document = parse_document(html, false);
    let styles = compute_document_styles(&document);
    let tree = compute_layout_with_fonts(
        &document,
        &styles,
        ViewportSize {
            width,
            height: 600.0,
        },
        fonts,
    );
    (document, tree)
}

#[test]
fn shapes_ligatures_kerning_spacing_and_metrics() {
    let fonts = fixture_fonts();
    let base = request(100.0);
    let a = fonts.shape("A", &base);
    let v = fonts.shape("V", &base);
    let av = fonts.shape("AV", &base);
    assert_close(a.width, 65.0);
    assert_close(av.width, fonts.shape("AV", &base).width);
    assert!(av.glyphs.len() == 2);
    assert!(
        av.width < a.width + v.width - 0.01,
        "expected kerning between A and V: {} vs {}",
        av.width,
        a.width + v.width
    );
    let ligature = fonts.shape("fi", &base);
    assert_eq!(
        ligature.glyphs.len(),
        1,
        "fi should form one ligature glyph"
    );
    let metrics = fonts.metrics_for(&base).expect("metrics");
    assert_close(metrics.ascent, 80.0);
    assert_close(metrics.descent, 20.0);
    assert_close(
        metrics.line_height(),
        metrics.ascent + metrics.descent + metrics.leading,
    );

    let spaced = FontRequest {
        letter_spacing: 2.0,
        word_spacing: 5.0,
        ..base
    };
    let plain = fonts.shape("A A", &base);
    let spaced_run = fonts.shape("A A", &spaced);
    assert_close(spaced_run.width, plain.width + 3.0 * 2.0 + 5.0);
    assert_eq!(spaced_run.glyphs.len(), 3);
}

#[test]
fn selects_weight_style_faces_deterministically() {
    let fonts = fixture_fonts();
    let regular = fonts.select_face(&request(20.0)).expect("regular");
    let bold = fonts
        .select_face(&FontRequest {
            weight: 700,
            ..request(20.0)
        })
        .expect("bold");
    let italic = fonts
        .select_face(&FontRequest {
            style: FontStyle::Italic,
            ..request(20.0)
        })
        .expect("italic");
    let missing = fonts
        .select_face(&FontRequest {
            family: "Missing Family",
            weight: 700,
            ..request(20.0)
        })
        .expect("fallback");

    let faces: Vec<_> = fonts.faces().collect();
    assert_eq!(faces[regular].weight, 400);
    assert_eq!(faces[regular].style, FontStyle::Normal);
    assert_eq!(faces[bold].weight, 700);
    assert_eq!(faces[italic].style, FontStyle::Italic);
    assert_eq!(missing, bold);
    let regular_width = fonts.shape("A", &request(20.0)).width;
    let bold_width = fonts
        .shape(
            "A",
            &FontRequest {
                weight: 700,
                ..request(20.0)
            },
        )
        .width;
    assert!(bold_width > regular_width);

    let empty = FontDatabase::empty();
    let fallback = empty.shape("A", &request(20.0));
    assert!(fallback.width > 0.0);
    assert_eq!(fallback.glyphs.len(), 1);
}

#[test]
fn falls_back_per_character_across_family_list() {
    let mut fonts = FontDatabase::empty();
    let subset = include_bytes!("fixtures/ApricusTest-Subset.ttf");
    let regular = include_bytes!("fixtures/ApricusTest-Regular.ttf");
    fonts
        .add_face_with_metadata(subset, "Apricus Subset", 400, FontStyle::Normal)
        .expect("subset fixture");
    fonts
        .add_face_with_metadata(regular, "Apricus Test", 400, FontStyle::Normal)
        .expect("regular fixture");
    let run = fonts.shape(
        "AB",
        &FontRequest {
            family: "Apricus Subset, Apricus Test",
            ..request(20.0)
        },
    );
    assert_eq!(run.glyphs.len(), 2);
    assert_eq!(run.glyphs[0].face, 0);
    assert_eq!(run.glyphs[1].face, 1);
    assert_ne!(run.glyphs[0].glyph_id, run.glyphs[1].glyph_id);
    let regular_a = fonts.shape(
        "A",
        &FontRequest {
            family: "Apricus Test",
            ..request(20.0)
        },
    );
    assert_close(run.glyphs[0].advance, regular_a.width);
    assert!(run.glyphs[1].advance > 0.0);
}

#[test]
fn shapes_text_runs_and_populates_text_fragments() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 30px; width: 400px; }
    </style></head><body><div id=p>AV fi</div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let p = element_by_id(&document, "p");
    let text = text_node(&document, p);
    let text_box = tree.find(text).expect("text box");
    assert_eq!(text_box.text_fragments().len(), 1);
    let fragment = &text_box.text_fragments()[0];
    assert_eq!(fragment.line, 0);
    assert_close(fragment.ascent, 16.0);
    assert_close(fragment.descent, 4.0);
    assert!(fragment.glyphs.len() < "AV fi".chars().count());
    let first = &fragment.glyphs[0];
    let last = fragment.glyphs.last().unwrap();
    assert!(last.x > first.x);
    assert_close(fragment.baseline, first.y);
    let expected_width = fonts.shape("AV fi", &request(20.0)).width;
    assert_close(fragment.rect.width, expected_width);
    assert_close(fragment.rect.height, 20.0);
    let p_box = tree.find(p).unwrap();
    assert_close(p_box.content_box().height, 30.0);
}

#[test]
fn applies_letter_and_word_spacing_in_text_layout_and_shrink_to_fit() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 30px; width: 400px; letter-spacing: 2px; word-spacing: 5px; }
        #ib { display: inline-block; letter-spacing: 2px; word-spacing: 5px; }
    </style></head><body><div id=p><span id=ib>A A</span></div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let text = text_node(&document, element_by_id(&document, "ib"));
    let expected_request = FontRequest {
        letter_spacing: 2.0,
        word_spacing: 5.0,
        ..request(20.0)
    };
    let expected_width = fonts.shape("A A", &expected_request).width;
    let fragment = &tree.find(text).unwrap().text_fragments()[0];
    assert_close(fragment.rect.width, expected_width);
    let inline_block = tree.find(element_by_id(&document, "ib")).unwrap();
    assert_close(inline_block.content_box().width, expected_width);
}

#[test]
fn collapses_whitespace_and_inherits_white_space() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 20px; width: 400px; white-space: pre; }
        #normal { font-family: "Apricus Test"; font-size: 20px; line-height: 20px; width: 400px; }
        #inner { white-space: normal; }
    </style></head><body><div id=p><span id=pre>  a   b  </span></div><div id=normal><span id=inner>  c
        d  </span></div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let pre_text = text_node(&document, element_by_id(&document, "pre"));
    let pre_fragment = &tree.find(pre_text).unwrap().text_fragments()[0];
    let expected_pre = shape_width(&fonts, "  a   b  ", 20.0);
    assert_close(pre_fragment.rect.width, expected_pre);

    let inner_node = element_by_id(&document, "inner");
    let styles = compute_document_styles(&document);
    assert_eq!(
        styles.get(inner_node).unwrap().get_property("white-space"),
        "normal"
    );
    let inner_text = text_node(&document, inner_node);
    let inner_fragment = &tree.find(inner_text).unwrap().text_fragments()[0];
    let expected_inner = shape_width(&fonts, "c d", 20.0);
    assert_close(inner_fragment.rect.width, expected_inner);

    let pre_line = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 20px; width: 400px; white-space: pre-line; }
    </style></head><body><div id=p>  a   b
        c  d  </div></body></html>"#;
    let (pre_line_document, pre_line_tree) = layout_document(pre_line, 800.0, &fonts);
    let pre_line_text = text_node(&pre_line_document, element_by_id(&pre_line_document, "p"));
    let pre_line_fragments = pre_line_tree.find(pre_line_text).unwrap().text_fragments();
    assert_eq!(pre_line_fragments.len(), 2);
    assert_close(
        pre_line_fragments[0].rect.width,
        shape_width(&fonts, "a b", 20.0),
    );
    assert_close(
        pre_line_fragments[1].rect.width,
        shape_width(&fonts, "c d", 20.0),
    );
    assert_eq!(pre_line_fragments[0].line, 0);
    assert_eq!(pre_line_fragments[1].line, 1);
}

#[test]
fn wraps_at_uax_break_opportunities_and_trims_line_end_space() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 30px; width: 80px; }
    </style></head><body><div id=p>alpha beta-gamma</div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let p = element_by_id(&document, "p");
    let text = text_node(&document, p);
    let fragments = tree.find(text).unwrap().text_fragments();
    assert!(fragments.len() >= 2, "expected wrapped lines");
    let p_box = tree.find(p).unwrap();
    assert!(p_box.content_box().height >= 60.0);

    let line_widths: Vec<f64> = fragments
        .iter()
        .map(|fragment| fragment.rect.width)
        .collect();
    for width in &line_widths {
        assert!(*width <= 80.0 + 1e-4, "line overflowed: {width}");
    }
    let lines: Vec<usize> = fragments.iter().map(|fragment| fragment.line).collect();
    assert!(lines.windows(2).all(|pair| pair[1] > pair[0]));

    let nowrap = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 20px; width: 40px; white-space: nowrap; }
    </style></head><body><div id=p>alpha beta</div></body></html>"#;
    let (nowrap_document, nowrap_tree) = layout_document(nowrap, 800.0, &fonts);
    let nowrap_text = text_node(&nowrap_document, element_by_id(&nowrap_document, "p"));
    assert_eq!(
        nowrap_tree
            .find(nowrap_text)
            .unwrap()
            .text_fragments()
            .len(),
        1
    );
}

#[test]
fn splits_inline_boxes_into_fragments_across_wrapped_lines() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 30px; width: 80px; }
        #s { margin: 0 3px; padding: 0 4px; border: 2px solid black; }
    </style></head><body><div id=p><span id=s>hello world</span></div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let span = tree.find(element_by_id(&document, "s")).unwrap();
    let fragments = span.fragments();
    assert_eq!(fragments.len(), 2);
    assert!(fragments[0].start);
    assert!(!fragments[0].end);
    assert!(!fragments[1].start);
    assert!(fragments[1].end);
    assert_eq!(fragments[0].line, 0);
    assert_eq!(fragments[1].line, 1);

    let first = &fragments[0];
    assert_close(first.geometry.content_box.x, 9.0);
    assert_close(first.geometry.border_box.x, 3.0);
    assert_close(first.geometry.margin_box.x, 0.0);
    let hello_width = shape_width(&fonts, "hello", 20.0);
    assert_close(first.geometry.content_box.width, hello_width);
    assert_close(first.geometry.content_box.height, 30.0);
    assert_close(first.geometry.padding_box.width, hello_width + 4.0);
    assert_close(first.geometry.border_box.width, hello_width + 6.0);
    assert_close(first.geometry.margin_box.width, hello_width + 9.0);

    let second = &fragments[1];
    let world_width = shape_width(&fonts, "world", 20.0);
    assert_close(second.geometry.content_box.x, 0.0);
    assert_close(second.geometry.content_box.width, world_width);
    assert_close(second.geometry.border_box.x, 0.0);
    assert_close(second.geometry.padding_box.width, world_width + 4.0);
    assert_close(second.geometry.border_box.width, world_width + 6.0);
    assert_close(second.geometry.margin_box.width, world_width + 9.0);
    assert_close(second.geometry.content_box.y, 30.0);
    assert_close(span.content_box().height, 60.0);

    let text = text_node(&document, element_by_id(&document, "s"));
    let text_fragments = tree.find(text).unwrap().text_fragments();
    assert_eq!(text_fragments.len(), 2);
    assert_close(text_fragments[0].rect.x, 9.0);
    assert_close(text_fragments[1].rect.x, 0.0);
}

#[test]
fn lays_out_nested_inline_geometry_with_translation() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 20px; width: 400px; }
        #outer { padding-left: 5px; border-left: 2px solid black; }
        #inner { padding-left: 3px; border-left: 1px solid black; }
    </style></head><body><div id=p><span id=outer>ab<span id=inner>cd</span>ef</span></div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let outer = tree.find(element_by_id(&document, "outer")).unwrap();
    let inner = tree.find(element_by_id(&document, "inner")).unwrap();
    let abs_width = shape_width(&fonts, "ab", 20.0);
    let cd_width = shape_width(&fonts, "cd", 20.0);
    assert_eq!(outer.fragments().len(), 1);
    assert_eq!(inner.fragments().len(), 1);
    assert_close(outer.fragments()[0].geometry.content_box.x, 7.0);
    assert_close(
        inner.fragments()[0].geometry.content_box.x,
        7.0 + abs_width + 4.0,
    );
    assert_close(inner.fragments()[0].geometry.content_box.width, cd_width);
    assert_close(
        outer.fragments()[0].geometry.content_box.width,
        shape_width(&fonts, "abcdef", 20.0) + 4.0,
    );
}

#[test]
fn positions_inline_blocks_with_shrink_to_fit_and_translated_content() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 30px; width: 300px; }
        #ib { display: inline-block; margin: 4px 6px; padding: 5px; border: 2px solid black; }
    </style></head><body><div id=p><span id=ib>hi</span>tail</div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let p = tree.find(element_by_id(&document, "p")).unwrap();
    let ib = tree.find(element_by_id(&document, "ib")).unwrap();
    let text_width = shape_width(&fonts, "hi", 20.0);
    assert_close(ib.content_box().width, text_width);
    assert_close(ib.border_box().width, text_width + 14.0);
    assert_close(ib.margin_box().width, text_width + 26.0);
    assert_close(ib.margin_box().x, 0.0);
    assert_close(ib.margin_box().y, 0.0);
    assert_close(ib.border_box().x, 6.0);
    assert_close(ib.border_box().y, 4.0);
    assert_close(p.content_box().width, 300.0);

    let ib_text = text_node(&document, element_by_id(&document, "ib"));
    let text_box = tree.find(ib_text).unwrap();
    let fragment = &text_box.text_fragments()[0];
    assert_close(fragment.rect.x, ib.content_box().x);
    assert_close(fragment.baseline, ib.content_box().y + 21.0);
}

#[test]
fn applies_text_align_to_wrapped_lines() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 30px; width: 70px; text-align: center; }
    </style></head><body><div id=p>hello world</div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let p = element_by_id(&document, "p");
    let text = text_node(&document, p);
    let fragments = tree.find(text).unwrap().text_fragments();
    assert_eq!(fragments.len(), 2);
    let hello_width = shape_width(&fonts, "hello", 20.0);
    let world_width = shape_width(&fonts, "world", 20.0);
    assert_close(fragments[0].rect.x, (70.0 - hello_width) / 2.0);
    assert_close(fragments[1].rect.x, (70.0 - world_width) / 2.0);

    let right = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 30px; width: 70px; text-align: right; }
    </style></head><body><div id=p>hello world</div></body></html>"#;
    let (right_document, right_tree) = layout_document(right, 800.0, &fonts);
    let right_text = text_node(&right_document, element_by_id(&right_document, "p"));
    let right_fragments = right_tree.find(right_text).unwrap().text_fragments();
    assert_close(right_fragments[0].rect.x, 70.0 - hello_width);
    assert_close(right_fragments[1].rect.x, 70.0 - world_width);

    let justify = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 30px; width: 50px; text-align: justify; }
    </style></head><body><div id=p>aa bb cc</div></body></html>"#;
    let (justify_document, justify_tree) = layout_document(justify, 800.0, &fonts);
    let justify_text = text_node(&justify_document, element_by_id(&justify_document, "p"));
    let justify_fragments = justify_tree.find(justify_text).unwrap().text_fragments();
    assert_eq!(justify_fragments.len(), 2);
    assert_close(justify_fragments[0].rect.x, 0.0);
    assert_close(justify_fragments[0].rect.width, 50.0);
    let space = shape_width(&fonts, " ", 20.0);
    assert_close(
        justify_fragments[0].glyphs[3].x - justify_fragments[0].glyphs[2].x,
        space + 5.0,
    );
    assert_close(justify_fragments[0].glyphs[2].advance, space + 5.0);
    assert_close(justify_fragments[1].rect.x, 0.0);
    assert_close(
        justify_fragments[1].rect.width,
        shape_width(&fonts, "cc", 20.0),
    );
}

#[test]
fn applies_vertical_align_values_and_lengths() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 40px; width: 600px; }
        .s { line-height: 20px; }
    </style></head><body><div id=p><span id=base class=s>A</span><span id=up class=s style="vertical-align: 8px">A</span><span id=sub class=s style="vertical-align: sub">A</span><span id=super class=s style="vertical-align: super">A</span><span id=pct class=s style="vertical-align: 50%">A</span><span id=middle class=s style="vertical-align: middle">A</span><span id=top class=s style="vertical-align: top">A</span><span id=bottom class=s style="vertical-align: bottom">A</span></div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let baseline = |id: &str| {
        let span = element_by_id(&document, id);
        let text = text_node(&document, span);
        tree.find(text).unwrap().text_fragments()[0].baseline
    };
    let base = baseline("base");
    assert_close(baseline("up"), base - 8.0);
    assert_close(baseline("sub"), base + 4.0);
    assert_close(baseline("super"), base - 8.0);
    assert_close(baseline("pct"), base - 10.0);
    assert_close(baseline("middle"), base + 1.0);

    let top_box = tree
        .find(text_node(&document, element_by_id(&document, "top")))
        .unwrap();
    let bottom_box = tree
        .find(text_node(&document, element_by_id(&document, "bottom")))
        .unwrap();
    assert_close(top_box.text_fragments()[0].baseline, 16.0);
    assert_close(bottom_box.text_fragments()[0].baseline, 36.0);

    let baseline_box = tree
        .find(text_node(&document, element_by_id(&document, "base")))
        .unwrap();
    let content_y = tree
        .find(element_by_id(&document, "p"))
        .unwrap()
        .content_box()
        .y;
    assert_close(top_box.text_fragments()[0].rect.y - content_y, 0.0);
    assert_close(
        bottom_box.text_fragments()[0].rect.y + bottom_box.text_fragments()[0].rect.height
            - content_y,
        40.0,
    );
    assert_close(baseline_box.text_fragments()[0].baseline, content_y + 26.0);
}

#[test]
fn applies_text_top_and_text_bottom_alignment() {
    let fonts = fixture_fonts();
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 40px; line-height: 40px; width: 400px; }
        .s { font-size: 20px; line-height: 20px; }
    </style></head><body><div id=p><span id=text-top class=s style="vertical-align: text-top">A</span><span id=text-bottom class=s style="vertical-align: text-bottom">A</span></div></body></html>"#;
    let (document, tree) = layout_document(html, 800.0, &fonts);
    let top = tree
        .find(text_node(&document, element_by_id(&document, "text-top")))
        .unwrap();
    let bottom = tree
        .find(text_node(
            &document,
            element_by_id(&document, "text-bottom"),
        ))
        .unwrap();
    assert_close(top.text_fragments()[0].rect.y, 0.0);
    assert_close(bottom.text_fragments()[0].rect.y + 20.0, 40.0);
}

#[test]
fn empty_inline_line_height_quirk_applies_in_quirks_and_limited_quirks() {
    let fonts = fixture_fonts();
    let style = r#"<style>
        html, body { margin: 0; }
        #p { font-family: "Apricus Test"; font-size: 20px; line-height: 20px; }
        #empty { line-height: 60px; }
        #padded { line-height: 60px; padding: 0 1px; }
        #margined { line-height: 60px; margin: 0 1px; }
        #bordered { line-height: 60px; border-left: 1px solid black; }
    </style>"#;
    let body = r#"<body>
        <div id=p><span id=empty>   </span></div>
        <div id=padded-host><span id=padded></span></div>
        <div id=margined-host><span id=margined></span></div>
        <div id=bordered-host><span id=bordered></span></div>
    </body>"#;

    let standards = format!("<!doctype html><html><head>{style}</head>{body}</html>");
    let (doc, tree) = layout_with_styles(&standards, 800.0, &fonts);
    let p = tree.find(element_by_id(&doc, "p")).unwrap();
    assert_close(p.content_box().height, 60.0);
    for id in ["padded", "margined", "bordered"] {
        let host = tree
            .find(element_by_id(&doc, &format!("{id}-host")))
            .unwrap();
        assert_close(host.content_box().height, 60.0);
    }

    let quirks = format!("<html><head>{style}</head>{body}</html>");
    let (doc, tree) = layout_document(&quirks, 800.0, &fonts);
    assert_eq!(tree.quirks_mode, apricus_dom::QuirksMode::Quirks);
    let p = tree.find(element_by_id(&doc, "p")).unwrap();
    assert_close(p.content_box().height, 20.0);
    for id in ["padded", "margined", "bordered"] {
        let host = tree
            .find(element_by_id(&doc, &format!("{id}-host")))
            .unwrap();
        assert_close(host.content_box().height, 60.0);
    }

    let limited = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">";
    let limited = format!("{limited}<html><head>{style}</head>{body}</html>");
    let (doc, tree) = layout_document(&limited, 800.0, &fonts);
    assert_eq!(tree.quirks_mode, apricus_dom::QuirksMode::LimitedQuirks);
    let p = tree.find(element_by_id(&doc, "p")).unwrap();
    assert_close(p.content_box().height, 20.0);
    for id in ["padded", "margined", "bordered"] {
        let host = tree
            .find(element_by_id(&doc, &format!("{id}-host")))
            .unwrap();
        assert_close(host.content_box().height, 60.0);
    }
}
