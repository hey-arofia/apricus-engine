use apricus_dom::{Document, Namespace, NodeId, NodeKind};
use apricus_html::{parse_document, parse_document_with_script_runner, parse_fragment};

#[derive(Debug)]
struct TreeTest {
    description: String,
    data: String,
    expected: String,
    fragment: Option<String>,
    script: Option<bool>,
}

#[derive(Default)]
struct TestBuilder {
    description: Vec<String>,
    data: Vec<String>,
    document: Vec<String>,
    fragment: Option<String>,
    script: Option<bool>,
    has_description: bool,
    has_data: bool,
}

impl TestBuilder {
    fn finish(self) -> TreeTest {
        TreeTest {
            description: self.description.join("\n"),
            data: self.data.join("\n"),
            expected: self.document.join("\n"),
            fragment: self.fragment,
            script: self.script,
        }
    }
}

fn parse_tests(content: &str) -> Vec<TreeTest> {
    enum Section {
        Ignore,
        Description,
        Data,
        Document,
        Fragment,
    }
    let mut tests = Vec::new();
    let mut current: Option<TestBuilder> = None;
    let mut section = Section::Ignore;
    for line in content.split('\n') {
        match line {
            "#description" => {
                if current
                    .as_ref()
                    .is_some_and(|builder| builder.has_description || builder.has_data)
                {
                    tests.push(current.take().unwrap().finish());
                }
                let builder = current.get_or_insert_with(TestBuilder::default);
                builder.has_description = true;
                section = Section::Description;
                continue;
            }
            "#data" => {
                if current.as_ref().is_some_and(|builder| builder.has_data) {
                    tests.push(current.take().unwrap().finish());
                }
                let builder = current.get_or_insert_with(TestBuilder::default);
                builder.has_data = true;
                section = Section::Data;
                continue;
            }
            "#errors" | "#new-errors" => {
                section = Section::Ignore;
                continue;
            }
            "#document-fragment" => {
                section = Section::Fragment;
                continue;
            }
            "#document" => {
                current.get_or_insert_with(TestBuilder::default);
                section = Section::Document;
                continue;
            }
            "#script-on" => {
                if let Some(builder) = current.as_mut() {
                    builder.script = Some(true);
                }
                section = Section::Ignore;
                continue;
            }
            "#script-off" => {
                if let Some(builder) = current.as_mut() {
                    builder.script = Some(false);
                }
                section = Section::Ignore;
                continue;
            }
            _ => {}
        }
        let Some(builder) = current.as_mut() else {
            continue;
        };
        match section {
            Section::Description => builder.description.push(line.to_string()),
            Section::Data => builder.data.push(line.to_string()),
            Section::Document => builder.document.push(line.to_string()),
            Section::Fragment => {
                builder.fragment = Some(line.to_string());
                section = Section::Ignore;
            }
            Section::Ignore => {}
        }
    }
    if let Some(builder) = current {
        if builder.has_data {
            tests.push(builder.finish());
        }
    }
    tests
}

fn cmp_utf16(left: &str, right: &str) -> std::cmp::Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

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
            attributes.sort_by(|left, right| cmp_utf16(&left.0, &right.0));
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
        _ => {}
    }
}

fn parse_context(fragment: &str) -> (Namespace, &str) {
    if let Some(rest) = fragment.strip_prefix("svg ") {
        (Namespace::Svg, rest)
    } else if let Some(rest) = fragment.strip_prefix("math ") {
        (Namespace::MathMl, rest)
    } else {
        (Namespace::Html, fragment)
    }
}

fn parse_js_string_concat(inner: &str) -> Option<String> {
    let mut chars = inner.chars().peekable();
    let mut output = String::new();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let quote = chars.next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        loop {
            let c = chars.next()?;
            if c == quote {
                break;
            }
            if c == '\\' {
                let escaped = chars.next()?;
                match escaped {
                    'n' => output.push('\n'),
                    'r' => output.push('\r'),
                    't' => output.push('\t'),
                    other => output.push(other),
                }
            } else {
                output.push(c);
            }
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        match chars.next() {
            Some('+') => {}
            None => break,
            Some(_) => return None,
        }
    }
    Some(output)
}

fn parse_document_write(source: &str) -> Option<String> {
    let trimmed = source.trim().trim_end_matches(';').trim();
    let inner = trimmed.strip_prefix("document.write(")?.strip_suffix(')')?;
    parse_js_string_concat(inner)
}

fn script_source(document: &Document, script_node: NodeId) -> String {
    let mut text = String::new();
    for child in document.children(script_node) {
        if let Some(NodeKind::Text(part)) = document.kind(child) {
            text.push_str(part);
        }
    }
    text
}

fn fixture_script_runner(document: &mut Document, script_node: NodeId) -> Option<String> {
    let source = script_source(document, script_node);
    let trimmed = source.trim();
    if let Some(written) = parse_document_write(trimmed) {
        return Some(written);
    }
    if trimmed == "document.getElementById(\"A\").id = \"B\"" {
        let root = document.root();
        let target = document
            .descendants_inclusive(root)
            .find(|&node| document.attribute(node, "id") == Some("A"));
        if let Some(node) = target {
            document.set_attribute(node, "id", "B");
        }
        return None;
    }
    if trimmed == "document.getElementsByTagName(\"font\")[2].setAttribute(\"size\", \"5\");" {
        let root = document.root();
        let fonts: Vec<NodeId> = document
            .descendants_inclusive(root)
            .filter(|&node| document.local_name(node) == Some("font"))
            .collect();
        if let Some(&font) = fonts.get(2) {
            document.set_attribute(font, "size", "5");
        }
        return None;
    }
    if trimmed
        == "var t=document.querySelector('table');document.documentElement.remove();document.appendChild(t)"
    {
        let root = document.root();
        let table = document
            .descendants_inclusive(root)
            .find(|&node| document.local_name(node) == Some("table"));
        let html = document
            .children(root)
            .find(|&node| matches!(document.kind(node), Some(NodeKind::Element(_))));
        if let Some(html) = html {
            document.detach(html);
        }
        if let Some(table) = table {
            document.append_child(root, table);
        }
        return None;
    }
    None
}

fn run_one(test: &TreeTest, scripting_enabled: bool) -> String {
    let mut lines = Vec::new();
    if let Some(fragment) = test.fragment.as_deref() {
        let (namespace, name) = parse_context(fragment);
        let document = parse_fragment(&test.data, namespace, name, scripting_enabled);
        let root_html = document
            .children(document.root())
            .find(|&node| document.is_html_element_named(node, "html"));
        if let Some(root) = root_html {
            for child in document.children(root) {
                dump_node(&document, child, 0, &mut lines);
            }
        }
    } else {
        let document = if scripting_enabled {
            parse_document_with_script_runner(&test.data, true, fixture_script_runner)
        } else {
            parse_document(&test.data, false)
        };
        for child in document.children(document.root()) {
            dump_node(&document, child, 0, &mut lines);
        }
    }
    lines.join("\n")
}

#[test]
fn html5lib_tree_construction_fixtures() {
    let dir = std::env::var("APRICUS_HTML5LIB_TESTS")
        .unwrap_or_else(|_| "tests/html5lib-tests".to_string());
    let tree_dir = format!("{dir}/tree-construction");
    let filter = std::env::var("APRICUS_TREE_FILTER").ok();
    let max_failures: usize = std::env::var("APRICUS_TREE_MAX_FAILURES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(25);
    let mut entries: Vec<_> = std::fs::read_dir(&tree_dir)
        .unwrap_or_else(|error| panic!("failed to read fixture directory {tree_dir}: {error}"))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "dat"))
        .filter(|path| {
            filter.as_ref().is_none_or(|needle| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().contains(needle.as_str()))
            })
        })
        .collect();
    entries.sort();
    let mut total_passed = 0usize;
    let mut all_failures = Vec::new();
    for path in entries {
        let label = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let content = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        let tests = parse_tests(&content);
        let mut passed = 0usize;
        let mut failures = Vec::new();
        for test in &tests {
            let modes: Vec<bool> = match test.script {
                Some(value) => vec![value],
                None => vec![false, true],
            };
            let expected = test.expected.trim_end_matches('\n');
            for scripting in modes {
                let actual = run_one(test, scripting);
                let actual = actual.trim_end_matches('\n');
                if actual == expected {
                    passed += 1;
                } else {
                    failures.push(format!(
                        "{label} :: {desc} :: script={scripting} :: fragment={fragment:?}\nDATA:\n{data}\nEXPECTED:\n{expected}\nACTUAL:\n{actual}",
                        desc = test.description,
                        fragment = test.fragment,
                        data = test.data
                    ));
                }
            }
        }
        eprintln!(
            "tree fixture {label}: {passed} passed, {} failed",
            failures.len()
        );
        total_passed += passed;
        all_failures.extend(failures);
    }
    eprintln!("tree total passed: {total_passed}");
    if !all_failures.is_empty() {
        let preview: Vec<String> = all_failures.iter().take(max_failures).cloned().collect();
        panic!(
            "{} tree construction failures out of {} runs\n{}",
            all_failures.len(),
            total_passed + all_failures.len(),
            preview.join("\n\n")
        );
    }
}
