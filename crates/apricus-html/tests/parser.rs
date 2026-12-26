use apricus_dom::{Document, Namespace, NodeId, NodeKind, QuirksMode};
use apricus_html::{parse_document, parse_fragment};

fn indent(depth: usize) -> String {
    let mut value = String::from("| ");
    for _ in 0..depth {
        value.push_str("  ");
    }
    value
}

fn dump_node(document: &Document, node: NodeId, depth: usize, lines: &mut Vec<String>) {
    let prefix = indent(depth);
    match document.kind(node) {
        Some(NodeKind::Element(element)) => {
            let name = document.resolve(element.name);
            let namespace_prefix = match element.namespace {
                Namespace::Svg => "svg ",
                Namespace::MathMl => "math ",
                _ => "",
            };
            lines.push(format!("{prefix}<{namespace_prefix}{name}>"));
            let mut attributes: Vec<(String, String)> = element
                .attributes
                .iter()
                .map(|attribute| {
                    let attr_name = format!(
                        "{}{}",
                        attribute.namespace.prefix(),
                        document.resolve(attribute.name)
                    );
                    (attr_name, attribute.value.clone())
                })
                .collect();
            attributes.sort_by(|left, right| left.0.encode_utf16().cmp(right.0.encode_utf16()));
            for (attr_name, value) in attributes {
                lines.push(format!("{}{}=\"{}\"", indent(depth + 1), attr_name, value));
            }
            if element.namespace == Namespace::Html && name == "template" {
                lines.push(format!("{}content", indent(depth + 1)));
                if let Some(contents) = element.template_contents {
                    for child in document.children(contents) {
                        dump_node(document, child, depth + 2, lines);
                    }
                }
            } else {
                for child in document.children(node) {
                    dump_node(document, child, depth + 1, lines);
                }
            }
        }
        Some(NodeKind::Text(text)) => lines.push(format!("{prefix}\"{text}\"")),
        Some(NodeKind::Comment(text)) => lines.push(format!("{prefix}<!-- {text} -->")),
        Some(NodeKind::DocumentType(doctype)) => {
            let name = doctype.name.as_deref().unwrap_or("");
            if doctype.public_id.is_empty() && doctype.system_id.is_empty() {
                lines.push(format!("{prefix}<!DOCTYPE {name}>"));
            } else {
                lines.push(format!(
                    "{prefix}<!DOCTYPE {name} \"{}\" \"{}\">",
                    doctype.public_id, doctype.system_id
                ));
            }
        }
        Some(NodeKind::ProcessingInstruction { target, data }) => {
            lines.push(format!("{prefix}<?{target} {data}?>"));
        }
        Some(NodeKind::Document | NodeKind::DocumentFragment) | None => {}
    }
}

fn document_dump(input: &str) -> String {
    let document = parse_document(input, false);
    let mut lines = Vec::new();
    for child in document.children(document.root()) {
        dump_node(&document, child, 0, &mut lines);
    }
    lines.join("\n")
}

fn fragment_dump(input: &str, namespace: Namespace, context: &str) -> String {
    let document = parse_fragment(input, namespace, context, false);
    let root_html = document
        .children(document.root())
        .find(|&node| document.is_html_element_named(node, "html"));
    let mut lines = Vec::new();
    if let Some(root) = root_html {
        for child in document.children(root) {
            dump_node(&document, child, 0, &mut lines);
        }
    }
    lines.join("\n")
}

#[test]
fn missing_doctype_switches_to_quirks() {
    assert_eq!(parse_document("", false).quirks_mode(), QuirksMode::Quirks);
    assert_eq!(
        parse_document("<html><body><p>x", false).quirks_mode(),
        QuirksMode::Quirks
    );
    assert_eq!(
        parse_document("plain text", false).quirks_mode(),
        QuirksMode::Quirks
    );
    assert_eq!(
        parse_document("<!DOCTYPE>", false).quirks_mode(),
        QuirksMode::Quirks
    );
    assert_eq!(
        parse_document("<!DOCTYPE nothtml>", false).quirks_mode(),
        QuirksMode::Quirks
    );
}

#[test]
fn html4_doctypes_switch_quirks_and_limited_quirks() {
    let transitional = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\"><p>x";
    let transitional_system = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\" \"http://www.w3.org/TR/html4/loose.dtd\"><p>x";
    let frameset = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Frameset//EN\"><p>x";
    let frameset_system = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Frameset//EN\" \"http://www.w3.org/TR/html4/frameset.dtd\"><p>x";
    let html40 = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.0 Transitional//EN\"><p>x";
    assert_eq!(
        parse_document(transitional, false).quirks_mode(),
        QuirksMode::Quirks
    );
    assert_eq!(
        parse_document(transitional_system, false).quirks_mode(),
        QuirksMode::LimitedQuirks
    );
    assert_eq!(
        parse_document(frameset, false).quirks_mode(),
        QuirksMode::Quirks
    );
    assert_eq!(
        parse_document(frameset_system, false).quirks_mode(),
        QuirksMode::LimitedQuirks
    );
    assert_eq!(
        parse_document(html40, false).quirks_mode(),
        QuirksMode::Quirks
    );
}

#[test]
fn quirky_and_limited_doctype_tables() {
    let xhtml_transitional = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">";
    let xhtml_frameset = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Frameset//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-frameset.dtd\">";
    let quirky_public = "<!DOCTYPE html PUBLIC \"html\">";
    let quirky_prefix = "<!DOCTYPE html PUBLIC \"-//W3O//DTD W3 HTML Strict 3.0//EN//\">";
    let quirky_system =
        "<!DOCTYPE html SYSTEM \"http://www.IBM.com/data/dtd/v11/ibmxhtml1-transitional.dtd\">";
    assert_eq!(
        parse_document(xhtml_transitional, false).quirks_mode(),
        QuirksMode::LimitedQuirks
    );
    assert_eq!(
        parse_document(xhtml_frameset, false).quirks_mode(),
        QuirksMode::LimitedQuirks
    );
    assert_eq!(
        parse_document(quirky_public, false).quirks_mode(),
        QuirksMode::Quirks
    );
    assert_eq!(
        parse_document(quirky_prefix, false).quirks_mode(),
        QuirksMode::Quirks
    );
    assert_eq!(
        parse_document(quirky_system, false).quirks_mode(),
        QuirksMode::Quirks
    );
}

#[test]
fn standards_doctypes_select_no_quirks() {
    for input in [
        "<!DOCTYPE html>",
        "<!DOCTYPE HTML>",
        "<!DOCTYPE html SYSTEM \"about:legacy-compat\">",
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01//EN\">",
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01//EN\" \"http://www.w3.org/TR/html4/strict.dtd\">",
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.0//EN\">",
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">",
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" \"http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd\">",
    ] {
        assert_eq!(
            parse_document(input, false).quirks_mode(),
            QuirksMode::NoQuirks,
            "input: {input}"
        );
    }
}

#[test]
fn simple_document_tree() {
    let input = "<!DOCTYPE html><html lang=\"en\"><head><title>Hi</title></head><body><p id=\"x\">Hello <b>world</b></p></body></html>";
    let expected = "| <!DOCTYPE html>\n| <html>\n|   lang=\"en\"\n|   <head>\n|     <title>\n|       \"Hi\"\n|   <body>\n|     <p>\n|       id=\"x\"\n|       \"Hello \"\n|       <b>\n|         \"world\"";
    assert_eq!(document_dump(input), expected);
}

#[test]
fn implied_elements_and_paragraph_closing() {
    let expected =
        "| <html>\n|   <head>\n|   <body>\n|     <p>\n|       \"one\"\n|     <p>\n|       \"two\"";
    assert_eq!(document_dump("<p>one<p>two"), expected);
}

#[test]
fn foster_parenting_for_table_content() {
    let expected = "| <html>\n|   <head>\n|   <body>\n|     \"abc\"\n|     <table>\n|       <tbody>\n|         <tr>\n|           <td>\n|             \"x\"";
    assert_eq!(document_dump("<table>abc<tr><td>x"), expected);
}

#[test]
fn adoption_agency_reconstructs_formatting() {
    let expected = "| <html>\n|   <head>\n|   <body>\n|     <p>\n|       <b>\n|         \"1\"\n|         <i>\n|           \"2\"\n|       <i>\n|         \"3\"";
    assert_eq!(document_dump("<p><b>1<i>2</b>3</i>"), expected);
}

#[test]
fn doctype_fields_and_comments_are_preserved() {
    let input = "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01//EN\" \"http://www.w3.org/TR/html4/strict.dtd\"><!--c--><p>x";
    let document = parse_document(input, false);
    assert_eq!(document.quirks_mode(), QuirksMode::NoQuirks);
    let doctype = document
        .children(document.root())
        .find(|&node| matches!(document.kind(node), Some(NodeKind::DocumentType(_))))
        .expect("doctype node");
    match document.kind(doctype) {
        Some(NodeKind::DocumentType(data)) => {
            assert_eq!(data.name.as_deref(), Some("html"));
            assert_eq!(data.public_id, "-//W3C//DTD HTML 4.01//EN");
            assert_eq!(data.system_id, "http://www.w3.org/TR/html4/strict.dtd");
        }
        _ => panic!("expected doctype"),
    }
    let comment = document
        .children(document.root())
        .find(|&node| matches!(document.kind(node), Some(NodeKind::Comment(_))))
        .expect("comment node");
    assert_eq!(
        document.kind(comment),
        Some(&NodeKind::Comment("c".to_string()))
    );
}

#[test]
fn textarea_rcdata_decodes_entities_and_drops_initial_newline() {
    let expected = "| <html>\n|   <head>\n|   <body>\n|     <textarea>\n|       \"&x\"";
    assert_eq!(document_dump("<textarea>\n&amp;x</textarea>"), expected);
}

#[test]
fn rawtext_elements_keep_markup_as_text() {
    let expected = "| <html>\n|   <head>\n|     <style>\n|       \"a<b{}\"\n|     <script>\n|       \"x<y\"\n|   <body>";
    assert_eq!(
        document_dump("<style>a<b{}</style><script>x<y</script>"),
        expected
    );
}

#[test]
fn scripting_flag_changes_noscript_parsing() {
    let scripted = parse_document("<body><noscript><p>x", true);
    let mut scripted_lines = Vec::new();
    for child in scripted.children(scripted.root()) {
        dump_node(&scripted, child, 0, &mut scripted_lines);
    }
    assert_eq!(
        scripted_lines.join("\n"),
        "| <html>\n|   <head>\n|   <body>\n|     <noscript>\n|       \"<p>x\""
    );
    let unscripted = parse_document("<body><noscript><p>x", false);
    let mut unscripted_lines = Vec::new();
    for child in unscripted.children(unscripted.root()) {
        dump_node(&unscripted, child, 0, &mut unscripted_lines);
    }
    assert_eq!(
        unscripted_lines.join("\n"),
        "| <html>\n|   <head>\n|   <body>\n|     <noscript>\n|       <p>\n|         \"x\""
    );
}

#[test]
fn fragment_table_context_inserts_implied_tbody() {
    let expected = "| <tbody>\n|   <tr>\n|     <td>\n|       \"x\"";
    assert_eq!(
        fragment_dump("<tr><td>x", Namespace::Html, "table"),
        expected
    );
}

#[test]
fn fragment_select_context_parses_options() {
    let expected = "| <option>\n|   \"a\"\n| <option>\n|   \"b\"";
    assert_eq!(
        fragment_dump("<option>a<option>b", Namespace::Html, "select"),
        expected
    );
}

#[test]
fn fragment_template_context_parses_template_contents() {
    let expected = "| <form>\n|   <form>";
    assert_eq!(
        fragment_dump("<form><form>", Namespace::Html, "template"),
        expected
    );
}

#[test]
fn fragment_foreign_context_uses_foreign_namespace() {
    let expected = "| <svg rect>\n|   <svg circle>";
    assert_eq!(
        fragment_dump("<rect><circle/>", Namespace::Svg, "svg"),
        expected
    );
}
