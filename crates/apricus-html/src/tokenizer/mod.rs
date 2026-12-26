mod entities;

use entities::lookup_named_entity;
use std::collections::VecDeque;
use std::mem;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Doctype {
        name: Option<String>,
        public_id: Option<String>,
        system_id: Option<String>,
        force_quirks: bool,
    },
    StartTag {
        name: String,
        attributes: Vec<(String, String)>,
        self_closing: bool,
    },
    EndTag {
        name: String,
    },
    Comment(String),
    ProcessingInstruction {
        target: String,
        data: String,
    },
    Character(String),
    Eof,
}

impl Token {
    pub fn is_start_tag(&self, expected: &str) -> bool {
        matches!(self, Token::StartTag { name, .. } if name == expected)
    }

    pub fn is_end_tag(&self, expected: &str) -> bool {
        matches!(self, Token::EndTag { name } if name == expected)
    }

    pub fn tag_name(&self) -> Option<&str> {
        match self {
            Token::StartTag { name, .. } | Token::EndTag { name } => Some(name.as_str()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawKind {
    Rcdata,
    Rawtext,
    ScriptData,
    ScriptEscaped,
    ScriptDoubleEscaped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Data,
    Plaintext,
    RawData(RawKind),
    RawLessThanSign(RawKind),
    RawEndTagOpen(RawKind),
    RawEndTagName(RawKind),
    ScriptDataEscapeStart,
    ScriptDataEscapeStartDash,
    ScriptEscapedDash(RawKind),
    ScriptEscapedDashDash(RawKind),
    ScriptDataDoubleEscapeStart,
    ScriptDataDoubleEscapeEnd,
    TagOpen,
    EndTagOpen,
    TagName,
    BeforeAttributeName,
    AttributeName,
    AfterAttributeName,
    BeforeAttributeValue,
    AttributeValueDoubleQuoted,
    AttributeValueSingleQuoted,
    AttributeValueUnquoted,
    AfterAttributeValueQuoted,
    SelfClosingStartTag,
    BogusComment,
    MarkupDeclarationOpen,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentLessThanSign,
    CommentLessThanSignBang,
    CommentLessThanSignBangDash,
    CommentLessThanSignBangDashDash,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    Doctype,
    BeforeDoctypeName,
    DoctypeName,
    AfterDoctypeName,
    AfterDoctypePublicKeyword,
    BeforeDoctypePublicIdentifier,
    DoctypePublicIdentifierDoubleQuoted,
    DoctypePublicIdentifierSingleQuoted,
    AfterDoctypePublicIdentifier,
    BetweenDoctypePublicAndSystemIdentifiers,
    AfterDoctypeSystemKeyword,
    BeforeDoctypeSystemIdentifier,
    DoctypeSystemIdentifierDoubleQuoted,
    DoctypeSystemIdentifierSingleQuoted,
    AfterDoctypeSystemIdentifier,
    BogusDoctype,
    CdataSection,
    CdataSectionBracket,
    CdataSectionEnd,
    ProcessingInstructionOpen,
    ProcessingInstructionTarget,
    AfterProcessingInstructionTarget,
    ProcessingInstructionData,
    ProcessingInstructionQuestionable,
}

impl State {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "Data state" => Some(State::Data),
            "PLAINTEXT state" => Some(State::Plaintext),
            "RCDATA state" => Some(State::RawData(RawKind::Rcdata)),
            "RAWTEXT state" => Some(State::RawData(RawKind::Rawtext)),
            "Script data state" => Some(State::RawData(RawKind::ScriptData)),
            "CDATA section state" => Some(State::CdataSection),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TagKind {
    Start,
    End,
}

#[derive(Clone, Debug)]
pub struct TokenizerOptions {
    pub initial_state: State,
    pub last_start_tag: Option<String>,
    pub allow_cdata: bool,
    pub xml_coercion: bool,
}

impl Default for TokenizerOptions {
    fn default() -> Self {
        Self {
            initial_state: State::Data,
            last_start_tag: None,
            allow_cdata: false,
            xml_coercion: false,
        }
    }
}

pub struct Tokenizer {
    input: Vec<char>,
    pos: usize,
    state: State,
    last_start_tag: Option<String>,
    allow_cdata: bool,
    xml_coercion: bool,
    current_char: char,
    reconsume: bool,
    pending: String,
    out: VecDeque<Token>,
    done: bool,
    tag_kind: TagKind,
    tag_name: String,
    tag_attributes: Vec<(String, String)>,
    tag_self_closing: bool,
    attr_name: String,
    attr_value: String,
    comment: String,
    temp_buf: String,
    doctype_name: Option<String>,
    doctype_public_id: Option<String>,
    doctype_system_id: Option<String>,
    doctype_force_quirks: bool,
    pi_target: String,
    pi_data: String,
}

impl Tokenizer {
    pub fn new(input: &str, options: TokenizerOptions) -> Self {
        let preprocessed = preprocess_input(input, options.xml_coercion);
        Self {
            input: preprocessed,
            pos: 0,
            state: options.initial_state,
            last_start_tag: options.last_start_tag,
            allow_cdata: options.allow_cdata,
            xml_coercion: options.xml_coercion,
            current_char: '\0',
            reconsume: false,
            pending: String::new(),
            out: VecDeque::new(),
            done: false,
            tag_kind: TagKind::Start,
            tag_name: String::new(),
            tag_attributes: Vec::new(),
            tag_self_closing: false,
            attr_name: String::new(),
            attr_value: String::new(),
            comment: String::new(),
            temp_buf: String::new(),
            doctype_name: None,
            doctype_public_id: None,
            doctype_system_id: None,
            doctype_force_quirks: false,
            pi_target: String::new(),
            pi_data: String::new(),
        }
    }

    pub fn set_state(&mut self, state: State) {
        self.state = state;
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn set_last_start_tag(&mut self, name: Option<String>) {
        self.last_start_tag = name;
    }

    pub fn set_allow_cdata(&mut self, allow: bool) {
        self.allow_cdata = allow;
    }

    pub fn insert_input(&mut self, text: &str) {
        let chars = preprocess_input(text, self.xml_coercion);
        if chars.is_empty() {
            return;
        }
        self.input.splice(self.pos..self.pos, chars);
        self.done = false;
    }

    pub fn next_token(&mut self) -> Token {
        loop {
            if let Some(token) = self.out.pop_front() {
                return token;
            }
            if self.done {
                return Token::Eof;
            }
            self.step();
        }
    }

    pub fn tokenize_to_end(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        loop {
            let token = self.next_token();
            if matches!(token, Token::Eof) {
                break;
            }
            tokens.push(token);
        }
        tokens
    }

    fn next_char(&mut self) -> Option<char> {
        if self.reconsume {
            self.reconsume = false;
            return Some(self.current_char);
        }
        if self.pos < self.input.len() {
            let c = self.input[self.pos];
            self.pos += 1;
            self.current_char = c;
            Some(c)
        } else {
            None
        }
    }

    fn reconsume_in(&mut self, state: State) {
        self.state = state;
        self.reconsume = true;
    }

    fn emit_char(&mut self, c: char) {
        if self.xml_coercion && (c == '\u{FFFE}' || c == '\u{FFFF}') {
            self.pending.push('\u{FFFD}');
        } else {
            self.pending.push(c);
        }
    }

    fn emit_str(&mut self, text: &str) {
        for c in text.chars() {
            self.emit_char(c);
        }
    }

    fn flush_pending(&mut self) {
        if !self.pending.is_empty() {
            let text = mem::take(&mut self.pending);
            self.out.push_back(Token::Character(text));
        }
    }

    fn emit_token(&mut self, token: Token) {
        self.flush_pending();
        self.out.push_back(token);
    }

    fn emit_eof_token(&mut self) {
        self.emit_token(Token::Eof);
        self.done = true;
    }

    fn create_tag(&mut self, kind: TagKind) {
        self.tag_kind = kind;
        self.tag_name.clear();
        self.tag_attributes.clear();
        self.tag_self_closing = false;
        self.attr_name.clear();
        self.attr_value.clear();
    }

    fn discard_tag(&mut self) {
        self.tag_name.clear();
        self.tag_attributes.clear();
        self.tag_self_closing = false;
        self.attr_name.clear();
        self.attr_value.clear();
    }

    fn start_attribute(&mut self) {
        self.finish_attribute();
        self.attr_name.clear();
        self.attr_value.clear();
    }

    fn finish_attribute(&mut self) {
        if self.attr_name.is_empty() {
            self.attr_value.clear();
            return;
        }
        let name = mem::take(&mut self.attr_name);
        if self
            .tag_attributes
            .iter()
            .any(|(existing, _)| *existing == name)
        {
            self.attr_value.clear();
        } else {
            let value = mem::take(&mut self.attr_value);
            self.tag_attributes.push((name, value));
        }
    }

    fn emit_current_tag(&mut self) {
        self.finish_attribute();
        let name = mem::take(&mut self.tag_name);
        let attributes = mem::take(&mut self.tag_attributes);
        let self_closing = self.tag_self_closing;
        self.tag_self_closing = false;
        let token = match self.tag_kind {
            TagKind::Start => {
                self.last_start_tag = Some(name.clone());
                Token::StartTag {
                    name,
                    attributes,
                    self_closing,
                }
            }
            TagKind::End => Token::EndTag { name },
        };
        self.emit_token(token);
    }

    fn have_appropriate_end_tag(&self) -> bool {
        self.tag_kind == TagKind::End
            && self
                .last_start_tag
                .as_ref()
                .is_some_and(|last| *last == self.tag_name)
    }

    fn clear_comment(&mut self) {
        self.comment.clear();
    }

    fn emit_comment(&mut self) {
        let mut data = mem::take(&mut self.comment);
        if self.xml_coercion {
            data = coerce_comment(&data);
        }
        self.emit_token(Token::Comment(data));
    }

    fn convert_to_comment(&mut self) {
        self.comment.clear();
        self.comment.push('?');
        let temp = mem::take(&mut self.temp_buf);
        self.comment.push_str(&temp);
    }

    fn create_doctype(&mut self) {
        self.doctype_name = None;
        self.doctype_public_id = None;
        self.doctype_system_id = None;
        self.doctype_force_quirks = false;
    }

    fn emit_doctype(&mut self) {
        let name = self.doctype_name.take();
        let public_id = self.doctype_public_id.take();
        let system_id = self.doctype_system_id.take();
        let force_quirks = mem::replace(&mut self.doctype_force_quirks, false);
        self.emit_token(Token::Doctype {
            name,
            public_id,
            system_id,
            force_quirks,
        });
    }

    fn emit_pi(&mut self) {
        let target = mem::take(&mut self.pi_target);
        let data = mem::take(&mut self.pi_data);
        self.emit_token(Token::ProcessingInstruction { target, data });
    }

    fn current_starts_with_ignore_ascii_case(&self, current: char, pattern: &str) -> bool {
        let mut expected_chars = pattern.chars();
        let Some(first) = expected_chars.next() else {
            return true;
        };
        if !current.eq_ignore_ascii_case(&first) {
            return false;
        }
        let mut index = self.pos;
        for expected in expected_chars {
            if index >= self.input.len() {
                return false;
            }
            if !self.input[index].eq_ignore_ascii_case(&expected) {
                return false;
            }
            index += 1;
        }
        true
    }

    fn current_starts_with_exact(&self, current: char, pattern: &str) -> bool {
        let mut expected_chars = pattern.chars();
        let Some(first) = expected_chars.next() else {
            return true;
        };
        if current != first {
            return false;
        }
        let mut index = self.pos;
        for expected in expected_chars {
            if index >= self.input.len() || self.input[index] != expected {
                return false;
            }
            index += 1;
        }
        true
    }

    fn consume_character_reference(&mut self, in_attribute: bool) -> String {
        let start = self.pos;
        match self.input.get(self.pos).copied() {
            Some('#') => {
                self.pos += 1;
                let mut hex = false;
                if matches!(self.input.get(self.pos), Some('x') | Some('X')) {
                    hex = true;
                    self.pos += 1;
                }
                let digits_start = self.pos;
                let base: u32 = if hex { 16 } else { 10 };
                let mut value: u32 = 0;
                let mut overflow = false;
                while let Some(c) = self.input.get(self.pos).copied() {
                    let digit = if hex { c.to_digit(16) } else { c.to_digit(10) };
                    let Some(digit) = digit else {
                        break;
                    };
                    self.pos += 1;
                    if overflow || value > 0x10FFFF {
                        overflow = true;
                    } else {
                        let next = value * base + digit;
                        if next > 0x10FFFF {
                            overflow = true;
                            value = 0x110000;
                        } else {
                            value = next;
                        }
                    }
                }
                if self.pos == digits_start {
                    let mut literal = String::from("&");
                    literal.extend(self.input[start..self.pos].iter());
                    return literal;
                }
                if self.input.get(self.pos) == Some(&';') {
                    self.pos += 1;
                }
                let code = if overflow { 0x110000 } else { value };
                return map_numeric_reference(code).to_string();
            }
            Some(c) if c.is_ascii_alphanumeric() => {
                let mut end = self.pos;
                while let Some(ch) = self.input.get(end).copied() {
                    if ch.is_ascii_alphanumeric() {
                        end += 1;
                    } else {
                        break;
                    }
                }
                if self.input.get(end) == Some(&';') {
                    end += 1;
                }
                let candidate: String = self.input[self.pos..end].iter().collect();
                let mut matched: Option<(usize, &'static str)> = None;
                for len in (1..=candidate.len()).rev() {
                    let prefix = &candidate[..len];
                    if let Some(value) = lookup_named_entity(prefix) {
                        matched = Some((len, value));
                        break;
                    }
                }
                if let Some((len, value)) = matched {
                    let matched_key = &candidate[..len];
                    if in_attribute && !matched_key.ends_with(';') {
                        let next = self.input.get(self.pos + len).copied();
                        if next == Some('=') || next.is_some_and(|ch| ch.is_ascii_alphanumeric()) {
                            return "&".to_string();
                        }
                    }
                    self.pos += len;
                    return value.to_string();
                }
                return "&".to_string();
            }
            _ => "&".to_string(),
        }
    }

    fn step(&mut self) {
        let Some(c) = self.next_char() else {
            self.handle_eof();
            return;
        };
        match self.state {
            State::Data => match c {
                '&' => {
                    let text = self.consume_character_reference(false);
                    self.emit_str(&text);
                }
                '<' => self.state = State::TagOpen,
                '\0' => self.emit_char('\0'),
                _ => self.emit_char(c),
            },
            State::Plaintext => match c {
                '\0' => self.emit_char('\u{FFFD}'),
                _ => self.emit_char(c),
            },
            State::RawData(kind) => match kind {
                RawKind::Rcdata => match c {
                    '&' => {
                        let text = self.consume_character_reference(false);
                        self.emit_str(&text);
                    }
                    '<' => self.state = State::RawLessThanSign(RawKind::Rcdata),
                    '\0' => self.emit_char('\u{FFFD}'),
                    _ => self.emit_char(c),
                },
                RawKind::Rawtext => match c {
                    '<' => self.state = State::RawLessThanSign(RawKind::Rawtext),
                    '\0' => self.emit_char('\u{FFFD}'),
                    _ => self.emit_char(c),
                },
                RawKind::ScriptData => match c {
                    '<' => self.state = State::RawLessThanSign(RawKind::ScriptData),
                    '\0' => self.emit_char('\u{FFFD}'),
                    _ => self.emit_char(c),
                },
                RawKind::ScriptEscaped => match c {
                    '-' => {
                        self.emit_char('-');
                        self.state = State::ScriptEscapedDash(RawKind::ScriptEscaped);
                    }
                    '<' => self.state = State::RawLessThanSign(RawKind::ScriptEscaped),
                    '\0' => self.emit_char('\u{FFFD}'),
                    _ => self.emit_char(c),
                },
                RawKind::ScriptDoubleEscaped => match c {
                    '-' => {
                        self.emit_char('-');
                        self.state = State::ScriptEscapedDash(RawKind::ScriptDoubleEscaped);
                    }
                    '<' => {
                        self.emit_char('<');
                        self.state = State::RawLessThanSign(RawKind::ScriptDoubleEscaped);
                    }
                    '\0' => self.emit_char('\u{FFFD}'),
                    _ => self.emit_char(c),
                },
            },
            State::RawLessThanSign(kind) => match kind {
                RawKind::Rcdata | RawKind::Rawtext | RawKind::ScriptData => match c {
                    '/' => {
                        self.temp_buf.clear();
                        self.state = State::RawEndTagOpen(kind);
                    }
                    '!' if kind == RawKind::ScriptData => {
                        self.emit_char('<');
                        self.emit_char('!');
                        self.state = State::ScriptDataEscapeStart;
                    }
                    _ => {
                        self.emit_char('<');
                        self.reconsume_in(State::RawData(kind));
                    }
                },
                RawKind::ScriptEscaped => match c {
                    '/' => {
                        self.temp_buf.clear();
                        self.state = State::RawEndTagOpen(kind);
                    }
                    _ if c.is_ascii_alphabetic() => {
                        self.temp_buf.clear();
                        self.emit_char('<');
                        self.reconsume_in(State::ScriptDataDoubleEscapeStart);
                    }
                    _ => {
                        self.emit_char('<');
                        self.reconsume_in(State::RawData(kind));
                    }
                },
                RawKind::ScriptDoubleEscaped => match c {
                    '/' => {
                        self.temp_buf.clear();
                        self.emit_char('/');
                        self.state = State::ScriptDataDoubleEscapeEnd;
                    }
                    _ => self.reconsume_in(State::RawData(kind)),
                },
            },
            State::RawEndTagOpen(kind) => {
                if c.is_ascii_alphabetic() {
                    self.create_tag(TagKind::End);
                    self.tag_name.push(c.to_ascii_lowercase());
                    self.temp_buf.clear();
                    self.temp_buf.push(c);
                    self.state = State::RawEndTagName(kind);
                } else {
                    self.emit_char('<');
                    self.emit_char('/');
                    self.reconsume_in(State::RawData(kind));
                }
            }
            State::RawEndTagName(kind) => {
                if self.have_appropriate_end_tag() {
                    match c {
                        '\t' | '\n' | '\x0C' | ' ' => {
                            self.temp_buf.clear();
                            self.state = State::BeforeAttributeName;
                            return;
                        }
                        '/' => {
                            self.temp_buf.clear();
                            self.state = State::SelfClosingStartTag;
                            return;
                        }
                        '>' => {
                            self.temp_buf.clear();
                            self.emit_current_tag();
                            self.state = State::Data;
                            return;
                        }
                        _ => {}
                    }
                }
                if c.is_ascii_alphabetic() {
                    self.tag_name.push(c.to_ascii_lowercase());
                    self.temp_buf.push(c);
                } else {
                    self.discard_tag();
                    self.emit_char('<');
                    self.emit_char('/');
                    let temp = mem::take(&mut self.temp_buf);
                    self.emit_str(&temp);
                    self.reconsume_in(State::RawData(kind));
                }
            }
            State::ScriptDataEscapeStart => match c {
                '-' => {
                    self.emit_char('-');
                    self.state = State::ScriptDataEscapeStartDash;
                }
                _ => self.reconsume_in(State::RawData(RawKind::ScriptData)),
            },
            State::ScriptDataEscapeStartDash => match c {
                '-' => {
                    self.emit_char('-');
                    self.state = State::ScriptEscapedDashDash(RawKind::ScriptEscaped);
                }
                _ => self.reconsume_in(State::RawData(RawKind::ScriptData)),
            },
            State::ScriptEscapedDash(kind) => match c {
                '-' => {
                    self.emit_char('-');
                    self.state = State::ScriptEscapedDashDash(kind);
                }
                '<' => {
                    if kind == RawKind::ScriptDoubleEscaped {
                        self.emit_char('<');
                    }
                    self.state = State::RawLessThanSign(kind);
                }
                '\0' => {
                    self.emit_char('\u{FFFD}');
                    self.state = State::RawData(kind);
                }
                _ => {
                    self.emit_char(c);
                    self.state = State::RawData(kind);
                }
            },
            State::ScriptEscapedDashDash(kind) => match c {
                '-' => self.emit_char('-'),
                '<' => {
                    if kind == RawKind::ScriptDoubleEscaped {
                        self.emit_char('<');
                    }
                    self.state = State::RawLessThanSign(kind);
                }
                '>' => {
                    self.emit_char('>');
                    self.state = State::RawData(RawKind::ScriptData);
                }
                '\0' => {
                    self.emit_char('\u{FFFD}');
                    self.state = State::RawData(kind);
                }
                _ => {
                    self.emit_char(c);
                    self.state = State::RawData(kind);
                }
            },
            State::ScriptDataDoubleEscapeStart => match c {
                '\t' | '\n' | '\x0C' | ' ' | '/' | '>' => {
                    let next_kind = if self.temp_buf == "script" {
                        RawKind::ScriptDoubleEscaped
                    } else {
                        RawKind::ScriptEscaped
                    };
                    self.emit_char(c);
                    self.state = State::RawData(next_kind);
                }
                _ if c.is_ascii_alphabetic() => {
                    self.temp_buf.push(c.to_ascii_lowercase());
                    self.emit_char(c);
                }
                _ => self.reconsume_in(State::RawData(RawKind::ScriptEscaped)),
            },
            State::ScriptDataDoubleEscapeEnd => match c {
                '\t' | '\n' | '\x0C' | ' ' | '/' | '>' => {
                    let next_kind = if self.temp_buf == "script" {
                        RawKind::ScriptEscaped
                    } else {
                        RawKind::ScriptDoubleEscaped
                    };
                    self.emit_char(c);
                    self.state = State::RawData(next_kind);
                }
                _ if c.is_ascii_alphabetic() => {
                    self.temp_buf.push(c.to_ascii_lowercase());
                    self.emit_char(c);
                }
                _ => self.reconsume_in(State::RawData(RawKind::ScriptDoubleEscaped)),
            },
            State::TagOpen => match c {
                '!' => self.state = State::MarkupDeclarationOpen,
                '/' => self.state = State::EndTagOpen,
                '?' => {
                    self.temp_buf.clear();
                    self.state = State::ProcessingInstructionOpen;
                }
                _ if c.is_ascii_alphabetic() => {
                    self.create_tag(TagKind::Start);
                    self.reconsume_in(State::TagName);
                }
                _ => {
                    self.emit_char('<');
                    self.reconsume_in(State::Data);
                }
            },
            State::EndTagOpen => match c {
                '>' => self.state = State::Data,
                _ if c.is_ascii_alphabetic() => {
                    self.create_tag(TagKind::End);
                    self.reconsume_in(State::TagName);
                }
                _ => {
                    self.clear_comment();
                    self.reconsume_in(State::BogusComment);
                }
            },
            State::TagName => match c {
                '\t' | '\n' | '\x0C' | ' ' => self.state = State::BeforeAttributeName,
                '/' => self.state = State::SelfClosingStartTag,
                '>' => {
                    self.emit_current_tag();
                    self.state = State::Data;
                }
                '\0' => self.tag_name.push('\u{FFFD}'),
                _ => self.tag_name.push(c.to_ascii_lowercase()),
            },
            State::BeforeAttributeName => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                '/' => self.state = State::SelfClosingStartTag,
                '>' => {
                    self.emit_current_tag();
                    self.state = State::Data;
                }
                '=' => {
                    self.start_attribute();
                    self.attr_name.push('=');
                    self.state = State::AttributeName;
                }
                _ => {
                    self.start_attribute();
                    self.reconsume_in(State::AttributeName);
                }
            },
            State::AttributeName => match c {
                '\t' | '\n' | '\x0C' | ' ' => self.state = State::AfterAttributeName,
                '/' => self.state = State::SelfClosingStartTag,
                '>' => {
                    self.emit_current_tag();
                    self.state = State::Data;
                }
                '=' => self.state = State::BeforeAttributeValue,
                '\0' => self.attr_name.push('\u{FFFD}'),
                _ => self.attr_name.push(c.to_ascii_lowercase()),
            },
            State::AfterAttributeName => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                '/' => self.state = State::SelfClosingStartTag,
                '=' => self.state = State::BeforeAttributeValue,
                '>' => {
                    self.emit_current_tag();
                    self.state = State::Data;
                }
                _ => {
                    self.start_attribute();
                    self.reconsume_in(State::AttributeName);
                }
            },
            State::BeforeAttributeValue => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                '"' => self.state = State::AttributeValueDoubleQuoted,
                '\'' => self.state = State::AttributeValueSingleQuoted,
                '>' => {
                    self.emit_current_tag();
                    self.state = State::Data;
                }
                _ => self.reconsume_in(State::AttributeValueUnquoted),
            },
            State::AttributeValueDoubleQuoted => match c {
                '"' => self.state = State::AfterAttributeValueQuoted,
                '&' => {
                    let text = self.consume_character_reference(true);
                    self.attr_value.push_str(&text);
                }
                '\0' => self.attr_value.push('\u{FFFD}'),
                _ => self.attr_value.push(c),
            },
            State::AttributeValueSingleQuoted => match c {
                '\'' => self.state = State::AfterAttributeValueQuoted,
                '&' => {
                    let text = self.consume_character_reference(true);
                    self.attr_value.push_str(&text);
                }
                '\0' => self.attr_value.push('\u{FFFD}'),
                _ => self.attr_value.push(c),
            },
            State::AttributeValueUnquoted => match c {
                '\t' | '\n' | '\x0C' | ' ' => self.state = State::BeforeAttributeName,
                '&' => {
                    let text = self.consume_character_reference(true);
                    self.attr_value.push_str(&text);
                }
                '>' => {
                    self.emit_current_tag();
                    self.state = State::Data;
                }
                '\0' => self.attr_value.push('\u{FFFD}'),
                _ => self.attr_value.push(c),
            },
            State::AfterAttributeValueQuoted => match c {
                '\t' | '\n' | '\x0C' | ' ' => self.state = State::BeforeAttributeName,
                '/' => self.state = State::SelfClosingStartTag,
                '>' => {
                    self.emit_current_tag();
                    self.state = State::Data;
                }
                _ => self.reconsume_in(State::BeforeAttributeName),
            },
            State::SelfClosingStartTag => match c {
                '>' => {
                    self.tag_self_closing = true;
                    self.emit_current_tag();
                    self.state = State::Data;
                }
                _ => self.reconsume_in(State::BeforeAttributeName),
            },
            State::BogusComment => match c {
                '>' => {
                    self.emit_comment();
                    self.state = State::Data;
                }
                '\0' => self.comment.push('\u{FFFD}'),
                _ => self.comment.push(c),
            },
            State::MarkupDeclarationOpen => {
                if self.current_starts_with_exact(c, "--") {
                    self.pos += 1;
                    self.clear_comment();
                    self.state = State::CommentStart;
                } else if self.current_starts_with_ignore_ascii_case(c, "doctype") {
                    self.pos += 6;
                    self.state = State::Doctype;
                } else if self.allow_cdata && self.current_starts_with_exact(c, "[CDATA[") {
                    self.pos += 6;
                    self.temp_buf.clear();
                    self.state = State::CdataSection;
                } else {
                    self.clear_comment();
                    self.reconsume_in(State::BogusComment);
                }
            }
            State::CommentStart => match c {
                '-' => self.state = State::CommentStartDash,
                '>' => {
                    self.emit_comment();
                    self.state = State::Data;
                }
                '\0' => {
                    self.comment.push('\u{FFFD}');
                    self.state = State::Comment;
                }
                _ => {
                    self.comment.push(c);
                    self.state = State::Comment;
                }
            },
            State::CommentStartDash => match c {
                '-' => self.state = State::CommentEnd,
                '>' => {
                    self.emit_comment();
                    self.state = State::Data;
                }
                '\0' => {
                    self.comment.push('-');
                    self.comment.push('\u{FFFD}');
                    self.state = State::Comment;
                }
                _ => {
                    self.comment.push('-');
                    self.comment.push(c);
                    self.state = State::Comment;
                }
            },
            State::Comment => match c {
                '<' => {
                    self.comment.push('<');
                    self.state = State::CommentLessThanSign;
                }
                '-' => self.state = State::CommentEndDash,
                '\0' => self.comment.push('\u{FFFD}'),
                _ => self.comment.push(c),
            },
            State::CommentLessThanSign => match c {
                '!' => {
                    self.comment.push('!');
                    self.state = State::CommentLessThanSignBang;
                }
                '<' => self.comment.push('<'),
                _ => self.reconsume_in(State::Comment),
            },
            State::CommentLessThanSignBang => match c {
                '-' => self.state = State::CommentLessThanSignBangDash,
                _ => self.reconsume_in(State::Comment),
            },
            State::CommentLessThanSignBangDash => match c {
                '-' => self.state = State::CommentLessThanSignBangDashDash,
                _ => self.reconsume_in(State::CommentEndDash),
            },
            State::CommentLessThanSignBangDashDash => {
                self.reconsume_in(State::CommentEnd);
            }
            State::CommentEndDash => match c {
                '-' => self.state = State::CommentEnd,
                '\0' => {
                    self.comment.push('-');
                    self.comment.push('\u{FFFD}');
                    self.state = State::Comment;
                }
                _ => {
                    self.comment.push('-');
                    self.comment.push(c);
                    self.state = State::Comment;
                }
            },
            State::CommentEnd => match c {
                '>' => {
                    self.emit_comment();
                    self.state = State::Data;
                }
                '!' => self.state = State::CommentEndBang,
                '-' => self.comment.push('-'),
                _ => {
                    self.comment.push_str("--");
                    self.reconsume_in(State::Comment);
                }
            },
            State::CommentEndBang => match c {
                '-' => {
                    self.comment.push_str("--!");
                    self.state = State::CommentEndDash;
                }
                '>' => {
                    self.emit_comment();
                    self.state = State::Data;
                }
                '\0' => {
                    self.comment.push_str("--!");
                    self.comment.push('\u{FFFD}');
                    self.state = State::Comment;
                }
                _ => {
                    self.comment.push_str("--!");
                    self.comment.push(c);
                    self.state = State::Comment;
                }
            },
            State::Doctype => match c {
                '\t' | '\n' | '\x0C' | ' ' => self.state = State::BeforeDoctypeName,
                '>' => self.reconsume_in(State::BeforeDoctypeName),
                _ => self.reconsume_in(State::BeforeDoctypeName),
            },
            State::BeforeDoctypeName => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                '\0' => {
                    self.create_doctype();
                    self.doctype_name = Some("\u{FFFD}".to_string());
                    self.state = State::DoctypeName;
                }
                '>' => {
                    self.create_doctype();
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    self.create_doctype();
                    self.doctype_name = Some(c.to_ascii_lowercase().to_string());
                    self.state = State::DoctypeName;
                }
            },
            State::DoctypeName => match c {
                '\t' | '\n' | '\x0C' | ' ' => {
                    self.temp_buf.clear();
                    self.state = State::AfterDoctypeName;
                }
                '>' => {
                    self.emit_doctype();
                    self.state = State::Data;
                }
                '\0' => {
                    if let Some(name) = self.doctype_name.as_mut() {
                        name.push('\u{FFFD}');
                    }
                }
                _ => {
                    if let Some(name) = self.doctype_name.as_mut() {
                        name.push(c.to_ascii_lowercase());
                    }
                }
            },
            State::AfterDoctypeName => {
                if self.current_starts_with_ignore_ascii_case(c, "public") {
                    self.pos += 5;
                    self.state = State::AfterDoctypePublicKeyword;
                } else if self.current_starts_with_ignore_ascii_case(c, "system") {
                    self.pos += 5;
                    self.state = State::AfterDoctypeSystemKeyword;
                } else {
                    match c {
                        '\t' | '\n' | '\x0C' | ' ' => {}
                        '>' => {
                            self.emit_doctype();
                            self.state = State::Data;
                        }
                        _ => {
                            self.doctype_force_quirks = true;
                            self.reconsume_in(State::BogusDoctype);
                        }
                    }
                }
            }
            State::AfterDoctypePublicKeyword => match c {
                '\t' | '\n' | '\x0C' | ' ' => {
                    self.state = State::BeforeDoctypePublicIdentifier;
                }
                '"' => {
                    self.doctype_public_id = Some(String::new());
                    self.state = State::DoctypePublicIdentifierDoubleQuoted;
                }
                '\'' => {
                    self.doctype_public_id = Some(String::new());
                    self.state = State::DoctypePublicIdentifierSingleQuoted;
                }
                '>' => {
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    self.doctype_force_quirks = true;
                    self.reconsume_in(State::BogusDoctype);
                }
            },
            State::BeforeDoctypePublicIdentifier => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                '"' => {
                    self.doctype_public_id = Some(String::new());
                    self.state = State::DoctypePublicIdentifierDoubleQuoted;
                }
                '\'' => {
                    self.doctype_public_id = Some(String::new());
                    self.state = State::DoctypePublicIdentifierSingleQuoted;
                }
                '>' => {
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    self.doctype_force_quirks = true;
                    self.reconsume_in(State::BogusDoctype);
                }
            },
            State::DoctypePublicIdentifierDoubleQuoted => match c {
                '"' => self.state = State::AfterDoctypePublicIdentifier,
                '\0' => {
                    if let Some(id) = self.doctype_public_id.as_mut() {
                        id.push('\u{FFFD}');
                    }
                }
                '>' => {
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    if let Some(id) = self.doctype_public_id.as_mut() {
                        id.push(c);
                    }
                }
            },
            State::DoctypePublicIdentifierSingleQuoted => match c {
                '\'' => self.state = State::AfterDoctypePublicIdentifier,
                '\0' => {
                    if let Some(id) = self.doctype_public_id.as_mut() {
                        id.push('\u{FFFD}');
                    }
                }
                '>' => {
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    if let Some(id) = self.doctype_public_id.as_mut() {
                        id.push(c);
                    }
                }
            },
            State::AfterDoctypePublicIdentifier => match c {
                '\t' | '\n' | '\x0C' | ' ' => {
                    self.state = State::BetweenDoctypePublicAndSystemIdentifiers;
                }
                '>' => {
                    self.emit_doctype();
                    self.state = State::Data;
                }
                '"' => {
                    self.doctype_system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierDoubleQuoted;
                }
                '\'' => {
                    self.doctype_system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierSingleQuoted;
                }
                _ => {
                    self.doctype_force_quirks = true;
                    self.reconsume_in(State::BogusDoctype);
                }
            },
            State::BetweenDoctypePublicAndSystemIdentifiers => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                '>' => {
                    self.emit_doctype();
                    self.state = State::Data;
                }
                '"' => {
                    self.doctype_system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierDoubleQuoted;
                }
                '\'' => {
                    self.doctype_system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierSingleQuoted;
                }
                _ => {
                    self.doctype_force_quirks = true;
                    self.reconsume_in(State::BogusDoctype);
                }
            },
            State::AfterDoctypeSystemKeyword => match c {
                '\t' | '\n' | '\x0C' | ' ' => {
                    self.state = State::BeforeDoctypeSystemIdentifier;
                }
                '"' => {
                    self.doctype_system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierDoubleQuoted;
                }
                '\'' => {
                    self.doctype_system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierSingleQuoted;
                }
                '>' => {
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    self.doctype_force_quirks = true;
                    self.reconsume_in(State::BogusDoctype);
                }
            },
            State::BeforeDoctypeSystemIdentifier => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                '"' => {
                    self.doctype_system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierDoubleQuoted;
                }
                '\'' => {
                    self.doctype_system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierSingleQuoted;
                }
                '>' => {
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    self.doctype_force_quirks = true;
                    self.reconsume_in(State::BogusDoctype);
                }
            },
            State::DoctypeSystemIdentifierDoubleQuoted => match c {
                '"' => self.state = State::AfterDoctypeSystemIdentifier,
                '\0' => {
                    if let Some(id) = self.doctype_system_id.as_mut() {
                        id.push('\u{FFFD}');
                    }
                }
                '>' => {
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    if let Some(id) = self.doctype_system_id.as_mut() {
                        id.push(c);
                    }
                }
            },
            State::DoctypeSystemIdentifierSingleQuoted => match c {
                '\'' => self.state = State::AfterDoctypeSystemIdentifier,
                '\0' => {
                    if let Some(id) = self.doctype_system_id.as_mut() {
                        id.push('\u{FFFD}');
                    }
                }
                '>' => {
                    self.doctype_force_quirks = true;
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => {
                    if let Some(id) = self.doctype_system_id.as_mut() {
                        id.push(c);
                    }
                }
            },
            State::AfterDoctypeSystemIdentifier => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                '>' => {
                    self.emit_doctype();
                    self.state = State::Data;
                }
                _ => self.reconsume_in(State::BogusDoctype),
            },
            State::BogusDoctype => match c {
                '>' => {
                    self.emit_doctype();
                    self.state = State::Data;
                }
                '\0' => {}
                _ => {}
            },
            State::CdataSection => match c {
                ']' => self.state = State::CdataSectionBracket,
                _ => self.emit_char(c),
            },
            State::CdataSectionBracket => match c {
                ']' => self.state = State::CdataSectionEnd,
                _ => {
                    self.emit_char(']');
                    self.reconsume_in(State::CdataSection);
                }
            },
            State::CdataSectionEnd => match c {
                ']' => self.emit_char(']'),
                '>' => self.state = State::Data,
                _ => {
                    self.emit_char(']');
                    self.emit_char(']');
                    self.reconsume_in(State::CdataSection);
                }
            },
            State::ProcessingInstructionOpen => {
                if c.is_ascii_alphabetic() || c == '_' {
                    self.reconsume_in(State::ProcessingInstructionTarget);
                } else {
                    self.convert_to_comment();
                    self.reconsume_in(State::BogusComment);
                }
            }
            State::ProcessingInstructionTarget => match c {
                '\t' | '\n' | '\x0C' | ' ' | '?' | '>' => {
                    let disallowed = self.temp_buf.eq_ignore_ascii_case("xml")
                        || self.temp_buf.eq_ignore_ascii_case("xml-stylesheet");
                    if disallowed {
                        self.convert_to_comment();
                        self.reconsume_in(State::BogusComment);
                    } else {
                        self.pi_target = mem::take(&mut self.temp_buf);
                        self.pi_data.clear();
                        self.reconsume_in(State::AfterProcessingInstructionTarget);
                    }
                }
                _ if c.is_ascii_alphanumeric() || c == '-' || c == '_' => {
                    self.temp_buf.push(c);
                }
                _ => {
                    self.convert_to_comment();
                    self.reconsume_in(State::BogusComment);
                }
            },
            State::AfterProcessingInstructionTarget => match c {
                '\t' | '\n' | '\x0C' | ' ' => {}
                _ => self.reconsume_in(State::ProcessingInstructionData),
            },
            State::ProcessingInstructionData => match c {
                '?' => self.state = State::ProcessingInstructionQuestionable,
                '>' => {
                    self.emit_pi();
                    self.state = State::Data;
                }
                _ => self.pi_data.push(c),
            },
            State::ProcessingInstructionQuestionable => match c {
                '>' => {
                    self.emit_pi();
                    self.state = State::Data;
                }
                _ => {
                    self.pi_data.push('?');
                    self.reconsume_in(State::ProcessingInstructionData);
                }
            },
        }
    }

    fn handle_eof(&mut self) {
        match self.state {
            State::Data | State::Plaintext | State::RawData(_) => {
                self.emit_eof_token();
            }
            State::TagName
            | State::BeforeAttributeName
            | State::AttributeName
            | State::AfterAttributeName
            | State::AttributeValueDoubleQuoted
            | State::AttributeValueSingleQuoted
            | State::AttributeValueUnquoted
            | State::AfterAttributeValueQuoted
            | State::SelfClosingStartTag
            | State::ScriptEscapedDash(_)
            | State::ScriptEscapedDashDash(_)
            | State::ProcessingInstructionOpen
            | State::ProcessingInstructionTarget
            | State::AfterProcessingInstructionTarget
            | State::ProcessingInstructionData
            | State::ProcessingInstructionQuestionable => {
                self.state = State::Data;
            }
            State::BeforeAttributeValue => {
                self.state = State::AttributeValueUnquoted;
            }
            State::TagOpen => {
                self.emit_char('<');
                self.state = State::Data;
            }
            State::EndTagOpen => {
                self.emit_char('<');
                self.emit_char('/');
                self.state = State::Data;
            }
            State::RawLessThanSign(RawKind::ScriptDoubleEscaped) => {
                self.state = State::RawData(RawKind::ScriptDoubleEscaped);
            }
            State::RawLessThanSign(kind) => {
                self.emit_char('<');
                self.state = State::RawData(kind);
            }
            State::RawEndTagOpen(kind) => {
                self.emit_char('<');
                self.emit_char('/');
                self.state = State::RawData(kind);
            }
            State::RawEndTagName(kind) => {
                self.emit_char('<');
                self.emit_char('/');
                let temp = mem::take(&mut self.temp_buf);
                self.emit_str(&temp);
                self.discard_tag();
                self.state = State::RawData(kind);
            }
            State::ScriptDataEscapeStart => {
                self.state = State::RawData(RawKind::ScriptEscaped);
            }
            State::ScriptDataEscapeStartDash => {
                self.state = State::RawData(RawKind::ScriptData);
            }
            State::ScriptDataDoubleEscapeStart => {
                self.state = State::RawData(RawKind::ScriptDoubleEscaped);
            }
            State::ScriptDataDoubleEscapeEnd => {
                self.state = State::RawData(RawKind::ScriptDoubleEscaped);
            }
            State::CommentStart
            | State::CommentStartDash
            | State::Comment
            | State::CommentEndDash
            | State::CommentEnd
            | State::CommentEndBang => {
                self.emit_comment();
                self.state = State::Data;
            }
            State::CommentLessThanSign | State::CommentLessThanSignBang => {
                self.state = State::Comment;
            }
            State::CommentLessThanSignBangDash => {
                self.state = State::CommentEndDash;
            }
            State::CommentLessThanSignBangDashDash => {
                self.state = State::CommentEnd;
            }
            State::Doctype | State::BeforeDoctypeName => {
                self.create_doctype();
                self.doctype_force_quirks = true;
                self.emit_doctype();
                self.state = State::Data;
            }
            State::DoctypeName
            | State::AfterDoctypeName
            | State::AfterDoctypePublicKeyword
            | State::BeforeDoctypePublicIdentifier
            | State::DoctypePublicIdentifierDoubleQuoted
            | State::DoctypePublicIdentifierSingleQuoted
            | State::AfterDoctypePublicIdentifier
            | State::BetweenDoctypePublicAndSystemIdentifiers
            | State::AfterDoctypeSystemKeyword
            | State::BeforeDoctypeSystemIdentifier
            | State::DoctypeSystemIdentifierDoubleQuoted
            | State::DoctypeSystemIdentifierSingleQuoted
            | State::AfterDoctypeSystemIdentifier => {
                self.doctype_force_quirks = true;
                self.emit_doctype();
                self.state = State::Data;
            }
            State::BogusDoctype => {
                self.emit_doctype();
                self.state = State::Data;
            }
            State::BogusComment => {
                self.emit_comment();
                self.state = State::Data;
            }
            State::MarkupDeclarationOpen => {
                self.clear_comment();
                self.state = State::BogusComment;
            }
            State::CdataSection => {
                self.state = State::Data;
            }
            State::CdataSectionBracket => {
                self.emit_char(']');
                self.state = State::CdataSection;
            }
            State::CdataSectionEnd => {
                self.emit_char(']');
                self.emit_char(']');
                self.state = State::CdataSection;
            }
        }
    }
}

fn preprocess_input(input: &str, xml_coercion: bool) -> Vec<char> {
    let mut output = Vec::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        let mapped = if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            '\n'
        } else if xml_coercion && c == '\x0C' {
            ' '
        } else if xml_coercion && (c == '\u{FFFE}' || c == '\u{FFFF}') {
            '\u{FFFD}'
        } else {
            c
        };
        output.push(mapped);
    }
    output
}

fn coerce_comment(data: &str) -> String {
    let mut output = String::with_capacity(data.len());
    let mut chars = data.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '-' && chars.peek() == Some(&'-') {
            chars.next();
            output.push_str("- -");
        } else {
            output.push(c);
        }
    }
    output
}

fn map_numeric_reference(value: u32) -> char {
    match value {
        0 => '\u{FFFD}',
        v if v > 0x10FFFF => '\u{FFFD}',
        v if (0xD800..=0xDFFF).contains(&v) => '\u{FFFD}',
        0x80..=0x9F => c1_replacement((value - 0x80) as usize),
        v => char::from_u32(v).unwrap_or('\u{FFFD}'),
    }
}

fn c1_replacement(index: usize) -> char {
    const REPLACEMENTS: [Option<char>; 32] = [
        Some('\u{20AC}'),
        None,
        Some('\u{201A}'),
        Some('\u{0192}'),
        Some('\u{201E}'),
        Some('\u{2026}'),
        Some('\u{2020}'),
        Some('\u{2021}'),
        Some('\u{02C6}'),
        Some('\u{2030}'),
        Some('\u{0160}'),
        Some('\u{2039}'),
        Some('\u{0152}'),
        None,
        Some('\u{017D}'),
        None,
        None,
        Some('\u{2018}'),
        Some('\u{2019}'),
        Some('\u{201C}'),
        Some('\u{201D}'),
        Some('\u{2022}'),
        Some('\u{2013}'),
        Some('\u{2014}'),
        Some('\u{02DC}'),
        Some('\u{2122}'),
        Some('\u{0161}'),
        Some('\u{203A}'),
        Some('\u{0153}'),
        None,
        Some('\u{017E}'),
        Some('\u{0178}'),
    ];
    REPLACEMENTS[index].unwrap_or_else(|| char::from_u32(0x80 + index as u32).unwrap_or('\u{FFFD}'))
}

pub fn tokenize(input: &str, options: TokenizerOptions) -> Vec<Token> {
    let mut tokenizer = Tokenizer::new(input, options);
    tokenizer.tokenize_to_end()
}
