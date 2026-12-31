use apricus_css::style::compute_document_styles;
use apricus_css::value::ViewportSize;
use apricus_dom::{NodeId, NodeKind};
use apricus_html::parse_document;
use apricus_layout::{compute_layout, layout_document, BoxSizing, Display, LayoutBox, LayoutTree};

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "expected {expected}, got {actual}"
    );
}

fn viewport(width: f64, height: f64) -> ViewportSize {
    ViewportSize { width, height }
}

fn element_by_id(document: &apricus_dom::Document, id: &str) -> NodeId {
    document
        .descendants_inclusive(document.root())
        .find(|node| document.attribute(*node, "id") == Some(id))
        .expect("element with id")
}

fn layout_html(html: &str, width: f64, height: f64) -> (apricus_dom::Document, LayoutTree) {
    let document = parse_document(html, false);
    let styles = compute_document_styles(&document);
    let tree = compute_layout(&document, &styles, viewport(width, height));
    (document, tree)
}

#[test]
fn builds_formatting_tree_with_anonymous_blocks_and_table_wrappers() {
    let html = "<!doctype html><html><body><div id=container><span id=a>a</span><p id=p>b</p><span id=c>c</span></div><table id=t><tr><td id=cell>cell</td></tr></table><div id=hidden style=\"display:none\">hidden</div><div id=contents style=\"display:contents\"><span id=flattened>x</span></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let container = tree.find(element_by_id(&document, "container")).unwrap();
    assert!(matches!(container, LayoutBox::BlockNode(_)));
    assert_eq!(container.children().len(), 3);
    assert!(matches!(
        container.children()[0],
        LayoutBox::AnonymousBlock(_)
    ));
    assert!(matches!(container.children()[1], LayoutBox::BlockNode(_)));
    assert!(matches!(
        container.children()[2],
        LayoutBox::AnonymousBlock(_)
    ));
    assert_eq!(
        tree.find(element_by_id(&document, "a")).unwrap().node(),
        Some(element_by_id(&document, "a"))
    );
    assert_eq!(
        tree.find(element_by_id(&document, "a")).unwrap().display(),
        &Display::Inline
    );
    assert!(tree
        .find(element_by_id(&document, "p"))
        .unwrap()
        .is_block_level());
    let table = tree.find(element_by_id(&document, "t")).unwrap();
    assert!(matches!(table, LayoutBox::TableWrapper(_)));
    assert!(table.is_block_level());
    let cell = tree.find(element_by_id(&document, "cell")).unwrap();
    assert_eq!(cell.display(), &Display::TableCell);
    assert!(tree.find(element_by_id(&document, "hidden")).is_none());
    assert!(tree.find(element_by_id(&document, "contents")).is_none());
    assert!(tree.find(element_by_id(&document, "flattened")).is_some());
}

#[test]
fn inline_table_uses_table_wrapper_variant() {
    let html = "<!doctype html><html><body><div id=host><span id=t style=\"display:inline-table\"></span></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let table = tree.find(element_by_id(&document, "t")).unwrap();
    assert!(matches!(table, LayoutBox::TableWrapper(_)));
    assert!(table.is_inline_level());
    let host = tree.find(element_by_id(&document, "host")).unwrap();
    assert_eq!(host.children().len(), 1);
    assert!(matches!(host.children()[0], LayoutBox::TableWrapper(_)));
}

#[test]
fn lays_out_table_cells_in_columns_and_equal_height_rows() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; } #t { width: 300px; border-collapse: collapse; } td { margin: 0; padding: 5px; border: 0; } #a { width: 100px; height: 30px; }</style></head><body><table id=t><tr><td id=a>A</td><td id=b>B</td></tr><tr><td id=c>C</td><td id=d>D</td></tr></table></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let a = tree.find(element_by_id(&document, "a")).unwrap();
    let b = tree.find(element_by_id(&document, "b")).unwrap();
    let c = tree.find(element_by_id(&document, "c")).unwrap();
    let d = tree.find(element_by_id(&document, "d")).unwrap();
    assert_close(a.border_box().x, 0.0);
    assert_close(a.border_box().width, 110.0);
    assert_close(b.border_box().x, 110.0);
    assert_close(b.border_box().width, 190.0);
    assert_close(a.border_box().y, 0.0);
    assert_close(b.border_box().y, 0.0);
    assert_close(a.border_box().height, 40.0);
    assert_close(b.border_box().height, 40.0);
    assert_close(c.border_box().x, 0.0);
    assert_close(c.border_box().width, 150.0);
    assert_close(c.border_box().y, 40.0);
    assert_close(d.border_box().x, 150.0);
    assert_close(d.border_box().y, 40.0);
}

#[test]
fn table_row_inline_runs_become_anonymous_cells() {
    let html = "<!doctype html><html><head><style>#row{display:table-row}#cell{display:table-cell}</style></head><body><div id=row>Direct <span>inline</span><div id=cell>Cell</div></div></body></html>";
    let (document, tree) = layout_html(html, 300.0, 200.0);
    let row_id = element_by_id(&document, "row");
    let row = tree.find(row_id).unwrap();
    assert!(matches!(row.children()[0], LayoutBox::AnonymousBlock(_)));
    assert_eq!(row.children()[0].display(), &Display::TableCell);
    let direct_text = document
        .descendants(row_id)
        .find(|node| matches!(document.kind(*node), Some(NodeKind::Text(text)) if text.starts_with("Direct")))
        .unwrap();
    assert!(!tree.find(direct_text).unwrap().text_fragments().is_empty());
}

#[test]
fn table_cell_declared_width_keeps_margins_outside_the_border_box() {
    let html = "<!doctype html><html><head><style>*{margin:0}html,body{margin:0}#t{width:300px}td{padding:0;border:0}#a{width:100px;margin-left:20px;margin-right:10px}</style></head><body><table id=t><tr><td id=a>A</td><td id=b>B</td></tr></table></body></html>";
    let (document, tree) = layout_html(html, 300.0, 200.0);
    let a = tree.find(element_by_id(&document, "a")).unwrap();
    let b = tree.find(element_by_id(&document, "b")).unwrap();
    assert_close(a.border_box().x, 20.0);
    assert_close(a.border_box().width, 100.0);
    assert_close(b.border_box().x, 130.0);
}

#[test]
fn out_of_flow_table_cells_do_not_affect_row_allocation() {
    let html = "<!doctype html><html><head><style>*{margin:0}html,body{margin:0}#t{width:300px}td{padding:0;border:0}#a{width:100px;height:40px}#abs{position:absolute;width:500px;height:200px}</style></head><body><table id=t><tr><td id=a>A</td><td id=abs>Out</td><td id=b>B</td></tr></table></body></html>";
    let (document, tree) = layout_html(html, 300.0, 300.0);
    let a = tree.find(element_by_id(&document, "a")).unwrap();
    let b = tree.find(element_by_id(&document, "b")).unwrap();
    assert_close(b.border_box().x, a.border_box().width);
    assert_close(b.border_box().height, 40.0);
    assert!(tree.find(element_by_id(&document, "abs")).unwrap().border_box().height > 40.0);
}

#[test]
fn auto_table_cells_reserve_preferred_widths_and_quirks_stretch_border_boxes() {
    let html = "<html><head><style>*{margin:0}html,body{margin:0}#overflow{width:100px}#overflow td{white-space:nowrap;padding:0;border:0}#quirks td{padding:10px;border:2px solid black;box-sizing:content-box}#fixed{width:50px;height:60px}</style></head><body><table id=overflow><tr><td>averylongunbreakableword</td><td>anotherlongunbreakableword</td></tr></table><table id=quirks><tr><td id=fixed>Fixed</td><td id=stretched>Stretch</td></tr></table></body></html>";
    let (document, tree) = layout_html(html, 300.0, 300.0);
    let overflow = tree.find(element_by_id(&document, "overflow")).unwrap();
    let overflow_row = overflow
        .children()
        .iter()
        .flat_map(|child| child.children())
        .find(|child| child.display() == &Display::TableRow)
        .unwrap();
    let allocated = overflow_row
        .children()
        .iter()
        .map(|cell| cell.border_box().width)
        .sum::<f64>();
    assert!(allocated > 100.0);
    let fixed = tree.find(element_by_id(&document, "fixed")).unwrap();
    let stretched = tree.find(element_by_id(&document, "stretched")).unwrap();
    assert_close(stretched.border_box().height, fixed.border_box().height);
}

#[test]
fn nested_box_geometry_respects_content_box_and_border_box_sizing() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; padding: 0; border: 0; } #outer { width: 400px; height: 300px; padding: 20px; border: 10px solid black; box-sizing: content-box; } #inner { width: 100px; height: 50px; padding: 5px; border: 2px solid black; box-sizing: border-box; }</style></head><body><div id=outer><div id=inner></div></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let outer = tree.find(element_by_id(&document, "outer")).unwrap();
    let inner = tree.find(element_by_id(&document, "inner")).unwrap();
    assert_close(outer.border_box().width, 460.0);
    assert_close(outer.border_box().height, 360.0);
    assert_close(outer.content_box().x, 30.0);
    assert_close(outer.content_box().y, 30.0);
    assert_close(outer.content_box().width, 400.0);
    assert_close(outer.content_box().height, 300.0);
    assert_close(outer.padding_box().width, 440.0);
    assert_close(outer.padding_box().height, 340.0);
    assert_close(outer.margin_box().width, 460.0);
    assert_close(inner.border_box().width, 100.0);
    assert_close(inner.border_box().height, 50.0);
    assert_close(inner.border_box().x, 30.0);
    assert_close(inner.border_box().y, 30.0);
    assert_close(inner.content_box().width, 86.0);
    assert_close(inner.content_box().height, 36.0);
    assert_close(inner.content_box().x, 37.0);
    assert_close(inner.content_box().y, 37.0);
    assert_close(inner.padding_box().x, 32.0);
    assert_close(inner.padding_box().y, 32.0);
    assert_close(inner.padding_box().width, 96.0);
    assert_close(inner.padding_box().height, 46.0);
    assert_eq!(
        BoxSizing::parse(&inner.style().get_property("box-sizing")),
        BoxSizing::BorderBox
    );
}

#[test]
fn resolves_auto_horizontal_margins_and_percentage_padding() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; } #center { width: 200px; margin-left: auto; margin-right: auto; padding: 10px 5%; } #right { width: 100px; margin-left: auto; } #left { width: 100px; margin-right: auto; }</style></head><body><div id=center></div><div id=right></div><div id=left></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let center = tree.find(element_by_id(&document, "center")).unwrap();
    assert_close(center.border_box().x, 260.0);
    assert_close(center.border_box().width, 280.0);
    assert_close(center.content_box().x, 300.0);
    assert_close(center.used_margins().left, 260.0);
    assert_close(center.used_margins().right, 260.0);
    assert_close(center.margin_box().x, 0.0);
    assert_close(center.margin_box().width, 800.0);
    assert_close(center.used_paddings().left, 40.0);
    assert_close(center.used_paddings().top, 10.0);
    let right = tree.find(element_by_id(&document, "right")).unwrap();
    assert_close(right.border_box().x, 700.0);
    assert_close(right.used_margins().left, 700.0);
    assert_close(right.used_margins().right, 0.0);
    let left = tree.find(element_by_id(&document, "left")).unwrap();
    assert_close(left.border_box().x, 0.0);
    assert_close(left.used_margins().right, 700.0);
}

#[test]
fn collapses_adjacent_sibling_margins_including_negative_values() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; } .block { height: 50px; } #a { margin-bottom: 30px; } #b { margin-top: 20px; } #c { margin-top: -10px; } #d { margin-top: -20px; }</style></head><body><div id=a class=block></div><div id=b class=block></div><div id=c class=block></div><div id=d class=block></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let a = tree.find(element_by_id(&document, "a")).unwrap();
    let b = tree.find(element_by_id(&document, "b")).unwrap();
    let c = tree.find(element_by_id(&document, "c")).unwrap();
    let d = tree.find(element_by_id(&document, "d")).unwrap();
    assert_close(a.border_box().y, 0.0);
    assert_close(b.border_box().y, 80.0);
    assert_close(c.border_box().y, 120.0);
    assert_close(d.border_box().y, 150.0);
}

#[test]
fn collapses_parent_and_first_child_margins() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; } #parent { margin-top: 10px; } #child { margin-top: 30px; height: 20px; } #bordered { border-top: 5px solid black; } #bordered-child { margin-top: 30px; height: 20px; }</style></head><body><div id=parent><div id=child></div></div><div id=bordered><div id=bordered-child></div></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let parent = tree.find(element_by_id(&document, "parent")).unwrap();
    let child = tree.find(element_by_id(&document, "child")).unwrap();
    let bordered = tree.find(element_by_id(&document, "bordered")).unwrap();
    let bordered_child = tree
        .find(element_by_id(&document, "bordered-child"))
        .unwrap();
    assert_close(parent.border_box().y, 30.0);
    assert_close(child.border_box().y, 30.0);
    assert_close(parent.used_margins().top, 30.0);
    assert_close(parent.margin_box().y, 0.0);
    assert_close(parent.content_box().height, 20.0);
    assert_close(bordered.border_box().y, 50.0);
    assert_close(bordered_child.border_box().y, 85.0);
    assert_close(bordered.used_margins().top, 0.0);
}

#[test]
fn collapses_parent_and_last_child_bottom_margins() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; } #parent { margin-bottom: 10px; } #child { height: 20px; margin-bottom: 30px; } #padded { padding-bottom: 5px; } #padded-child { height: 20px; margin-bottom: 30px; }</style></head><body><div id=parent><div id=child></div></div><div id=padded><div id=padded-child></div></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let parent = tree.find(element_by_id(&document, "parent")).unwrap();
    let child = tree.find(element_by_id(&document, "child")).unwrap();
    let padded = tree.find(element_by_id(&document, "padded")).unwrap();
    let padded_child = tree.find(element_by_id(&document, "padded-child")).unwrap();
    assert_close(parent.content_box().height, 20.0);
    assert_close(parent.used_margins().bottom, 30.0);
    assert_close(parent.margin_box().height, 50.0);
    assert_close(child.border_box().y, parent.border_box().y);
    assert_close(padded.border_box().y, 50.0);
    assert_close(padded.content_box().height, 50.0);
    assert_close(padded.padding_box().height, 55.0);
    assert_close(padded_child.border_box().y, 50.0);
}

#[test]
fn empty_block_margins_collapse_through_between_siblings() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; } #a { height: 20px; margin-bottom: 10px; } #empty { margin-top: 20px; margin-bottom: 30px; } #b { height: 20px; margin-top: 15px; }</style></head><body><div id=a></div><div id=empty></div><div id=b></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let a = tree.find(element_by_id(&document, "a")).unwrap();
    let empty = tree.find(element_by_id(&document, "empty")).unwrap();
    let b = tree.find(element_by_id(&document, "b")).unwrap();
    assert_close(a.border_box().y, 0.0);
    assert_close(empty.border_box().height, 0.0);
    assert_close(b.border_box().y, 50.0);
}

#[test]
fn quirks_percentage_height_walks_through_auto_height_ancestors_to_viewport() {
    let quirks_html = "<html><head><style>* { margin: 0; } html, body, #auto { margin: 0; padding: 0; } #percent { height: 50%; }</style></head><body><div id=auto><div id=percent></div></div></body></html>";
    let (document, tree) = layout_html(quirks_html, 800.0, 600.0);
    let percent = tree.find(element_by_id(&document, "percent")).unwrap();
    assert_close(percent.content_box().height, 300.0);
    let standards_html = format!("<!doctype html>{quirks_html}");
    let (standard_document, standard_tree) = layout_html(&standards_html, 800.0, 600.0);
    let standard_percent = standard_tree
        .find(element_by_id(&standard_document, "percent"))
        .unwrap();
    assert_close(standard_percent.content_box().height, 0.0);
}

#[test]
fn quirks_percentage_height_stops_at_definite_ancestor_and_supports_auto_ancestor_chain() {
    let html = "<html><head><style>* { margin: 0; } #outer { height: 200px; } #auto1 { } #auto2 { } #percent { height: 50%; } html, body { margin: 0; }</style></head><body><div id=outer><div id=auto1><div id=auto2><div id=percent></div></div></div></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let percent = tree.find(element_by_id(&document, "percent")).unwrap();
    assert_close(percent.content_box().height, 100.0);
}

#[test]
fn percentage_height_resolves_through_definite_html_and_body_heights() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html { height: 100%; } body { height: 100%; } #half { height: 50%; }</style></head><body><div id=half></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let html_node = document
        .children(document.root())
        .find(|node| document.is_html_element_named(*node, "html"))
        .unwrap();
    let body_node = document
        .descendants_inclusive(html_node)
        .find(|node| document.is_html_element_named(*node, "body"))
        .unwrap();
    let html_box = tree.find(html_node).unwrap();
    let body_box = tree.find(body_node).unwrap();
    let half = tree.find(element_by_id(&document, "half")).unwrap();
    assert_close(html_box.content_box().height, 600.0);
    assert_close(body_box.content_box().height, 600.0);
    assert_close(half.content_box().height, 300.0);
}

#[test]
fn form_controls_use_quirks_and_standards_box_sizing_rules() {
    let body = "<html><head><style>* { margin: 0; } html, body { margin: 0; } input, textarea { width: 100px; height: 40px; padding: 10px; border: 2px solid black; }</style></head><body><input id=text><textarea id=area></textarea><input id=image type=image><select id=select></select><button id=button></button></body></html>";
    let (document, tree) = layout_html(body, 800.0, 600.0);
    let text = tree.find(element_by_id(&document, "text")).unwrap();
    assert_eq!(text.style().get_property("box-sizing"), "border-box");
    assert_close(text.border_box().width, 100.0);
    assert_close(text.border_box().height, 40.0);
    assert_close(text.content_box().width, 76.0);
    assert_close(text.content_box().height, 16.0);
    let area = tree.find(element_by_id(&document, "area")).unwrap();
    assert_eq!(area.style().get_property("box-sizing"), "border-box");
    assert_close(area.content_box().width, 76.0);
    let image = tree.find(element_by_id(&document, "image")).unwrap();
    assert_eq!(image.style().get_property("box-sizing"), "content-box");
    assert_close(image.border_box().width, 124.0);
    assert_close(image.border_box().height, 64.0);
    let select = tree.find(element_by_id(&document, "select")).unwrap();
    assert_eq!(select.style().get_property("box-sizing"), "border-box");
    let button = tree.find(element_by_id(&document, "button")).unwrap();
    assert_eq!(button.style().get_property("box-sizing"), "border-box");
    let standards = format!("<!doctype html>{body}");
    let (standard_document, standard_tree) = layout_html(&standards, 800.0, 600.0);
    let standard_text = standard_tree
        .find(element_by_id(&standard_document, "text"))
        .unwrap();
    assert_eq!(
        standard_text.style().get_property("box-sizing"),
        "content-box"
    );
    assert_close(standard_text.border_box().width, 124.0);
    assert_close(standard_text.border_box().height, 64.0);
    let standard_select = standard_tree
        .find(element_by_id(&standard_document, "select"))
        .unwrap();
    assert_eq!(
        standard_select.style().get_property("box-sizing"),
        "border-box"
    );
}

#[test]
fn table_cell_height_box_sizing_quirk_applies_only_to_height_in_quirks() {
    let quirks_html = "<html><head><style>* { margin: 0; } html, body { margin: 0; } #cell { display: table-cell; width: 100px; height: 80px; padding: 10px; border: 2px solid black; box-sizing: content-box; }</style></head><body><table><tr><td id=cell></td></tr></table></body></html>";
    let (document, tree) = layout_html(quirks_html, 800.0, 600.0);
    let cell = tree.find(element_by_id(&document, "cell")).unwrap();
    assert_close(cell.content_box().width, 100.0);
    assert_close(cell.border_box().width, 124.0);
    assert_close(cell.content_box().height, 56.0);
    assert_close(cell.border_box().height, 80.0);
    let standards_html = format!("<!doctype html>{quirks_html}");
    let (standard_document, standard_tree) = layout_html(&standards_html, 800.0, 600.0);
    let standard_cell = standard_tree
        .find(element_by_id(&standard_document, "cell"))
        .unwrap();
    assert_close(standard_cell.content_box().width, 100.0);
    assert_close(standard_cell.border_box().width, 124.0);
    assert_close(standard_cell.content_box().height, 80.0);
    assert_close(standard_cell.border_box().height, 104.0);
}

#[test]
fn min_max_constraints_and_inline_layout_produce_expected_boxes() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; } #box { width: 50px; min-width: 120px; max-width: 100px; height: 20px; min-height: 40px; } #line { width: 100px; height: 60px; padding: 10px; border: 2px solid black; box-sizing: content-box; } #line-text { line-height: 20px; }</style></head><body><div id=box></div><div id=line><span id=line-text>hello world</span></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let box_node = tree.find(element_by_id(&document, "box")).unwrap();
    assert_close(box_node.content_box().width, 120.0);
    assert_close(box_node.content_box().height, 40.0);
    let line = tree.find(element_by_id(&document, "line")).unwrap();
    assert_close(line.content_box().width, 100.0);
    assert_close(line.content_box().height, 60.0);
    let text = tree.find(element_by_id(&document, "line-text")).unwrap();
    assert_close(text.content_box().height, 20.0);
    assert!(text.content_box().width > 0.0);
}

#[test]
fn layout_document_and_viewport_helpers_work() {
    let document = parse_document(
        "<!doctype html><html><head><style>html, body { margin: 0; } #box { width: 25%; height: 50%; }</style></head><body><div id=box></div></body></html>",
        false,
    );
    let tree = layout_document_with_viewport_for_test(&document);
    let box_node = tree.find(element_by_id(&document, "box")).unwrap();
    assert_close(box_node.content_box().width, 200.0);
    let default_tree = layout_document(&document);
    assert!(default_tree.root().is_some());
    assert_eq!(default_tree.iter().count(), default_tree.boxes().len());
}

fn layout_document_with_viewport_for_test(document: &apricus_dom::Document) -> LayoutTree {
    apricus_layout::layout_document_with_viewport(document, viewport(800.0, 600.0))
}

#[test]
fn border_box_sizing_and_percentage_vertical_padding_resolve_against_width() {
    let html = "<!doctype html><html><head><style>* { margin: 0; } html, body { margin: 0; } #box { box-sizing: border-box; width: 200px; height: 100px; padding: 5%; border: 5px solid black; } #auto { box-sizing: border-box; height: 50px; padding: 10px; border: 2px solid black; }</style></head><body><div id=box></div><div id=auto></div></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let box_node = tree.find(element_by_id(&document, "box")).unwrap();
    assert_close(box_node.border_box().width, 200.0);
    assert_close(box_node.border_box().height, 100.0);
    assert_close(box_node.padding_box().width, 190.0);
    assert_close(box_node.padding_box().height, 90.0);
    assert_close(box_node.content_box().width, 110.0);
    assert_close(box_node.content_box().height, 10.0);
    assert_close(box_node.content_box().x, 45.0);
    assert_close(box_node.content_box().y, 45.0);
    assert_close(box_node.used_paddings().top, 40.0);
    let auto = tree.find(element_by_id(&document, "auto")).unwrap();
    assert_close(auto.border_box().width, 800.0);
    assert_close(auto.border_box().height, 50.0);
    assert_close(auto.content_box().width, 776.0);
    assert_close(auto.content_box().height, 26.0);
}

#[test]
fn quirks_percentage_height_stops_at_absolute_and_table_boundaries() {
    let html = "<html><head><style>* { margin: 0; } html, body { margin: 0; } #abs { position: absolute; } #abs-child { height: 50%; } #cell { display: table-cell; height: 50%; }</style></head><body><div id=abs><div id=abs-child></div></div><table><tr><td id=cell></td></tr></table></body></html>";
    let (document, tree) = layout_html(html, 800.0, 600.0);
    let abs_child = tree.find(element_by_id(&document, "abs-child")).unwrap();
    assert_close(abs_child.content_box().height, 0.0);
    let cell = tree.find(element_by_id(&document, "cell")).unwrap();
    assert_close(cell.content_box().height, 0.0);
}
