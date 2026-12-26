use apricus_html::tokenizer::{State, Token, Tokenizer, TokenizerOptions};

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(value) => Some(value.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }
}

struct JsonParser {
    chars: Vec<char>,
    pos: usize,
}

impl JsonParser {
    fn new(input: &str) -> Self {
        Self {
            chars: input.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            if matches!(c, ' ' | '\t' | '\n' | '\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Json {
        self.skip_whitespace();
        match self.peek() {
            Some('n') => {
                self.expect_literal("null");
                Json::Null
            }
            Some('t') => {
                self.expect_literal("true");
                Json::Bool(true)
            }
            Some('f') => {
                self.expect_literal("false");
                Json::Bool(false)
            }
            Some('"') => Json::String(self.parse_string()),
            Some('[') => self.parse_array(),
            Some('{') => self.parse_object(),
            Some(_) => self.parse_number(),
            None => panic!("unexpected end of JSON input"),
        }
    }

    fn expect_literal(&mut self, literal: &str) {
        for expected in literal.chars() {
            let actual = self.next().unwrap_or_else(|| panic!("expected {literal}"));
            assert_eq!(actual, expected, "invalid JSON literal");
        }
    }

    fn parse_string(&mut self) -> String {
        let quote = self.next();
        assert_eq!(quote, Some('"'));
        let mut output = String::new();
        while let Some(c) = self.next() {
            match c {
                '"' => return output,
                '\\' => {
                    let escape = self.next().expect("unterminated escape");
                    match escape {
                        '"' => output.push('"'),
                        '\\' => output.push('\\'),
                        '/' => output.push('/'),
                        'b' => output.push('\u{0008}'),
                        'f' => output.push('\u{000C}'),
                        'n' => output.push('\n'),
                        'r' => output.push('\r'),
                        't' => output.push('\t'),
                        'u' => {
                            let first = self.parse_hex4();
                            if (0xD800..=0xDBFF).contains(&first) {
                                if self.peek() == Some('\\') {
                                    self.pos += 1;
                                    if self.peek() == Some('u') {
                                        self.pos += 1;
                                        let second = self.parse_hex4();
                                        if (0xDC00..=0xDFFF).contains(&second) {
                                            let combined = 0x10000
                                                + (((first - 0xD800) as u32) << 10)
                                                + (second - 0xDC00) as u32;
                                            if let Some(decoded) = char::from_u32(combined) {
                                                output.push(decoded);
                                                continue;
                                            }
                                        }
                                    }
                                }
                                output.push('\u{FFFD}');
                            } else if let Some(decoded) = char::from_u32(first as u32) {
                                output.push(decoded);
                            } else {
                                output.push('\u{FFFD}');
                            }
                        }
                        other => panic!("invalid JSON escape: {other}"),
                    }
                }
                other => output.push(other),
            }
        }
        panic!("unterminated JSON string")
    }

    fn parse_hex4(&mut self) -> u16 {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let c = self.next().expect("unterminated unicode escape");
            let digit = c.to_digit(16).expect("invalid unicode escape digit");
            value = (value << 4) | digit as u16;
        }
        value
    }

    fn parse_array(&mut self) -> Json {
        assert_eq!(self.next(), Some('['));
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Json::Array(items);
        }
        loop {
            items.push(self.parse_value());
            self.skip_whitespace();
            match self.next() {
                Some(',') => {}
                Some(']') => break,
                other => panic!("unexpected character in array: {other:?}"),
            }
        }
        Json::Array(items)
    }

    fn parse_object(&mut self) -> Json {
        assert_eq!(self.next(), Some('{'));
        let mut entries = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Json::Object(entries);
        }
        loop {
            self.skip_whitespace();
            let key = self.parse_string();
            self.skip_whitespace();
            assert_eq!(self.next(), Some(':'));
            let value = self.parse_value();
            entries.push((key, value));
            self.skip_whitespace();
            match self.next() {
                Some(',') => {}
                Some('}') => break,
                other => panic!("unexpected character in object: {other:?}"),
            }
        }
        Json::Object(entries)
    }

    fn parse_number(&mut self) -> Json {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if matches!(c, '-' | '+' | '.' | 'e' | 'E' | '0'..='9') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        Json::Number(text.parse().expect("invalid JSON number"))
    }
}

pub fn parse_json(input: &str) -> Json {
    let mut parser = JsonParser::new(input);
    let value = parser.parse_value();
    parser.skip_whitespace();
    assert_eq!(parser.pos, parser.chars.len(), "trailing JSON content");
    value
}

pub fn decode_double_escaped(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut output = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\\'
            && index + 5 < chars.len()
            && chars[index + 1] == 'u'
            && chars[index + 2..index + 6]
                .iter()
                .all(|c| c.is_ascii_hexdigit())
        {
            let hex: String = chars[index + 2..index + 6].iter().collect();
            let value = u32::from_str_radix(&hex, 16).unwrap_or(0);
            if (0xD800..=0xDBFF).contains(&value)
                && index + 11 < chars.len()
                && chars[index + 6] == '\\'
                && chars[index + 7] == 'u'
                && chars[index + 8..index + 12]
                    .iter()
                    .all(|c| c.is_ascii_hexdigit())
            {
                let low_hex: String = chars[index + 8..index + 12].iter().collect();
                let low = u32::from_str_radix(&low_hex, 16).unwrap_or(0);
                if (0xDC00..=0xDFFF).contains(&low) {
                    let combined = 0x10000 + ((value - 0xD800) << 10) + (low - 0xDC00);
                    if let Some(decoded) = char::from_u32(combined) {
                        output.push(decoded);
                        index += 12;
                        continue;
                    }
                }
            }
            output.push(char::from_u32(value).unwrap_or('\u{FFFD}'));
            index += 6;
        } else {
            output.push(chars[index]);
            index += 1;
        }
    }
    output
}

fn maybe_decode(value: &str, double_escaped: bool) -> String {
    if double_escaped {
        decode_double_escaped(value)
    } else {
        value.to_string()
    }
}

fn describe_actual(token: &Token) -> String {
    match token {
        Token::Doctype {
            name,
            public_id,
            system_id,
            force_quirks,
        } => format!(
            "DOCTYPE name={name:?} public={public_id:?} system={system_id:?} force_quirks={force_quirks}"
        ),
        Token::StartTag {
            name,
            attributes,
            self_closing,
        } => format!("StartTag {name} attrs={attributes:?} self_closing={self_closing}"),
        Token::EndTag { name } => format!("EndTag {name}"),
        Token::Comment(data) => format!("Comment {data:?}"),
        Token::ProcessingInstruction { target, data } => {
            format!("ProcessingInstruction target={target:?} data={data:?}")
        }
        Token::Character(data) => format!("Character {data:?}"),
        Token::Eof => "Eof".to_string(),
    }
}

fn expected_string(expected: &Json, double_escaped: bool) -> String {
    match expected {
        Json::String(value) => maybe_decode(value, double_escaped),
        Json::Null => String::new(),
        other => panic!("expected string or null, got {other:?}"),
    }
}

fn compare_start_tag(
    actual_name: &str,
    actual_attrs: &[(String, String)],
    actual_self_closing: bool,
    expected: &[Json],
    double_escaped: bool,
) -> Result<(), String> {
    let expected_name = expected[1].as_str().ok_or("missing start tag name")?;
    if actual_name != expected_name {
        return Err(format!(
            "tag name mismatch: expected {expected_name:?}, got {actual_name:?}"
        ));
    }
    let mut expected_attrs = Vec::new();
    match &expected[2] {
        Json::Object(entries) => {
            for (name, value) in entries {
                let value = value.as_str().ok_or("attribute value not string")?;
                expected_attrs.push((name.clone(), maybe_decode(value, double_escaped)));
            }
        }
        Json::Array(items) => {
            if items.len() % 2 != 0 {
                return Err("odd attribute array length".to_string());
            }
            for pair in items.chunks(2) {
                let name = pair[0].as_str().ok_or("attribute name not string")?;
                let value = maybe_decode(
                    pair[1].as_str().ok_or("attribute value not string")?,
                    double_escaped,
                );
                expected_attrs.push((name.to_string(), value));
            }
        }
        _ => return Err("expected attribute object or array".to_string()),
    }
    let mut actual_sorted = actual_attrs.to_vec();
    actual_sorted.sort_by(|a, b| a.0.cmp(&b.0));
    expected_attrs.sort_by(|a, b| a.0.cmp(&b.0));
    if actual_sorted != expected_attrs {
        return Err(format!(
            "attributes mismatch on <{actual_name}>: expected {expected_attrs:?}, got {actual_sorted:?}"
        ));
    }
    let expected_self_closing = expected.get(3).and_then(Json::as_bool).unwrap_or(false);
    if actual_self_closing != expected_self_closing {
        return Err(format!(
            "self-closing mismatch on <{actual_name}>: expected {expected_self_closing}, got {actual_self_closing}"
        ));
    }
    Ok(())
}

fn compare_tokens(actual: &[Token], expected: &[Json], double_escaped: bool) -> Result<(), String> {
    if actual.len() != expected.len() {
        return Err(format!(
            "token count mismatch: expected {}, got {}; expected={:?} actual={:?}",
            expected.len(),
            actual.len(),
            expected
                .iter()
                .map(|t| format!("{t:?}"))
                .collect::<Vec<_>>(),
            actual.iter().map(describe_actual).collect::<Vec<_>>()
        ));
    }
    for (index, (actual_token, expected_token)) in actual.iter().zip(expected.iter()).enumerate() {
        let expected_items = expected_token
            .as_array()
            .ok_or_else(|| format!("token {index} is not an array"))?;
        if expected_items.is_empty() {
            return Err(format!("token {index} is empty"));
        }
        let kind = expected_items[0]
            .as_str()
            .ok_or_else(|| format!("token {index} kind is not a string"))?;
        let matches = match (kind, actual_token) {
            (
                "DOCTYPE",
                Token::Doctype {
                    name,
                    public_id,
                    system_id,
                    force_quirks,
                },
            ) => {
                let expected_name = match &expected_items[1] {
                    Json::Null => None,
                    Json::String(value) => Some(maybe_decode(value, double_escaped)),
                    other => return Err(format!("invalid doctype name: {other:?}")),
                };
                let expected_public = match &expected_items[2] {
                    Json::Null => None,
                    Json::String(value) => Some(maybe_decode(value, double_escaped)),
                    other => return Err(format!("invalid doctype public id: {other:?}")),
                };
                let expected_system = match &expected_items[3] {
                    Json::Null => None,
                    Json::String(value) => Some(maybe_decode(value, double_escaped)),
                    other => return Err(format!("invalid doctype system id: {other:?}")),
                };
                let expected_correct = expected_items[4].as_bool().unwrap_or(true);
                *name == expected_name
                    && *public_id == expected_public
                    && *system_id == expected_system
                    && *force_quirks == !expected_correct
            }
            (
                "StartTag",
                Token::StartTag {
                    name,
                    attributes,
                    self_closing,
                },
            ) => {
                compare_start_tag(
                    name,
                    attributes,
                    *self_closing,
                    expected_items,
                    double_escaped,
                )?;
                true
            }
            ("EndTag", Token::EndTag { name }) => {
                *name == expected_string(&expected_items[1], double_escaped)
            }
            ("Comment", Token::Comment(data)) => {
                *data == expected_string(&expected_items[1], double_escaped)
            }
            ("ProcessingInstruction", Token::ProcessingInstruction { target, data }) => {
                *target == expected_string(&expected_items[1], double_escaped)
                    && *data == expected_string(&expected_items[2], double_escaped)
            }
            ("Character", Token::Character(data)) => {
                *data == expected_string(&expected_items[1], double_escaped)
            }
            _ => false,
        };
        if !matches {
            return Err(format!(
                "token {index} mismatch: expected {expected_token:?}, got {}",
                describe_actual(actual_token)
            ));
        }
    }
    Ok(())
}

pub fn run_tokenizer_fixture(path: &str, xml_violation: bool) -> (usize, Vec<String>) {
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {path}: {error}"));
    let root = parse_json(&content);
    let tests = root
        .get(if xml_violation {
            "xmlViolationTests"
        } else {
            "tests"
        })
        .and_then(Json::as_array)
        .unwrap_or_else(|| panic!("no tests array in {path}"));
    let mut passed = 0;
    let mut failures = Vec::new();
    for test in tests {
        let description = test
            .get("description")
            .and_then(Json::as_str)
            .unwrap_or("<unnamed>");
        let double_escaped = test
            .get("doubleEscaped")
            .and_then(Json::as_bool)
            .unwrap_or(false);
        let raw_input = test
            .get("input")
            .and_then(Json::as_str)
            .expect("missing input");
        let input = maybe_decode(raw_input, double_escaped);
        let expected = test
            .get("output")
            .and_then(Json::as_array)
            .expect("missing output");
        let states: Vec<String> = test
            .get("initialStates")
            .and_then(Json::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec!["Data state".to_string()]);
        let last_start_tag = test
            .get("lastStartTag")
            .and_then(Json::as_str)
            .map(str::to_string);
        for state_name in states {
            let state = State::from_name(&state_name)
                .unwrap_or_else(|| panic!("unknown initial state {state_name}"));
            let options = TokenizerOptions {
                initial_state: state,
                last_start_tag: last_start_tag.clone(),
                allow_cdata: false,
                xml_coercion: xml_violation,
            };
            let mut tokenizer = Tokenizer::new(&input, options);
            let actual = tokenizer.tokenize_to_end();
            match compare_tokens(&actual, expected, double_escaped) {
                Ok(()) => passed += 1,
                Err(message) => failures.push(format!(
                    "{path} :: {description} :: initial={state_name} :: input={input:?} :: {message}"
                )),
            }
        }
    }
    (passed, failures)
}
