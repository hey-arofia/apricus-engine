mod support;

use apricus_css::style::compute_document_styles;
use apricus_dom::{Document, NodeId, QuirksMode};
use apricus_html::parse_document;
use support::{
    assigned_array, assigned_strings, element_by_id, element_by_tag, read_wpt, set_element_text,
};

fn prepare(mode: QuirksMode) -> (Document, NodeId, NodeId, NodeId) {
    let body = "<style id=\"style\"></style><div id=\"target\"></div>";
    let markup = match mode {
        QuirksMode::Quirks => body.to_owned(),
        QuirksMode::NoQuirks => format!("<!DOCTYPE html>{body}"),
        QuirksMode::LimitedQuirks => format!(
            "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\" \"http://www.w3.org/TR/html4/loose.dtd\">{body}"
        ),
    };
    let document = parse_document(&markup, false);
    assert_eq!(document.quirks_mode, mode);
    let style = element_by_id(&document, "style");
    let target = element_by_id(&document, "target");
    (document, style, target, target)
}

fn prepare_pair(mode: QuirksMode) -> (Document, NodeId, NodeId, NodeId) {
    let body = "<style id=\"style\"></style><div id=\"test\"></div><div id=\"ref\"></div>";
    let markup = match mode {
        QuirksMode::Quirks => body.to_owned(),
        QuirksMode::NoQuirks => format!("<!DOCTYPE html>{body}"),
        QuirksMode::LimitedQuirks => format!(
            "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\" \"http://www.w3.org/TR/html4/loose.dtd\">{body}"
        ),
    };
    let document = parse_document(&markup, false);
    assert_eq!(document.quirks_mode, mode);
    let style = element_by_id(&document, "style");
    let test = element_by_id(&document, "test");
    let reference = element_by_id(&document, "ref");
    (document, style, test, reference)
}

fn clip_value(prop: &str, value: &str) -> String {
    if prop == "clip" {
        format!("rect(auto, auto, auto, {value})")
    } else {
        value.to_owned()
    }
}

#[test]
fn wpt_quirks_hashless_hex_color_fixtures() {
    let source = read_wpt("quirks/hashless-hex-color/support/common.js");
    let tests = assigned_array(&source, "var tests = [");
    let props = assigned_array(&source, "var props = [");
    let other_tests = assigned_array(&source, "var other_tests = [");
    assert!(tests.len() > 300);
    assert_eq!(props.len(), 7);
    assert_eq!(other_tests.len(), 8);
    for mode in [QuirksMode::Quirks, QuirksMode::NoQuirks, QuirksMode::LimitedQuirks] {
        let (mut document, style, test, reference) = prepare_pair(mode);
        for entry in &tests {
            let input = entry.string("input").expect("input");
            let quirk_ref = entry.string("q");
            let standard_ref = entry.string("s");
            let shorthand = entry.boolean("shorthand").unwrap_or(false);
            let reference_value = if mode == QuirksMode::Quirks {
                quirk_ref
            } else {
                standard_ref
            };
            let ref_text = reference_value.as_deref().unwrap_or("undefined");
            let mut test_declarations = String::new();
            let mut reference_declarations = String::new();
            let mut applicable = Vec::new();
            for prop_entry in &props {
                let prop = prop_entry.string("prop").expect("prop");
                let check = prop_entry.string("check").expect("check");
                let check_also = prop_entry.strings("check_also");
                if shorthand && check_also.is_empty() {
                    continue;
                }
                test_declarations.push_str(&format!("{prop}:{input};"));
                reference_declarations.push_str(&format!("{prop}:{ref_text};"));
                applicable.push((prop, check, check_also));
            }
            let css = format!(
                "#test{{{test_declarations}}}#ref{{{reference_declarations}}}"
            );
            set_element_text(&mut document, style, &css);
            let styles = compute_document_styles(&document);
            for (prop, check, check_also) in applicable {
                let actual = styles.property(test, &check);
                let expected = styles.property(reference, &check);
                assert_eq!(
                    actual, expected,
                    "mode={mode:?} prop={prop} check={check} input={input:?} ref={ref_text}"
                );
                for extra in &check_also {
                    let actual_extra = styles.property(test, extra);
                    let expected_extra = styles.property(reference, extra);
                    assert_eq!(
                        actual_extra, expected_extra,
                        "mode={mode:?} prop={prop} check={extra} input={input:?} ref={ref_text}"
                    );
                }
            }
        }
        if mode == QuirksMode::Quirks {
            for entry in &other_tests {
                let input = entry.string("input").expect("input");
                let prop = entry.string("prop").expect("prop");
                let css = format!("#test{{{input};}}");
                set_element_text(&mut document, style, &css);
                let styles = compute_document_styles(&document);
                assert_eq!(
                    styles.property(test, &prop),
                    styles.property(reference, &prop),
                    "excluded input={input:?} prop={prop}"
                );
            }
        }
    }
}

#[test]
fn wpt_quirks_unitless_length_fixtures() {
    let source = read_wpt("quirks/unitless-length/support/common.js");
    let tests = assigned_array(&source, "var tests = [");
    let props = assigned_array(&source, "var props = [");
    let other_tests = assigned_array(&source, "var other_tests = [");
    assert!(tests.len() > 40);
    assert_eq!(props.len(), 33);
    assert_eq!(other_tests.len(), 9);
    for mode in [QuirksMode::Quirks, QuirksMode::NoQuirks, QuirksMode::LimitedQuirks] {
        let (mut document, style, test, reference) = prepare_pair(mode);
        for entry in &tests {
            let input = entry.string("input").expect("input");
            let quirk_ref = entry.string("q");
            let standard_ref = entry.string("s");
            let shorthand = entry.boolean("shorthand").unwrap_or(false);
            let reference_value = if mode == QuirksMode::Quirks {
                quirk_ref
            } else {
                standard_ref
            };
            let ref_text = reference_value.as_deref().unwrap_or("undefined");
            let mut test_declarations = String::new();
            let mut reference_declarations = String::new();
            let mut applicable = Vec::new();
            for prop_entry in &props {
                let prop = prop_entry.string("prop").expect("prop");
                let check = prop_entry.string("check").expect("check");
                let check_also = prop_entry.strings("check_also");
                if shorthand && check_also.is_empty() {
                    continue;
                }
                let test_value = clip_value(&prop, &input);
                let ref_value = clip_value(&prop, ref_text);
                test_declarations.push_str(&format!("{prop}:{test_value};"));
                reference_declarations.push_str(&format!("{prop}:{ref_value};"));
                applicable.push((prop, check, check_also));
            }
            let css = format!(
                "#test{{border-style:solid;position:relative;{test_declarations}}}#ref{{border-style:solid;position:relative;{reference_declarations}}}"
            );
            set_element_text(&mut document, style, &css);
            let styles = compute_document_styles(&document);
            for (prop, check, check_also) in applicable {
                let actual = styles.property(test, &check);
                let expected = styles.property(reference, &check);
                assert_eq!(
                    actual, expected,
                    "mode={mode:?} prop={prop} check={check} input={input:?} ref={ref_text}"
                );
                for extra in &check_also {
                    assert_eq!(
                        styles.property(test, extra),
                        styles.property(reference, extra),
                        "mode={mode:?} prop={prop} check={extra} input={input:?} ref={ref_text}"
                    );
                }
            }
        }
        if mode == QuirksMode::Quirks {
            let (mut other_document, other_style, other_test, other_reference) = prepare_pair(mode);
            for entry in &other_tests {
                let input = entry.string("input").expect("input");
                let prop = entry.string("prop").expect("prop");
                let css = format!(
                    "#test{{position:relative;outline-style:solid;{input};}}#ref{{outline-style:solid;}}"
                );
                set_element_text(&mut other_document, other_style, &css);
                let styles = compute_document_styles(&other_document);
                assert_eq!(
                    styles.property(other_test, &prop),
                    styles.property(other_reference, &prop),
                    "excluded input={input:?} prop={prop}"
                );
            }
            let _ = (document, style, test, reference);
        }
    }
}

#[test]
fn wpt_quirks_unitless_length_style_declaration_exclusions() {
    let html_001 = read_wpt("quirks/unitless-length/excluded-properties-001.html");
    let properties_001 = assigned_strings(&html_001, "var properties = [");
    assert!(properties_001.len() > 50);
    let (mut document, _, target, _) = prepare(QuirksMode::Quirks);
    for property in &properties_001 {
        document.set_attribute(target, "style", "");
        let initial = compute_document_styles(&document).property(target, &property);
        assert!(!initial.is_empty(), "missing initial for {property}");
        let inline = format!("{property}: 567px; {property}: 1234");
        document.set_attribute(target, "style", &inline);
        let styles = compute_document_styles(&document);
        assert_eq!(
            styles.property(target, &property),
            "567px",
            "excluded quirky length accepted for {property}"
        );
    }
    let html_002 = read_wpt("quirks/unitless-length/excluded-properties-002.html");
    let properties_002 = assigned_strings(&html_002, "var properties = [");
    assert_eq!(properties_002.len(), 11);
    for property in &properties_002 {
        document.set_attribute(target, "style", "");
        let initial = compute_document_styles(&document).property(target, &property);
        assert!(!initial.is_empty(), "missing initial for {property}");
        document.set_attribute(target, "style", &format!("{property}: 1234"));
        let styles = compute_document_styles(&document);
        assert_eq!(
            styles.property(target, &property),
            initial,
            "excluded quirky length accepted for {property}"
        );
    }
    let html_003 = read_wpt("quirks/unitless-length/excluded-properties-003.html");
    let quirky_values = assigned_strings(&html_003, "const quirky_values = [");
    assert!(quirky_values.len() > 10);
    for value in &quirky_values {
        let inline = format!("inset: 5px 6px 7px 8px; inset: {value}");
        document.set_attribute(target, "style", &inline);
        let styles = compute_document_styles(&document);
        assert_eq!(
            styles.property(target, "inset"),
            "5px 6px 7px 8px",
            "inset accepted quirky length {value:?}"
        );
    }
}

#[test]
fn wpt_quirks_support_iframe_fixture_is_present() {
    let fixture = read_wpt("quirks/support/test-ref-iframe.js");
    assert!(fixture.contains("setupIframe"));
    assert!(element_by_tag(&parse_document("<div></div>", false), "div") != NodeId(0));
}

