use crate::{Document, Namespace, NodeId, NodeKind, QuirksMode};

fn indent(depth: usize) -> String {
    format!("| {}", "  ".repeat(depth))
}

fn escape(value: &str) -> String {
    value.chars().flat_map(char::escape_debug).collect()
}

fn push_line(output: &mut String, line: &str) {
    if !output.is_empty() {
        output.push('\n');
    }
    output.push_str(line);
}

pub fn dump_tree(document: &Document) -> String {
    let quirks_mode = match document.quirks_mode() {
        QuirksMode::NoQuirks => "no-quirks",
        QuirksMode::Quirks => "quirks",
        QuirksMode::LimitedQuirks => "limited-quirks",
    };
    let mut output = format!("quirks-mode: {quirks_mode}");
    let mut stack: Vec<(NodeId, usize)> = document
        .children(document.root())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|node| (node, 0))
        .collect();

    while let Some((node, depth)) = stack.pop() {
        let prefix = indent(depth);
        match document.kind(node) {
            Some(NodeKind::Element(element)) => {
                let name = document.resolve(element.name);
                let element_prefix = element.namespace.element_prefix();
                push_line(&mut output, &format!("{prefix}<{element_prefix}{name}>"));

                let mut attributes: Vec<(String, String)> = element
                    .attributes
                    .iter()
                    .map(|attribute| {
                        (
                            format!(
                                "{}{}",
                                attribute.namespace.prefix(),
                                document.resolve(attribute.name)
                            ),
                            attribute.value.clone(),
                        )
                    })
                    .collect();
                attributes.sort_by(|left, right| left.0.encode_utf16().cmp(right.0.encode_utf16()));
                for (name, value) in attributes {
                    push_line(
                        &mut output,
                        &format!("{}{}=\"{}\"", indent(depth + 1), name, escape(&value)),
                    );
                }

                let children = if element.namespace == Namespace::Html && name == "template" {
                    push_line(&mut output, &format!("{}content", indent(depth + 1)));
                    element
                        .template_contents
                        .into_iter()
                        .flat_map(|contents| document.children(contents))
                        .map(|child| (child, depth + 2))
                        .collect::<Vec<_>>()
                } else {
                    document
                        .children(node)
                        .map(|child| (child, depth + 1))
                        .collect()
                };
                stack.extend(children.into_iter().rev());
            }
            Some(NodeKind::Text(text)) => {
                push_line(&mut output, &format!("{prefix}\"{}\"", escape(text)));
            }
            Some(NodeKind::Comment(text)) => {
                push_line(&mut output, &format!("{prefix}<!-- {text} -->"));
            }
            Some(NodeKind::DocumentType(doctype)) => {
                let name = doctype.name.as_deref().unwrap_or("");
                if doctype.public_id.is_empty() && doctype.system_id.is_empty() {
                    push_line(&mut output, &format!("{prefix}<!DOCTYPE {name}>"));
                } else {
                    push_line(
                        &mut output,
                        &format!(
                            "{prefix}<!DOCTYPE {name} \"{}\" \"{}\">",
                            escape(&doctype.public_id),
                            escape(&doctype.system_id)
                        ),
                    );
                }
            }
            Some(NodeKind::ProcessingInstruction { target, data }) => {
                push_line(
                    &mut output,
                    &format!("{prefix}<?{target} {}?>", escape(data)),
                );
            }
            Some(NodeKind::Document | NodeKind::DocumentFragment) | None => {}
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attribute, Doctype};

    #[test]
    fn dumps_nested_elements_void_elements_attributes_and_escaping() {
        let mut document = Document::new();
        let paragraph = document.create_html_element("p");
        let bold = document.create_html_element("b");
        let br = document.create_html_element("br");
        document.set_attribute(paragraph, "z", "quote\"\\\n");
        document.set_attribute(paragraph, "a", "&");
        let text = document.create_text("Hi\n\"");
        let bold_text = document.create_text("there");
        document.append_child(document.root(), paragraph);
        document.append_child(paragraph, text);
        document.append_child(paragraph, bold);
        document.append_child(bold, bold_text);
        document.append_child(paragraph, br);

        let expected = concat!(
            "quirks-mode: no-quirks\n",
            "| <p>\n",
            "|   a=\"&\"\n",
            "|   z=\"quote\\\"\\\\\\n\"\n",
            "|   \"Hi\\n\\\"\"\n",
            "|   <b>\n",
            "|     \"there\"\n",
            "|   <br>"
        );
        assert_eq!(dump_tree(&document), expected);
        assert_eq!(dump_tree(&document), expected);
    }

    #[test]
    fn dumps_namespaces_doctypes_comments_and_processing_instructions() {
        let mut document = Document::new();
        let doctype = document.create_doctype(Doctype::new(
            Some("html".into()),
            String::new(),
            String::new(),
        ));
        let public_doctype = document.create_doctype(Doctype::new(
            Some("svg".into()),
            "public".into(),
            "system".into(),
        ));
        let public_only_doctype = document.create_doctype(Doctype::new(
            Some("pub".into()),
            "public".into(),
            String::new(),
        ));
        let system_only_doctype = document.create_doctype(Doctype::new(
            Some("sys".into()),
            String::new(),
            "system".into(),
        ));
        let svg = document.create_element("svg", Namespace::Svg);
        let math = document.create_element("math", Namespace::MathMl);
        let comment = document.create_comment("remark");
        let instruction = document.create_processing_instruction("target", "data");
        let xlink =
            Attribute::with_namespace(document.intern("href"), Namespace::XLink, "url".into());
        let xml = Attribute::with_namespace(document.intern("lang"), Namespace::Xml, "en".into());
        let xmlns =
            Attribute::with_namespace(document.intern("space"), Namespace::Xmlns, "urn".into());
        document
            .element_mut(svg)
            .unwrap()
            .attributes
            .extend([xlink, xml, xmlns]);
        document.append_child(document.root(), doctype);
        document.append_child(document.root(), public_only_doctype);
        document.append_child(document.root(), system_only_doctype);
        document.append_child(document.root(), public_doctype);
        document.append_child(document.root(), svg);
        document.append_child(document.root(), math);
        document.append_child(document.root(), comment);
        document.append_child(document.root(), instruction);

        assert_eq!(
            dump_tree(&document),
            concat!(
                "quirks-mode: no-quirks\n",
                "| <!DOCTYPE html>\n",
                "| <!DOCTYPE pub \"public\" \"\">\n",
                "| <!DOCTYPE sys \"\" \"system\">\n",
                "| <!DOCTYPE svg \"public\" \"system\">\n",
                "| <svg svg>\n",
                "|   xlink href=\"url\"\n",
                "|   xml lang=\"en\"\n",
                "|   xmlns space=\"urn\"\n",
                "| <math math>\n",
                "| <!-- remark -->\n",
                "| <?target data?>"
            )
        );
    }

    #[test]
    fn dumps_template_contents_and_all_quirks_modes() {
        let mut document = Document::new();
        let template = document.create_html_element("template");
        let contents = document.ensure_template_contents(template);
        let text = document.create_text("inside");
        document.append_child(document.root(), template);
        document.append_child(contents, text);

        let expected = concat!(
            "quirks-mode: no-quirks\n",
            "| <template>\n",
            "|   content\n",
            "|     \"inside\""
        );
        assert_eq!(dump_tree(&document), expected);

        for (mode, name) in [
            (QuirksMode::NoQuirks, "no-quirks"),
            (QuirksMode::Quirks, "quirks"),
            (QuirksMode::LimitedQuirks, "limited-quirks"),
        ] {
            document.set_quirks_mode(mode);
            assert!(dump_tree(&document).starts_with(&format!("quirks-mode: {name}\n")));
        }
    }

    #[test]
    fn dumps_deep_tree_without_recursion() {
        let mut document = Document::new();
        let mut parent = document.root();
        for _ in 0..5_000 {
            let element = document.create_html_element("div");
            document.append_child(parent, element);
            parent = element;
        }

        let output = dump_tree(&document);
        let lines: Vec<_> = output.lines().collect();
        assert_eq!(lines.len(), 5_001);
        assert_eq!(lines[0], "quirks-mode: no-quirks");
        assert_eq!(lines[1], "| <div>");
        assert_eq!(lines[5_000], format!("| {}<div>", "  ".repeat(4_999)));
    }
}
