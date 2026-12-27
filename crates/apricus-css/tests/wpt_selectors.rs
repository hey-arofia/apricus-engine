mod support;

use apricus_css::selector::{matches_selector, query_selector_all};
use apricus_css::style::compute_document_styles;
use apricus_dom::{Document, Namespace, NodeId, NodeKind, QuirksMode};
use apricus_html::parse_document;
use support::{assigned_array, element_by_id, read_wpt, JsValue};

fn query_selector(document: &Document, root: NodeId, selector: &str) -> Option<NodeId> {
    query_selector_all(document, root, selector)
        .ok()
        .and_then(|matches| matches.into_iter().next())
}

fn assert_matches(document: &Document, element: NodeId, selector: &str, expected: bool) {
    let actual = matches_selector(document, element, selector)
        .unwrap_or_else(|error| panic!("selector {selector:?} failed to parse: {error}"));
    assert_eq!(actual, expected, "matches({selector:?})");
}

fn assert_subtree_checks(document: &Document, element: NodeId, root: NodeId, selectors: &[(String, bool)]) {
    for (selector, expected) in selectors {
        assert_matches(document, element, selector, *expected);
        if let Some(query_root) = doc_scope(root) {
            let first = query_selector(document, query_root, selector);
            assert_eq!(
                first == Some(element),
                *expected,
                "querySelector({selector:?})"
            );
            let all = query_selector_all(document, query_root, selector)
                .unwrap_or_else(|error| panic!("querySelectorAll({selector:?}) failed: {error}"));
            assert_eq!(
                !all.is_empty() && all[0] == element,
                *expected,
                "querySelectorAll({selector:?})"
            );
        }
    }
}

fn doc_scope(root: NodeId) -> Option<NodeId> {
    Some(root)
}

#[test]
fn wpt_selectors_is_where_pseudo_classes() {
    let html = read_wpt("css/selectors/is-where-pseudo-classes.html");
    let document = parse_document(&html, false);
    let styles = compute_document_styles(&document);
    let expected = [
        ("a", "rgb(0, 128, 0)"),
        ("b", "rgb(0, 0, 255)"),
        ("c", "rgb(0, 128, 0)"),
        ("d", "rgb(0, 0, 255)"),
        ("e", "rgb(0, 0, 0)"),
        ("f", "rgb(0, 0, 255)"),
    ];
    for (id, color) in expected {
        let element = element_by_id(&document, id);
        assert_eq!(
            styles.property(element, "color"),
            color,
            "button #{id} color"
        );
    }
}

#[test]
fn wpt_selectors_selector_specificity() {
    let html = read_wpt("css/selectors/selector-specificity.html");
    let mut document = parse_document(&html, false);
    let target = element_by_id(&document, "div");

    for class in ["foo", "foo bar", "qux", "foo bar qux", "foo bar baz qux"] {
        document.set_attribute(target, "class", class);
        let styles = compute_document_styles(&document);
        let font_size = styles.property(target, "font-size");
        let font_style = styles.property(target, "font-style");
        match class {
            "foo" => {
                assert_eq!(font_size, "32px", ".foo font-size");
                assert_eq!(font_style, "normal");
            }
            "foo bar" => {
                assert_eq!(font_size, "12px", ".foo.bar font-size");
                assert_eq!(font_style, "normal");
            }
            "qux" => {
                assert_eq!(font_size, "24px", ":is(.qux) font-size");
                assert_eq!(font_style, "italic", ":is(.qux) font-style");
            }
            "foo bar qux" => {
                assert_eq!(font_size, "12px", ":where() font-size");
                assert_eq!(font_style, "italic", ":where() font-style");
            }
            "foo bar baz qux" => {
                assert_eq!(font_size, "36px", "!important font-size");
                assert_eq!(font_style, "italic", "!important font-style");
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn wpt_selectors_child_indexed_pseudo_classes() {
    let source = read_wpt("css/selectors/child-indexed-pseudo-class.html");
    let arrays = assigned_array(&source, "var rootOfSubtreeSelectors = [");
    let selectors: Vec<(String, bool)> = arrays
        .iter()
        .filter_map(|entry| match entry {
            JsValue::Array(items) if items.len() == 2 => {
                let selector = match &items[0] {
                    JsValue::Str(value) => Some(value.clone()),
                    _ => None,
                };
                let expected = match &items[1] {
                    JsValue::Bool(value) => Some(*value),
                    _ => None,
                };
                selector.zip(expected)
            }
            _ => None,
        })
        .collect();
    assert_eq!(selectors.len(), 19);

    let mut document = parse_document("<!doctype html><html><head></head><body><div></div></body></html>", false);
    let document_element = match document.kind(document.root()) {
        Some(NodeKind::Document) => document
            .descendants_inclusive(document.root())
            .find(|node| matches!(document.kind(*node), Some(NodeKind::Element(_)))),
        _ => None,
    }
    .expect("document element");
    assert_subtree_checks(&document, document_element, document.root(), &selectors);

    let detached = document.create_html_element("div");
    for (selector, expected) in &selectors {
        assert_matches(&document, detached, selector, *expected);
    }
    assert!(query_selector_all(&document, document.root(), ":first-child")
        .expect("query")
        .contains(&document_element));

    let mut fragment_document = parse_document("<!doctype html><html><head></head><body></body></html>", false);
    let fragment = fragment_document.create_document_fragment();
    let in_fragment = fragment_document.create_html_element("div");
    fragment_document.append_child(fragment, in_fragment);
    assert_subtree_checks(&fragment_document, in_fragment, fragment, &selectors);
}

fn no_quirks_document_with_div(attributes: &[(&str, &str)]) -> (Document, NodeId) {
    let mut document = parse_document("<!doctype html><html><head></head><body><div id=\"container\"></div></body></html>", false);
    let container = element_by_id(&document, "container");
    let element = document.create_html_element("div");
    for (name, value) in attributes {
        document.set_attribute(element, name, value);
    }
    document.append_child(container, element);
    (document, element)
}

fn quirks_document_with_div(attributes: &[(&str, &str)]) -> (Document, NodeId) {
    let mut document = parse_document("<html><head></head><body></body></html>", false);
    assert_eq!(document.quirks_mode, QuirksMode::Quirks);
    let body = document
        .descendants_inclusive(document.root())
        .find(|node| document.is_html_element_named(*node, "body"))
        .expect("body");
    let element = document.create_html_element("div");
    for (name, value) in attributes {
        document.set_attribute(element, name, value);
    }
    document.append_child(body, element);
    (document, element)
}

#[test]
fn wpt_quirks_class_and_id_matching_after_adoption() {
    let _source = read_wpt("quirks/class-and-id-matching-after-adoption.html");

    let (document, element) = no_quirks_document_with_div(&[("class", "Foo"), ("id", "Bar")]);
    assert_matches(&document, element, ".Foo", true);
    assert_matches(&document, element, ".foo", false);
    assert_matches(&document, element, "#Bar", true);
    assert_matches(&document, element, "#bar", false);
    let container = element_by_id(&document, "container");
    let found = query_selector_all(&document, container, ".Foo").expect("query");
    assert_eq!(found, vec![element]);
    assert!(query_selector_all(&document, container, ".foo")
        .expect("query")
        .is_empty());

    let (id_document, id_element) = no_quirks_document_with_div(&[("id", "Bar")]);
    assert_matches(&id_document, id_element, "#Bar", true);
    assert_matches(&id_document, id_element, "#bar", false);

    let (changed_document, changed_element) =
        no_quirks_document_with_div(&[("class", "bar")]);
    assert_matches(&changed_document, changed_element, ".bar", true);
    assert_matches(&changed_document, changed_element, ".BAR", false);

    let (quirks_document, quirks_element) =
        quirks_document_with_div(&[("class", "Foo"), ("id", "Bar")]);
    assert_matches(&quirks_document, quirks_element, ".foo", true);
    assert_matches(&quirks_document, quirks_element, "#bar", true);
    assert_matches(&quirks_document, quirks_element, "#BAR", true);

    let (mut svg_document, _) = quirks_document_with_div(&[]);
    let svg = svg_document.create_element("svg", Namespace::Svg);
    let rect = svg_document.create_element("rect", Namespace::Svg);
    svg_document.set_attribute(rect, "class", "Foo");
    svg_document.append_child(svg, rect);
    let body = svg_document
        .descendants_inclusive(svg_document.root())
        .find(|node| svg_document.is_html_element_named(*node, "body"))
        .expect("body");
    svg_document.append_child(body, svg);
    assert_matches(&svg_document, rect, ".foo", true);
    svg_document.set_quirks_mode(QuirksMode::NoQuirks);
    assert_matches(&svg_document, rect, ".Foo", true);
    assert_matches(&svg_document, rect, ".foo", false);

    let (mut toggled_document, toggled_element) =
        quirks_document_with_div(&[("class", "Foo")]);
    assert_matches(&toggled_document, toggled_element, ".foo", true);
    toggled_document.set_quirks_mode(QuirksMode::NoQuirks);
    assert_matches(&toggled_document, toggled_element, ".foo", false);
    assert_matches(&toggled_document, toggled_element, ".Foo", true);
    toggled_document.set_quirks_mode(QuirksMode::Quirks);
    assert_matches(&toggled_document, toggled_element, ".foo", true);

    let mut quirks_pair_document = parse_document("<html><head></head><body></body></html>", false);
    let body = quirks_pair_document
        .descendants_inclusive(quirks_pair_document.root())
        .find(|node| quirks_pair_document.is_html_element_named(*node, "body"))
        .expect("body");
    let first = quirks_pair_document.create_html_element("span");
    let second = quirks_pair_document.create_html_element("span");
    quirks_pair_document.set_attribute(first, "class", "Foo");
    quirks_pair_document.set_attribute(second, "class", "Foo");
    quirks_pair_document.append_child(body, first);
    quirks_pair_document.append_child(body, second);
    let (moved_document, moved_element) = no_quirks_document_with_div(&[("class", "Foo")]);
    assert_matches(&moved_document, moved_element, ".foo", false);
    assert_matches(&quirks_pair_document, second, ".foo", true);
    assert_eq!(
        query_selector(&quirks_pair_document, quirks_pair_document.root(), ".foo"),
        Some(first)
    );
    assert_eq!(
        query_selector(&quirks_pair_document, quirks_pair_document.root(), "span:nth-child(2)"),
        Some(second)
    );

    let (lower_document, lower_element) =
        no_quirks_document_with_div(&[("class", "foo bar-baz item2")]);
    assert_matches(&lower_document, lower_element, ".foo.bar-baz.item2", true);
    assert_matches(&lower_document, lower_element, ".FOO", false);
}
