#![allow(dead_code)]

use apricus_dom::{Document, NodeId, NodeKind};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub fn wpt_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("wpt")
}

pub fn read_wpt(relative: &str) -> String {
    let path = wpt_root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

pub fn element_by_id(document: &Document, id: &str) -> NodeId {
    for node in document.descendants_inclusive(document.root()) {
        if matches!(document.kind(node), Some(NodeKind::Element(_)))
            && document.attribute(node, "id") == Some(id)
        {
            return node;
        }
    }
    panic!("missing element with id {id}");
}

pub fn element_by_tag(document: &Document, tag: &str) -> NodeId {
    for node in document.descendants_inclusive(document.root()) {
        if document.is_html_element_named(node, tag) {
            return node;
        }
    }
    panic!("missing element with tag {tag}");
}

pub fn elements_by_tag(document: &Document, tag: &str) -> Vec<NodeId> {
    document
        .descendants_inclusive(document.root())
        .filter(|node| document.is_html_element_named(*node, tag))
        .collect()
}

pub fn set_element_text(document: &mut Document, element: NodeId, text: &str) {
    let child = match document.first_child(element) {
        Some(child) => child,
        None => {
            let child = document.create_text("");
            document.append_child(element, child);
            child
        }
    };
    if let Some(node) = document.get_mut(child) {
        node.kind = NodeKind::Text(text.to_owned());
    }
}

#[derive(Clone, Debug)]
pub enum JsValue {
    Str(String),
    Bool(bool),
    Array(Vec<JsValue>),
    Object(BTreeMap<String, JsValue>),
    Null,
}

impl JsValue {
    pub fn field(&self, name: &str) -> Option<&JsValue> {
        match self {
            Self::Object(fields) => fields.get(name),
            _ => None,
        }
    }

    pub fn string(&self, name: &str) -> Option<String> {
        match self.field(name) {
            Some(Self::Str(value)) => Some(value.clone()),
            _ => None,
        }
    }

    pub fn boolean(&self, name: &str) -> Option<bool> {
        match self.field(name) {
            Some(Self::Bool(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn strings(&self, name: &str) -> Vec<String> {
        match self.field(name) {
            Some(Self::Array(values)) => values
                .iter()
                .filter_map(|value| match value {
                    Self::Str(text) => Some(text.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

pub fn assigned_array(source: &str, marker: &str) -> Vec<JsValue> {
    let start = source
        .find(marker)
        .unwrap_or_else(|| panic!("missing marker {marker}"));
    let bracket = source[start..]
        .find('[')
        .map(|offset| start + offset)
        .expect("missing array");
    let mut parser = JsParser {
        chars: source.chars().collect(),
        pos: source[..bracket].chars().count(),
    };
    match parser.parse_value() {
        JsValue::Array(values) => values,
        other => panic!("expected array, found {other:?}"),
    }
}

pub fn assigned_strings(source: &str, marker: &str) -> Vec<String> {
    assigned_array(source, marker)
        .into_iter()
        .filter_map(|value| match value {
            JsValue::Str(text) => Some(text),
            _ => None,
        })
        .collect()
}

struct JsParser {
    chars: Vec<char>,
    pos: usize,
}

impl JsParser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let value = self.peek();
        if value.is_some() {
            self.pos += 1;
        }
        value
    }

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> JsValue {
        self.skip_whitespace();
        match self.peek() {
            Some('"') | Some('\'') => JsValue::Str(self.parse_string()),
            Some('[') => self.parse_array(),
            Some('{') => self.parse_object(),
            Some(c) if c.is_ascii_alphabetic() => {
                let mut word = String::new();
                while let Some(next) = self.peek() {
                    if next.is_ascii_alphanumeric() || next == '_' {
                        word.push(next);
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                match word.as_str() {
                    "true" => JsValue::Bool(true),
                    "false" => JsValue::Bool(false),
                    _ => JsValue::Null,
                }
            }
            Some(c) if c == '-' || c.is_ascii_digit() => {
                let mut number = String::new();
                while let Some(next) = self.peek() {
                    if next.is_ascii_digit() || next == '.' || next == '-' || next == '+' {
                        number.push(next);
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                JsValue::Str(number)
            }
            _ => {
                self.pos += 1;
                JsValue::Null
            }
        }
    }

    fn parse_string(&mut self) -> String {
        let quote = self.bump().expect("missing quote");
        let mut output = String::new();
        while let Some(c) = self.bump() {
            if c == quote {
                break;
            }
            if c == '\\' {
                let escaped = self.bump().unwrap_or('\\');
                match escaped {
                    'n' => output.push('\n'),
                    'r' => output.push('\r'),
                    't' => output.push('\t'),
                    'b' => output.push('\u{0008}'),
                    'f' => output.push('\u{000c}'),
                    'v' => output.push('\u{000b}'),
                    '0' => output.push('\0'),
                    'u' => {
                        let mut hex = String::new();
                        for _ in 0..4 {
                            if let Some(digit) = self.bump() {
                                hex.push(digit);
                            }
                        }
                        if let Ok(value) = u32::from_str_radix(&hex, 16) {
                            if let Some(ch) = char::from_u32(value) {
                                output.push(ch);
                            }
                        }
                    }
                    'x' => {
                        let mut hex = String::new();
                        for _ in 0..2 {
                            if let Some(digit) = self.bump() {
                                hex.push(digit);
                            }
                        }
                        if let Ok(value) = u32::from_str_radix(&hex, 16) {
                            if let Some(ch) = char::from_u32(value) {
                                output.push(ch);
                            }
                        }
                    }
                    other => output.push(other),
                }
            } else {
                output.push(c);
            }
        }
        output
    }

    fn parse_array(&mut self) -> JsValue {
        self.bump();
        let mut values = Vec::new();
        loop {
            self.skip_whitespace();
            if self.peek() == Some(']') {
                self.pos += 1;
                break;
            }
            if self.peek().is_none() {
                break;
            }
            values.push(self.parse_value());
            self.skip_whitespace();
            if self.peek() == Some(',') {
                self.pos += 1;
            } else if self.peek() == Some(']') {
                self.pos += 1;
                break;
            } else {
                self.pos += 1;
            }
        }
        JsValue::Array(values)
    }

    fn parse_object(&mut self) -> JsValue {
        self.bump();
        let mut fields = BTreeMap::new();
        loop {
            self.skip_whitespace();
            if self.peek() == Some('}') {
                self.pos += 1;
                break;
            }
            if self.peek().is_none() {
                break;
            }
            let key = match self.peek() {
                Some('"') | Some('\'') => self.parse_string(),
                _ => {
                    let mut word = String::new();
                    while let Some(next) = self.peek() {
                        if next.is_ascii_alphanumeric() || next == '_' || next == '-' {
                            word.push(next);
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                    word
                }
            };
            self.skip_whitespace();
            if self.peek() == Some(':') {
                self.pos += 1;
            }
            let value = self.parse_value();
            fields.insert(key, value);
            self.skip_whitespace();
            if self.peek() == Some(',') {
                self.pos += 1;
            } else if self.peek() == Some('}') {
                self.pos += 1;
                break;
            } else if self.peek().is_none() {
                break;
            } else {
                self.pos += 1;
            }
        }
        JsValue::Object(fields)
    }
}
