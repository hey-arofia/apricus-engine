use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub value: f64,
    pub int_value: Option<i64>,
    pub integer: bool,
    pub representation: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Ident(String),
    Function(String),
    AtKeyword(String),
    Hash { value: String, is_id: bool },
    String(String),
    BadString,
    Url(String),
    BadUrl,
    Delim(char),
    Number(Number),
    Percentage(Number),
    Dimension { number: Number, unit: String },
    Whitespace,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    LeftSquare,
    RightSquare,
    LeftParen,
    RightParen,
    LeftCurly,
    RightCurly,
    Eof,
}

impl TokenKind {
    pub fn is_whitespace(&self) -> bool {
        matches!(self, Self::Whitespace)
    }

    pub fn ident_value(&self) -> Option<&str> {
        match self {
            Self::Ident(value) => Some(value),
            _ => None,
        }
    }

    pub fn to_css_string(&self) -> String {
        match self {
            Self::Ident(value) => value.clone(),
            Self::Function(name) => format!("{name}("),
            Self::AtKeyword(name) => format!("@{name}"),
            Self::Hash { value, .. } => format!("#{value}"),
            Self::String(value) => format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")),
            Self::BadString => "\"".to_owned(),
            Self::Url(value) => format!("url({value})"),
            Self::BadUrl => "url(".to_owned(),
            Self::Delim(c) => c.to_string(),
            Self::Number(number) => number.representation.clone(),
            Self::Percentage(number) => format!("{}%", number.representation),
            Self::Dimension { number, unit } => format!("{}{}", number.representation, unit),
            Self::Whitespace => " ".to_owned(),
            Self::Cdo => "<!--".to_owned(),
            Self::Cdc => "-->".to_owned(),
            Self::Colon => ":".to_owned(),
            Self::Semicolon => ";".to_owned(),
            Self::Comma => ",".to_owned(),
            Self::LeftSquare => "[".to_owned(),
            Self::RightSquare => "]".to_owned(),
            Self::LeftParen => "(".to_owned(),
            Self::RightParen => ")".to_owned(),
            Self::LeftCurly => "{".to_owned(),
            Self::RightCurly => "}".to_owned(),
            Self::Eof => String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub start: usize,
    pub end: usize,
}

impl Token {
    pub fn new(kind: TokenKind, start: usize, end: usize) -> Self {
        Self { kind, start, end }
    }

    pub fn is_eof(&self) -> bool {
        matches!(self.kind, TokenKind::Eof)
    }

    pub fn to_css_string(&self) -> String {
        self.kind.to_css_string()
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.kind.to_css_string())
    }
}

pub fn preprocess(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                output.push('\n');
            }
            '\u{000c}' => output.push('\n'),
            '\0' => output.push('\u{fffd}'),
            other => output.push(other),
        }
    }
    output
}

fn is_css_whitespace(c: char) -> bool {
    matches!(c, '\n' | '\t' | ' ')
}

fn is_hex_digit(c: char) -> bool {
    c.is_ascii_hexdigit()
}

fn is_name_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic() || !c.is_ascii()
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

#[derive(Clone, Debug)]
pub struct Tokenizer {
    source: String,
    pos: usize,
}

impl Tokenizer {
    pub fn new(input: &str) -> Self {
        Self {
            source: preprocess(input),
            pos: 0,
        }
    }

    pub fn from_preprocessed(source: String) -> Self {
        Self { source, pos: 0 }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn into_source(self) -> String {
        self.source
    }

    fn peek(&self) -> Option<char> {
        self.source[self.pos..].chars().next()
    }

    fn peek_nth(&self, index: usize) -> Option<char> {
        self.source[self.pos..].chars().nth(index)
    }

    fn next_char(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn consume_char(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.pos += expected.len_utf8();
            true
        } else {
            false
        }
    }

    fn starts_with(&self, text: &str) -> bool {
        self.source[self.pos..].starts_with(text)
    }

    fn is_valid_escape(&self) -> bool {
        if self.peek() != Some('\\') {
            return false;
        }
        !matches!(self.peek_nth(1), None | Some('\n'))
    }

    fn starts_ident_sequence(&self) -> bool {
        match self.peek() {
            Some('-') => match self.peek_nth(1) {
                Some('-') => true,
                Some(c) if is_name_start(c) => true,
                Some('\\') => {
                    let after = self.peek_nth(2);
                    !matches!(after, None | Some('\n'))
                }
                _ => false,
            },
            Some('\\') => !matches!(self.peek_nth(1), None | Some('\n')),
            Some(c) if is_name_start(c) => true,
            _ => false,
        }
    }

    fn starts_number(&self) -> bool {
        match self.peek() {
            Some('+') | Some('-') => match self.peek_nth(1) {
                Some(c) if c.is_ascii_digit() => true,
                Some('.') => matches!(self.peek_nth(2), Some(c) if c.is_ascii_digit()),
                _ => false,
            },
            Some('.') => matches!(self.peek_nth(1), Some(c) if c.is_ascii_digit()),
            Some(c) if c.is_ascii_digit() => true,
            _ => false,
        }
    }

    fn skip_comments(&mut self) {
        while self.starts_with("/*") {
            self.pos += 2;
            while let Some(c) = self.next_char() {
                if c == '*' && self.consume_char('/') {
                    break;
                }
            }
        }
    }

    fn consume_escaped_code_point(&mut self) -> char {
        match self.next_char() {
            None => '\u{fffd}',
            Some(c) if is_hex_digit(c) => {
                let mut value = c.to_digit(16).unwrap_or(0);
                let mut count = 1;
                while count < 6 {
                    match self.peek() {
                        Some(next) if is_hex_digit(next) => {
                            self.pos += next.len_utf8();
                            value = value * 16 + next.to_digit(16).unwrap_or(0);
                            count += 1;
                        }
                        _ => break,
                    }
                }
                if let Some(next) = self.peek() {
                    if is_css_whitespace(next) {
                        self.pos += next.len_utf8();
                    }
                }
                if value == 0 || value > 0x10ffff || (0xd800..=0xdfff).contains(&value) {
                    '\u{fffd}'
                } else {
                    char::from_u32(value).unwrap_or('\u{fffd}')
                }
            }
            Some(c) => c,
        }
    }

    fn consume_ident_sequence(&mut self) -> String {
        let mut output = String::new();
        loop {
            match self.peek() {
                Some(c) if is_name(c) => {
                    self.pos += c.len_utf8();
                    output.push(c);
                }
                Some('\\') if self.is_valid_escape() => {
                    self.pos += 1;
                    output.push(self.consume_escaped_code_point());
                }
                _ => break,
            }
        }
        output
    }

    fn consume_number(&mut self) -> Number {
        let start = self.pos;
        let mut integer = true;
        if matches!(self.peek(), Some('+') | Some('-')) {
            if let Some(c) = self.next_char() {
                let _ = c;
            }
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            if let Some(c) = self.next_char() {
                let _ = c;
            }
        }
        if self.peek() == Some('.') && matches!(self.peek_nth(1), Some(c) if c.is_ascii_digit()) {
            integer = false;
            if let Some(c) = self.next_char() {
                let _ = c;
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                if let Some(c) = self.next_char() {
                    let _ = c;
                }
            }
        }
        if matches!(self.peek(), Some('e') | Some('E')) {
            let exponent_digit = match self.peek_nth(1) {
                Some(c) if c.is_ascii_digit() => true,
                Some('+') | Some('-') => matches!(self.peek_nth(2), Some(c) if c.is_ascii_digit()),
                _ => false,
            };
            if exponent_digit {
                integer = false;
                if let Some(c) = self.next_char() {
                    let _ = c;
                }
                if matches!(self.peek(), Some('+') | Some('-')) {
                    if let Some(c) = self.next_char() {
                        let _ = c;
                    }
                }
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    if let Some(c) = self.next_char() {
                        let _ = c;
                    }
                }
            }
        }
        let representation = self.source[start..self.pos].to_owned();
        let value = representation.parse::<f64>().unwrap_or(0.0);
        let int_value = if integer {
            representation.parse::<i64>().ok()
        } else {
            None
        };
        Number {
            value,
            int_value,
            integer,
            representation,
        }
    }

    fn consume_string(&mut self, quote: char) -> TokenKind {
        let mut value = String::new();
        while let Some(c) = self.next_char() {
            match c {
                c if c == quote => return TokenKind::String(value),
                '\\' => match self.peek() {
                    None => return TokenKind::String(value),
                    Some('\n') => {
                        self.pos += 1;
                    }
                    Some(_) => value.push(self.consume_escaped_code_point()),
                },
                '\n' => return TokenKind::BadString,
                '\u{0000}' => value.push('\u{fffd}'),
                other => value.push(other),
            }
        }
        TokenKind::String(value)
    }

    fn consume_bad_url_remnants(&mut self) {
        while let Some(c) = self.next_char() {
            if c == ')' {
                break;
            }
            if c == '\\' && self.peek().is_some() && self.peek() != Some('\n') {
                let _ = self.consume_escaped_code_point();
            }
        }
    }

    fn consume_url(&mut self) -> TokenKind {
        let mut value = String::new();
        while matches!(self.peek(), Some(c) if is_css_whitespace(c)) {
            self.pos += self.peek().map(char::len_utf8).unwrap_or(1);
        }
        while let Some(c) = self.next_char() {
            match c {
                ')' => return TokenKind::Url(value),
                c if is_css_whitespace(c) => {
                    while matches!(self.peek(), Some(next) if is_css_whitespace(next)) {
                        self.pos += self.peek().map(char::len_utf8).unwrap_or(1);
                    }
                    if self.peek() == Some(')') {
                        self.pos += 1;
                        return TokenKind::Url(value);
                    }
                    if self.peek().is_none() {
                        return TokenKind::Url(value);
                    }
                    self.consume_bad_url_remnants();
                    return TokenKind::BadUrl;
                }
                '"' | '\'' | '(' => {
                    self.consume_bad_url_remnants();
                    return TokenKind::BadUrl;
                }
                '\\' => {
                    if matches!(self.peek(), None | Some('\n')) {
                        self.consume_bad_url_remnants();
                        return TokenKind::BadUrl;
                    }
                    value.push(self.consume_escaped_code_point());
                }
                '\u{0000}' => value.push('\u{fffd}'),
                other => value.push(other),
            }
        }
        TokenKind::Url(value)
    }

    fn consume_ident_like(&mut self) -> TokenKind {
        let name = self.consume_ident_sequence();
        if self.peek() != Some('(') {
            return TokenKind::Ident(name);
        }
        if name.eq_ignore_ascii_case("url") {
            self.pos += 1;
            while matches!(self.peek(), Some(c) if is_css_whitespace(c)) {
                self.pos += self.peek().map(char::len_utf8).unwrap_or(1);
            }
            let quote_after_space = matches!(self.peek(), Some('"') | Some('\''));
            if quote_after_space {
                return TokenKind::Function(name);
            }
            if self.peek() == Some(' ') || self.peek() == Some('\t') || self.peek() == Some('\n') {
                let mut lookahead = self.source[self.pos..].chars().skip_while(|c| is_css_whitespace(*c));
                if matches!(lookahead.next(), Some('"') | Some('\'')) {
                    return TokenKind::Function(name);
                }
            }
            return self.consume_url();
        }
        self.pos += 1;
        TokenKind::Function(name)
    }

    pub fn next_token(&mut self) -> Token {
        loop {
            self.skip_comments();
            let start = self.pos;
            let Some(c) = self.peek() else {
                return Token::new(TokenKind::Eof, start, start);
            };
            let kind = match c {
                c if is_css_whitespace(c) => {
                    while matches!(self.peek(), Some(next) if is_css_whitespace(next)) {
                        self.pos += self.peek().map(char::len_utf8).unwrap_or(1);
                    }
                    TokenKind::Whitespace
                }
                '"' | '\'' => {
                    self.pos += c.len_utf8();
                    self.consume_string(c)
                }
                '#' => {
                    self.pos += 1;
                    let is_id = self.starts_ident_sequence();
                    if is_id {
                        let value = self.consume_ident_sequence();
                        TokenKind::Hash { value, is_id: true }
                    } else if matches!(self.peek(), Some(next) if is_name(next)) {
                        let value = self.consume_ident_sequence();
                        TokenKind::Hash { value, is_id: false }
                    } else {
                        TokenKind::Delim('#')
                    }
                }
                '(' => {
                    self.pos += 1;
                    TokenKind::LeftParen
                }
                ')' => {
                    self.pos += 1;
                    TokenKind::RightParen
                }
                '+' => {
                    if self.starts_number() {
                        let number = self.consume_number();
                        if self.peek() == Some('%') {
                            self.pos += 1;
                            TokenKind::Percentage(number)
                        } else if self.starts_ident_sequence() {
                            let unit = self.consume_ident_sequence();
                            TokenKind::Dimension { number, unit }
                        } else {
                            TokenKind::Number(number)
                        }
                    } else {
                        self.pos += 1;
                        TokenKind::Delim('+')
                    }
                }
                ',' => {
                    self.pos += 1;
                    TokenKind::Comma
                }
                '-' => {
                    if self.starts_number() {
                        let number = self.consume_number();
                        if self.peek() == Some('%') {
                            self.pos += 1;
                            TokenKind::Percentage(number)
                        } else if self.starts_ident_sequence() {
                            let unit = self.consume_ident_sequence();
                            TokenKind::Dimension { number, unit }
                        } else {
                            TokenKind::Number(number)
                        }
                    } else if self.starts_with("-->") {
                        self.pos += 3;
                        TokenKind::Cdc
                    } else if self.starts_ident_sequence() {
                        self.consume_ident_like()
                    } else {
                        self.pos += 1;
                        TokenKind::Delim('-')
                    }
                }
                '.' => {
                    if self.starts_number() {
                        let number = self.consume_number();
                        if self.peek() == Some('%') {
                            self.pos += 1;
                            TokenKind::Percentage(number)
                        } else if self.starts_ident_sequence() {
                            let unit = self.consume_ident_sequence();
                            TokenKind::Dimension { number, unit }
                        } else {
                            TokenKind::Number(number)
                        }
                    } else {
                        self.pos += 1;
                        TokenKind::Delim('.')
                    }
                }
                ':' => {
                    self.pos += 1;
                    TokenKind::Colon
                }
                ';' => {
                    self.pos += 1;
                    TokenKind::Semicolon
                }
                '<' => {
                    if self.starts_with("<!--") {
                        self.pos += 4;
                        TokenKind::Cdo
                    } else {
                        self.pos += 1;
                        TokenKind::Delim('<')
                    }
                }
                '@' => {
                    self.pos += 1;
                    if self.starts_ident_sequence() {
                        TokenKind::AtKeyword(self.consume_ident_sequence())
                    } else {
                        TokenKind::Delim('@')
                    }
                }
                '[' => {
                    self.pos += 1;
                    TokenKind::LeftSquare
                }
                '\\' => {
                    if self.is_valid_escape() {
                        self.consume_ident_like()
                    } else {
                        self.pos += 1;
                        TokenKind::Delim('\\')
                    }
                }
                ']' => {
                    self.pos += 1;
                    TokenKind::RightSquare
                }
                '{' => {
                    self.pos += 1;
                    TokenKind::LeftCurly
                }
                '}' => {
                    self.pos += 1;
                    TokenKind::RightCurly
                }
                c if c.is_ascii_digit() => {
                    let number = self.consume_number();
                    if self.peek() == Some('%') {
                        self.pos += 1;
                        TokenKind::Percentage(number)
                    } else if self.starts_ident_sequence() {
                        let unit = self.consume_ident_sequence();
                        TokenKind::Dimension { number, unit }
                    } else {
                        TokenKind::Number(number)
                    }
                }
                c if is_name_start(c) => self.consume_ident_like(),
                other => {
                    self.pos += other.len_utf8();
                    TokenKind::Delim(other)
                }
            };
            let end = self.pos;
            if matches!(kind, TokenKind::Whitespace | TokenKind::BadString) && start == end {
                continue;
            }
            return Token::new(kind, start, end);
        }
    }

    pub fn tokenize(self) -> Vec<Token> {
        let mut tokenizer = self;
        let mut tokens = Vec::new();
        loop {
            let token = tokenizer.next_token();
            let eof = token.is_eof();
            tokens.push(token);
            if eof {
                break;
            }
        }
        tokens
    }
}

pub fn tokenize(input: &str) -> Vec<Token> {
    Tokenizer::new(input).tokenize()
}

pub fn css_unescape(input: &str) -> String {
    let preprocessed = preprocess(input);
    let mut tokenizer = Tokenizer::from_preprocessed(preprocessed);
    let mut output = String::new();
    while let Some(c) = tokenizer.peek() {
        if c == '\\' && tokenizer.is_valid_escape() {
            tokenizer.pos += 1;
            output.push(tokenizer.consume_escaped_code_point());
        } else {
            let _ = tokenizer.next_char();
            output.push(c);
        }
    }
    output
}

pub fn escape_ident(input: &str) -> String {
    let mut output = String::new();
    for (index, c) in input.chars().enumerate() {
        if c == '\0' {
            output.push_str("\u{fffd}");
            continue;
        }
        let safe = if index == 0 {
            is_name_start(c) && c != '-' || c == '-'
        } else {
            is_name(c)
        };
        if safe && !(index == 0 && c.is_ascii_digit()) {
            output.push(c);
        } else if c.is_ascii_digit() && (index == 0 || (index == 1 && input.starts_with('-'))) {
            output.push_str(&format!("\\{:x} ", c as u32));
        } else if c == '-' && index == 0 && input.len() == 1 {
            output.push_str("\\-");
        } else {
            output.push('\\');
            output.push(c);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_basic_structure_and_escapes() {
        let tokens = tokenize("a.b#id { color: \\31 23; } @media (x) > <!-- -->");
        let kinds: Vec<TokenKind> = tokens.into_iter().map(|token| token.kind).collect();
        assert!(matches!(&kinds[0], TokenKind::Ident(value) if value == "a"));
        assert!(matches!(&kinds[1], TokenKind::Delim('.')));
        assert!(matches!(&kinds[2], TokenKind::Ident(value) if value == "b"));
        assert!(matches!(&kinds[3], TokenKind::Hash { value, is_id } if value == "id" && *is_id));
        assert!(kinds.iter().any(|kind| matches!(kind, TokenKind::Ident(value) if value == "123")));
        assert!(kinds.iter().any(|kind| matches!(kind, TokenKind::AtKeyword(value) if value == "media")));
        assert!(kinds.iter().any(|kind| matches!(kind, TokenKind::Cdo)));
        assert!(kinds.iter().any(|kind| matches!(kind, TokenKind::Cdc)));
    }

    #[test]
    fn tokenizes_numbers_dimensions_percentages_and_urls() {
        let tokens = tokenize("+1 -1.5 1e2 50% 2px url(foo) url('bar')");
        let kinds: Vec<TokenKind> = tokens.into_iter().map(|token| token.kind).collect();
        assert!(matches!(&kinds[0], TokenKind::Number(number) if number.value == 1.0 && number.integer));
        assert!(matches!(&kinds[1], TokenKind::Whitespace));
        assert!(matches!(&kinds[2], TokenKind::Number(number) if number.value == -1.5 && !number.integer));
        assert!(matches!(&kinds[3], TokenKind::Whitespace));
        assert!(matches!(&kinds[4], TokenKind::Number(number) if number.value == 100.0));
        assert!(matches!(&kinds[5], TokenKind::Whitespace));
        assert!(matches!(&kinds[6], TokenKind::Percentage(number) if number.value == 50.0));
        assert!(matches!(&kinds[7], TokenKind::Whitespace));
        assert!(matches!(&kinds[8], TokenKind::Dimension { unit, .. } if unit == "px"));
        assert!(matches!(&kinds[9], TokenKind::Whitespace));
        assert!(matches!(&kinds[10], TokenKind::Url(value) if value == "foo"));
        assert!(matches!(&kinds[11], TokenKind::Whitespace));
        assert!(matches!(&kinds[12], TokenKind::Function(name) if name == "url"));
        assert!(matches!(&kinds[13], TokenKind::String(value) if value == "bar"));
        assert!(matches!(&kinds[14], TokenKind::RightParen));
    }

    #[test]
    fn skips_comments_and_handles_bad_strings_and_urls() {
        let tokens = tokenize("a/* comment */b \"unterminated\nnext url(bad url)");
        let kinds: Vec<TokenKind> = tokens.into_iter().map(|token| token.kind).collect();
        assert!(matches!(&kinds[0], TokenKind::Ident(value) if value == "a"));
        assert!(matches!(&kinds[1], TokenKind::Ident(value) if value == "b"));
        assert!(kinds.iter().any(|kind| matches!(kind, TokenKind::BadString)));
        assert!(kinds.iter().any(|kind| matches!(kind, TokenKind::BadUrl)));
    }

    #[test]
    fn preprocesses_newlines_and_null_characters() {
        assert_eq!(preprocess("a\r\nb\rc\u{000c}d\0e"), "a\nb\nc\nd\u{fffd}e");
        assert_eq!(css_unescape("\\31 23"), "123");
    }

    #[test]
    fn huge_inputs_do_not_overflow_the_stack() {
        let input = "(".repeat(20000);
        let tokens = tokenize(&input);
        assert!(tokens.iter().any(|token| matches!(token.kind, TokenKind::Eof)));
        let input = "\\".repeat(2000);
        let _ = tokenize(&input);
    }
}
