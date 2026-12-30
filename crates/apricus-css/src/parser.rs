use crate::selector::SelectorList;
use crate::tokenizer::{preprocess, Token, TokenKind, Tokenizer};
use crate::value::trim_tokens;

const MAX_NESTING_DEPTH: usize = 64;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
}

impl Stylesheet {
    pub fn parse(input: &str) -> Self {
        parse_stylesheet(input)
    }

    pub fn imports(&self) -> Vec<&ImportRule> {
        let mut imports = Vec::new();
        collect_imports(&self.rules, &mut imports);
        imports
    }
}

fn collect_imports<'a>(rules: &'a [Rule], output: &mut Vec<&'a ImportRule>) {
    for rule in rules {
        match rule {
            Rule::Import(import) => output.push(import),
            Rule::Media(media) => collect_imports(&media.rules, output),
            _ => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    Style(StyleRule),
    Media(MediaRule),
    Supports(SupportsRule),
    Import(ImportRule),
    At(AtRule),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SupportsRule {
    pub condition: String,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyleRule {
    pub selectors: SelectorList,
    pub declarations: Vec<Declaration>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaRule {
    pub query: String,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportRule {
    pub href: String,
    pub media: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AtRule {
    pub name: String,
    pub prelude: String,
    pub block: Option<Vec<Token>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    pub name: String,
    pub tokens: Vec<Token>,
    pub value: String,
    pub important: bool,
    pub custom: bool,
}

impl Declaration {
    pub fn is_custom(&self) -> bool {
        self.custom
    }

    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    pub fn value(&self) -> &str {
        &self.value
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupEnd {
    Paren,
    Square,
    Curly,
}

fn push_group(stack: &mut Vec<GroupEnd>, kind: &TokenKind) {
    match kind {
        TokenKind::Function(_) | TokenKind::LeftParen => stack.push(GroupEnd::Paren),
        TokenKind::LeftSquare => stack.push(GroupEnd::Square),
        TokenKind::LeftCurly => stack.push(GroupEnd::Curly),
        _ => {}
    }
}

fn close_group(stack: &mut Vec<GroupEnd>, kind: &TokenKind) -> bool {
    let expected = match kind {
        TokenKind::RightParen => Some(GroupEnd::Paren),
        TokenKind::RightSquare => Some(GroupEnd::Square),
        TokenKind::RightCurly => Some(GroupEnd::Curly),
        _ => None,
    };
    let Some(expected) = expected else {
        return false;
    };
    if let Some(position) = stack.iter().rposition(|entry| *entry == expected) {
        stack.truncate(position);
        true
    } else {
        false
    }
}

pub fn parse_stylesheet(input: &str) -> Stylesheet {
    let source = preprocess(input);
    let tokens = Tokenizer::from_preprocessed(source.clone()).tokenize();
    let parser = Parser { source, tokens };
    let end = parser.tokens.len().saturating_sub(1);
    let rules = parser.parse_rule_list(0, end, 0);
    Stylesheet { rules }
}

pub fn parse_inline_style(input: &str) -> Vec<Declaration> {
    let source = preprocess(input);
    let tokens = Tokenizer::from_preprocessed(source.clone()).tokenize();
    let parser = Parser { source, tokens };
    let end = parser.tokens.len().saturating_sub(1);
    parser.parse_declaration_list(0, end)
}

struct Parser {
    source: String,
    tokens: Vec<Token>,
}

impl Parser {
    fn token(&self, index: usize) -> Option<&Token> {
        self.tokens.get(index)
    }

    fn slice_text(&self, start: usize, end: usize) -> String {
        if start >= end {
            return String::new();
        }
        let Some(first) = self.tokens.get(start) else {
            return String::new();
        };
        let Some(last) = self.tokens.get(end - 1) else {
            return String::new();
        };
        self.source
            .get(first.start..last.end)
            .unwrap_or("")
            .to_owned()
    }

    fn parse_rule_list(&self, start: usize, end: usize, depth: usize) -> Vec<Rule> {
        let mut rules = Vec::new();
        if depth > MAX_NESTING_DEPTH {
            return rules;
        }
        let mut index = start;
        while index < end {
            let Some(token) = self.token(index) else {
                break;
            };
            match &token.kind {
                TokenKind::Whitespace | TokenKind::Cdo | TokenKind::Cdc => {
                    index += 1;
                }
                TokenKind::Eof => break,
                TokenKind::AtKeyword(name) => {
                    let name = name.to_ascii_lowercase();
                    index += 1;
                    let prelude_start = index;
                    let mut stack = Vec::new();
                    while index < end {
                        let Some(current) = self.token(index) else {
                            break;
                        };
                        match &current.kind {
                            TokenKind::LeftCurly if stack.is_empty() => break,
                            TokenKind::LeftCurly | TokenKind::LeftParen | TokenKind::LeftSquare
                            | TokenKind::Function(_) => {
                                push_group(&mut stack, &current.kind);
                                index += 1;
                            }
                            TokenKind::RightParen | TokenKind::RightSquare
                            | TokenKind::RightCurly => {
                                if stack.is_empty() {
                                    break;
                                }
                                close_group(&mut stack, &current.kind);
                                index += 1;
                            }
                            TokenKind::Semicolon if stack.is_empty() => break,
                            TokenKind::Eof => break,
                            _ => index += 1,
                        }
                    }
                    let prelude_end = index;
                    let prelude = self.slice_text(prelude_start, prelude_end).trim().to_owned();
                    let mut block = None;
                    if matches!(self.token(index).map(|token| &token.kind), Some(TokenKind::LeftCurly)) {
                        let (content_start, content_end, next) =
                            self.find_block_bounds(index, end);
                        block = Some((content_start, content_end));
                        index = next;
                    } else if matches!(
                        self.token(index).map(|token| &token.kind),
                        Some(TokenKind::Semicolon)
                    ) {
                        index += 1;
                    }
                    if name == "media" {
                        if let Some((content_start, content_end)) = block {
                            let nested =
                                self.parse_rule_list(content_start, content_end, depth + 1);
                            rules.push(Rule::Media(MediaRule {
                                query: prelude,
                                rules: nested,
                            }));
                        } else {
                            rules.push(Rule::At(AtRule {
                                name,
                                prelude,
                                block: None,
                            }));
                        }
                    } else if name == "supports" {
                        if let Some((content_start, content_end)) = block {
                            let nested =
                                self.parse_rule_list(content_start, content_end, depth + 1);
                            rules.push(Rule::Supports(SupportsRule {
                                condition: prelude,
                                rules: nested,
                            }));
                        } else {
                            rules.push(Rule::At(AtRule {
                                name,
                                prelude,
                                block: None,
                            }));
                        }
                    } else if name == "import" {
                        if block.is_none() {
                            if let Some(import) = parse_import_prelude(&prelude) {
                                rules.push(Rule::Import(import));
                            }
                        }
                    } else {
                        let raw_block = block.map(|(content_start, content_end)| {
                            self.tokens[content_start..content_end].to_vec()
                        });
                        rules.push(Rule::At(AtRule {
                            name,
                            prelude,
                            block: raw_block,
                        }));
                    }
                }
                _ => {
                    let prelude_start = index;
                    let mut stack = Vec::new();
                    while index < end {
                        let Some(current) = self.token(index) else {
                            break;
                        };
                        match &current.kind {
                            TokenKind::LeftCurly if stack.is_empty() => break,
                            TokenKind::LeftCurly | TokenKind::LeftParen | TokenKind::LeftSquare
                            | TokenKind::Function(_) => {
                                push_group(&mut stack, &current.kind);
                                index += 1;
                            }
                            TokenKind::RightParen | TokenKind::RightSquare
                            | TokenKind::RightCurly => {
                                if stack.is_empty() {
                                    index += 1;
                                } else {
                                    close_group(&mut stack, &current.kind);
                                    index += 1;
                                }
                            }
                            TokenKind::Eof => break,
                            _ => index += 1,
                        }
                    }
                    let prelude_end = index;
                    if !matches!(
                        self.token(index).map(|token| &token.kind),
                        Some(TokenKind::LeftCurly)
                    ) {
                        index += 1;
                        continue;
                    }
                    let (content_start, content_end, next) = self.find_block_bounds(index, end);
                    index = next;
                    let selector_text = self.slice_text(prelude_start, prelude_end);
                    let trimmed = selector_text.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(selectors) = SelectorList::parse(trimmed) {
                        let declarations =
                            self.parse_declaration_list(content_start, content_end);
                        rules.push(Rule::Style(StyleRule {
                            selectors,
                            declarations,
                        }));
                    }
                }
            }
        }
        rules
    }

    fn find_block_bounds(&self, open_index: usize, end: usize) -> (usize, usize, usize) {
        let content_start = open_index + 1;
        let mut stack = vec![GroupEnd::Curly];
        let mut index = content_start;
        while index < end {
            let Some(token) = self.token(index) else {
                break;
            };
            match &token.kind {
                TokenKind::LeftCurly | TokenKind::LeftParen | TokenKind::LeftSquare
                | TokenKind::Function(_) => {
                    push_group(&mut stack, &token.kind);
                    index += 1;
                }
                TokenKind::RightParen | TokenKind::RightSquare | TokenKind::RightCurly => {
                    let closes_root = stack.len() == 1
                        && matches!(
                            (&token.kind, stack.last()),
                            (TokenKind::RightCurly, Some(GroupEnd::Curly))
                        );
                    if closes_root {
                        return (content_start, index, index + 1);
                    }
                    close_group(&mut stack, &token.kind);
                    index += 1;
                }
                TokenKind::Eof => break,
                _ => index += 1,
            }
        }
        (content_start, end.min(self.tokens.len()), end.min(self.tokens.len()))
    }

    fn parse_declaration_list(&self, start: usize, end: usize) -> Vec<Declaration> {
        let mut declarations = Vec::new();
        let mut segment_start = start;
        let mut stack = Vec::new();
        let mut index = start;
        while index < end {
            let Some(token) = self.token(index) else {
                break;
            };
            match &token.kind {
                TokenKind::Semicolon if stack.is_empty() => {
                    if let Some(declaration) = self.parse_declaration(segment_start, index) {
                        declarations.push(declaration);
                    }
                    segment_start = index + 1;
                    index += 1;
                }
                TokenKind::LeftCurly | TokenKind::LeftParen | TokenKind::LeftSquare
                | TokenKind::Function(_) => {
                    push_group(&mut stack, &token.kind);
                    index += 1;
                }
                TokenKind::RightParen | TokenKind::RightSquare | TokenKind::RightCurly => {
                    close_group(&mut stack, &token.kind);
                    index += 1;
                }
                TokenKind::Eof => break,
                _ => index += 1,
            }
        }
        if segment_start < end {
            if let Some(declaration) = self.parse_declaration(segment_start, end) {
                declarations.push(declaration);
            }
        }
        declarations
    }

    fn parse_declaration(&self, start: usize, end: usize) -> Option<Declaration> {
        let mut index = start;
        while index < end
            && matches!(self.token(index).map(|token| &token.kind), Some(TokenKind::Whitespace))
        {
            index += 1;
        }
        let TokenKind::Ident(name) = self.token(index)?.kind.clone() else {
            return None;
        };
        index += 1;
        while index < end
            && matches!(self.token(index).map(|token| &token.kind), Some(TokenKind::Whitespace))
        {
            index += 1;
        }
        if !matches!(
            self.token(index).map(|token| &token.kind),
            Some(TokenKind::Colon)
        ) {
            return None;
        }
        index += 1;
        let custom = name.starts_with("--");
        let name = if custom {
            name
        } else {
            name.to_ascii_lowercase()
        };
        let mut value_start = index;
        while value_start < end
            && matches!(
                self.token(value_start).map(|token| &token.kind),
                Some(TokenKind::Whitespace)
            )
        {
            value_start += 1;
        }
        let mut value_end = end;
        while value_end > value_start
            && matches!(
                self.token(value_end - 1).map(|token| &token.kind),
                Some(TokenKind::Whitespace)
            )
        {
            value_end -= 1;
        }
        let mut important = false;
        let mut top_level = Vec::new();
        let mut stack = Vec::new();
        let mut cursor = value_start;
        while cursor < value_end {
            let Some(token) = self.token(cursor) else {
                break;
            };
            match &token.kind {
                TokenKind::LeftCurly | TokenKind::LeftParen | TokenKind::LeftSquare
                | TokenKind::Function(_) => {
                    if stack.is_empty() {
                        top_level.push(cursor);
                    }
                    push_group(&mut stack, &token.kind);
                    cursor += 1;
                }
                TokenKind::RightParen | TokenKind::RightSquare | TokenKind::RightCurly => {
                    close_group(&mut stack, &token.kind);
                    if stack.is_empty() {
                        top_level.push(cursor);
                    }
                    cursor += 1;
                }
                TokenKind::Whitespace => cursor += 1,
                _ => {
                    if stack.is_empty() {
                        top_level.push(cursor);
                    }
                    cursor += 1;
                }
            }
        }
        if top_level.len() >= 2 {
            let last = top_level[top_level.len() - 1];
            let previous = top_level[top_level.len() - 2];
            let last_important = matches!(
                self.token(last).map(|token| &token.kind),
                Some(TokenKind::Ident(value)) if value.eq_ignore_ascii_case("important")
            );
            let previous_bang = matches!(
                self.token(previous).map(|token| &token.kind),
                Some(TokenKind::Delim('!'))
            );
            if last_important && previous_bang {
                important = true;
                value_end = previous;
                while value_end > value_start
                    && matches!(
                        self.token(value_end - 1).map(|token| &token.kind),
                        Some(TokenKind::Whitespace)
                    )
                {
                    value_end -= 1;
                }
            }
        }
        let tokens = if value_start <= value_end {
            self.tokens[value_start..value_end].to_vec()
        } else {
            Vec::new()
        };
        let value = serialize_tokens(&tokens);
        Some(Declaration {
            name,
            tokens,
            value,
            important,
            custom,
        })
    }
}

fn parse_import_prelude(prelude: &str) -> Option<ImportRule> {
    let source = preprocess(prelude);
    let tokens = Tokenizer::from_preprocessed(source).tokenize();
    let mut index = 0usize;
    while matches!(tokens.get(index).map(|token| &token.kind), Some(TokenKind::Whitespace)) {
        index += 1;
    }
    let token = tokens.get(index)?;
    let (href, mut next) = match &token.kind {
        TokenKind::String(value) | TokenKind::Url(value) => (value.clone(), index + 1),
        TokenKind::Function(name) if name.eq_ignore_ascii_case("url") => {
            let mut cursor = index + 1;
            while matches!(tokens.get(cursor).map(|token| &token.kind), Some(TokenKind::Whitespace)) {
                cursor += 1;
            }
            let href = match tokens.get(cursor).map(|token| &token.kind) {
                Some(TokenKind::String(value)) => value.clone(),
                _ => return None,
            };
            cursor += 1;
            while matches!(tokens.get(cursor).map(|token| &token.kind), Some(TokenKind::Whitespace)) {
                cursor += 1;
            }
            if !matches!(
                tokens.get(cursor).map(|token| &token.kind),
                Some(TokenKind::RightParen)
            ) {
                return None;
            }
            (href, cursor + 1)
        }
        _ => return None,
    };
    while matches!(tokens.get(next).map(|token| &token.kind), Some(TokenKind::Whitespace)) {
        next += 1;
    }
    let mut media = String::new();
    for token in &tokens[next..] {
        if token.is_eof() {
            break;
        }
        media.push_str(&token.to_css_string());
    }
    media = media.trim().to_owned();
    Some(ImportRule { href, media })
}

pub fn serialize_tokens(tokens: &[Token]) -> String {
    let mut output = String::new();
    for token in tokens {
        if token.is_eof() {
            break;
        }
        output.push_str(&token.to_css_string());
    }
    output
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaContext {
    pub media_type: String,
    pub width: f64,
    pub height: f64,
    pub color_scheme_dark: bool,
    pub reduced_motion: bool,
}

impl Default for MediaContext {
    fn default() -> Self {
        Self {
            media_type: "screen".to_owned(),
            width: 1024.0,
            height: 768.0,
            color_scheme_dark: false,
            reduced_motion: false,
        }
    }
}

pub fn supports_condition_matches(condition: &str) -> bool {
    let source = preprocess(condition);
    let tokens = Tokenizer::from_preprocessed(source).tokenize();
    let mut index = 0usize;
    eval_supports_condition(&tokens, &mut index, 0)
}

fn eval_supports_condition(tokens: &[Token], index: &mut usize, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    skip_supports_whitespace(tokens, index);
    if is_supports_ident(tokens, *index, "not") {
        *index += 1;
        let value = eval_supports_in_parens(tokens, index, depth + 1);
        return !value;
    }
    let mut result = eval_supports_in_parens(tokens, index, depth);
    loop {
        skip_supports_whitespace(tokens, index);
        if is_supports_ident(tokens, *index, "and") {
            *index += 1;
            let next = eval_supports_in_parens(tokens, index, depth);
            result = result && next;
        } else if is_supports_ident(tokens, *index, "or") {
            *index += 1;
            let next = eval_supports_in_parens(tokens, index, depth);
            result = result || next;
        } else {
            break;
        }
    }
    result
}

fn skip_supports_whitespace(tokens: &[Token], index: &mut usize) {
    while matches!(
        tokens.get(*index).map(|token| &token.kind),
        Some(TokenKind::Whitespace)
    ) {
        *index += 1;
    }
}

fn is_supports_ident(tokens: &[Token], index: usize, expected: &str) -> bool {
    matches!(
        tokens.get(index).map(|token| &token.kind),
        Some(TokenKind::Ident(value)) if value.eq_ignore_ascii_case(expected)
    )
}

fn eval_supports_in_parens(tokens: &[Token], index: &mut usize, depth: usize) -> bool {
    skip_supports_whitespace(tokens, index);
    let Some(token) = tokens.get(*index) else {
        return false;
    };
    if let TokenKind::Function(name) = &token.kind {
        if name.eq_ignore_ascii_case("selector") {
            let mut level = 1usize;
            let mut cursor = *index + 1;
            while let Some(current) = tokens.get(cursor) {
                match current.kind {
                    TokenKind::Function(_) | TokenKind::LeftParen => level += 1,
                    TokenKind::RightParen => {
                        level -= 1;
                        if level == 0 {
                            *index = cursor + 1;
                            return true;
                        }
                    }
                    TokenKind::Eof => break,
                    _ => {}
                }
                cursor += 1;
            }
            *index = cursor;
            return false;
        }
        *index += 1;
        return false;
    }
    if !matches!(token.kind, TokenKind::LeftParen) {
        *index += 1;
        return false;
    }
    let inner_start = *index + 1;
    let mut level = 1usize;
    let mut cursor = inner_start;
    let mut inner_end = inner_start;
    while let Some(current) = tokens.get(cursor) {
        match current.kind {
            TokenKind::Function(_) | TokenKind::LeftParen => level += 1,
            TokenKind::RightParen => {
                level -= 1;
                if level == 0 {
                    inner_end = cursor;
                    *index = cursor + 1;
                    break;
                }
            }
            TokenKind::Eof => {
                inner_end = cursor;
                *index = cursor;
                break;
            }
            _ => {}
        }
        cursor += 1;
    }
    let inner = &tokens[inner_start..inner_end];
    if depth > 32 {
        return false;
    }
    supports_declaration_supported(inner)
}

fn supports_declaration_supported(tokens: &[Token]) -> bool {
    let Some(colon) = tokens
        .iter()
        .position(|token| matches!(token.kind, TokenKind::Colon))
    else {
        return false;
    };
    let Some(name_token) = trim_tokens(&tokens[..colon]).first() else {
        return false;
    };
    let TokenKind::Ident(name) = &name_token.kind else {
        return false;
    };
    let value = trim_tokens(&tokens[colon + 1..]).to_vec();
    let declaration = Declaration {
        name: name.to_ascii_lowercase(),
        value: serialize_tokens(&value),
        tokens: value,
        important: false,
        custom: false,
    };
    !crate::expand::expand_declaration(&declaration, false, crate::value::ViewportSize::default())
        .is_empty()
}

pub fn media_query_matches(query: &str, context: &MediaContext) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    trimmed
        .split(',')
        .any(|part| single_media_query_matches(part.trim(), context))
}

fn single_media_query_matches(query: &str, context: &MediaContext) -> bool {
    if query.is_empty() {
        return true;
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    for c in query.chars() {
        match c {
            '(' => {
                depth += 1;
                current.push(c);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    let mut negate = false;
    let mut index = 0usize;
    if tokens.first().is_some_and(|token| token.eq_ignore_ascii_case("not")) {
        negate = true;
        index += 1;
    } else if tokens.first().is_some_and(|token| token.eq_ignore_ascii_case("only")) {
        index += 1;
    }
    let mut result = true;
    let mut saw_term = false;
    while index < tokens.len() {
        let token = tokens[index].as_str();
        if token.eq_ignore_ascii_case("and") {
            index += 1;
            continue;
        }
        if token.eq_ignore_ascii_case("or") {
            index += 1;
            continue;
        }
        if token.starts_with('(') && token.ends_with(')') {
            saw_term = true;
            let inner = &token[1..token.len() - 1];
            if !media_feature_matches(inner, context) {
                result = false;
            }
        } else {
            saw_term = true;
            let lower = token.to_ascii_lowercase();
            if lower != "all" && lower != context.media_type.to_ascii_lowercase() {
                result = false;
            }
        }
        index += 1;
    }
    if !saw_term {
        result = true;
    }
    if negate {
        !result
    } else {
        result
    }
}

fn media_feature_matches(feature: &str, context: &MediaContext) -> bool {
    let feature = feature.trim();
    if feature.is_empty() {
        return false;
    }
    let lower = feature.to_ascii_lowercase();
    if lower == "color" || lower == "hover" || lower == "pointer" {
        return true;
    }
    if lower == "monochrome" || lower == "grid" {
        return false;
    }
    if lower == "prefers-color-scheme: dark" {
        return context.color_scheme_dark;
    }
    if lower == "prefers-color-scheme: light" {
        return !context.color_scheme_dark;
    }
    if lower == "prefers-reduced-motion: reduce" {
        return context.reduced_motion;
    }
    if lower == "prefers-reduced-motion: no-preference" {
        return !context.reduced_motion;
    }
    if lower == "orientation: landscape" {
        return context.width >= context.height;
    }
    if lower == "orientation: portrait" {
        return context.height > context.width;
    }
    let Some((name, value)) = lower.split_once(':') else {
        return false;
    };
    let name = name.trim();
    let value = value.trim();
    let Some(length) = parse_media_length(value) else {
        return false;
    };
    match name {
        "width" => (context.width - length).abs() < f64::EPSILON,
        "min-width" => context.width >= length,
        "max-width" => context.width <= length,
        "height" => (context.height - length).abs() < f64::EPSILON,
        "min-height" => context.height >= length,
        "max-height" => context.height <= length,
        "device-width" => (context.width - length).abs() < f64::EPSILON,
        "min-device-width" => context.width >= length,
        "max-device-width" => context.width <= length,
        "device-height" => (context.height - length).abs() < f64::EPSILON,
        "min-device-height" => context.height >= length,
        "max-device-height" => context.height <= length,
        _ => false,
    }
}

fn parse_media_length(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Some(number) = value.strip_suffix("px") {
        return number.trim().parse::<f64>().ok();
    }
    if let Some(number) = value.strip_suffix("em") {
        return number.trim().parse::<f64>().ok().map(|number| number * 16.0);
    }
    if let Some(number) = value.strip_suffix("rem") {
        return number.trim().parse::<f64>().ok().map(|number| number * 16.0);
    }
    if let Some(number) = value.strip_suffix("vw") {
        return number.trim().parse::<f64>().ok().map(|number| number * 10.24);
    }
    if let Some(number) = value.strip_suffix("vh") {
        return number.trim().parse::<f64>().ok().map(|number| number * 7.68);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_style_rules_media_imports_and_custom_properties() {
        let css = r#"
            @import url("base.css") screen and (min-width: 100px);
            @media screen and (min-width: 500px) {
                .a > .b { color: red; --raw: { a: b; c: d }; }
            }
            div, span { width: 10px !important; background: url(x.png); }
            @supports (display: grid) { .x { display: grid; } }
        "#;
        let sheet = Stylesheet::parse(css);
        assert_eq!(sheet.imports().len(), 1);
        assert_eq!(sheet.imports()[0].href, "base.css");
        assert_eq!(sheet.imports()[0].media, "screen and (min-width: 100px)");
        assert!(matches!(sheet.rules[1], Rule::Media(_)));
        let Rule::Media(media) = &sheet.rules[1] else {
            panic!();
        };
        assert_eq!(media.rules.len(), 1);
        let Rule::Style(style) = &media.rules[0] else {
            panic!();
        };
        let custom = style
            .declarations
            .iter()
            .find(|declaration| declaration.name == "--raw")
            .unwrap();
        assert!(custom.custom);
        assert_eq!(custom.value, "{ a: b; c: d }");
        let Rule::Style(style) = &sheet.rules[2] else {
            panic!();
        };
        let width = style
            .declarations
            .iter()
            .find(|declaration| declaration.name == "width")
            .unwrap();
        assert!(width.important);
        assert_eq!(width.value, "10px");
        let Rule::Supports(supports) = &sheet.rules[3] else {
            panic!();
        };
        assert_eq!(supports.condition, "(display: grid)");
        assert_eq!(supports.rules.len(), 1);
        assert!(supports_condition_matches("(display: grid)"));
        assert!(!supports_condition_matches("(made-up-prop: 1)"));
        assert!(supports_condition_matches("not (made-up-prop: 1)"));
        assert!(supports_condition_matches("(display: flex) and (color: red)"));
    }

    #[test]
    fn inline_style_handles_nested_blocks_and_important() {
        let declarations = parse_inline_style(
            "color: red; font-family: 'a;b'; --x: foo(; ) !important; width: calc(100% - 2px); broken",
        );
        assert_eq!(declarations.len(), 4);
        assert_eq!(declarations[0].name, "color");
        assert_eq!(declarations[1].value, "\"a;b\"");
        assert_eq!(declarations[2].name, "--x");
        assert!(declarations[2].important);
        assert!(declarations[2].tokens.len() > 1);
        assert_eq!(declarations[3].value, "calc(100% - 2px)");
    }

    #[test]
    fn malformed_input_is_recovered_without_panics() {
        let css = "div { color: red; } @media { .a { } } } } p { ; ; width: } url( .x { color: blue }";
        let sheet = Stylesheet::parse(css);
        assert!(!sheet.rules.is_empty());
        let deep = "{".repeat(5000);
        let _ = Stylesheet::parse(&deep);
        let nested = format!("{} .a {{ color: red }}", "(".repeat(2000));
        let _ = Stylesheet::parse(&nested);
        let _ = parse_inline_style(&";".repeat(1000));
        let _ = parse_inline_style(&"a: (".repeat(2000));
    }

    #[test]
    fn media_queries_match_viewport_and_type() {
        let context = MediaContext {
            width: 800.0,
            ..MediaContext::default()
        };
        assert!(media_query_matches("screen", &context));
        assert!(media_query_matches("screen and (min-width: 500px)", &context));
        assert!(!media_query_matches("print", &context));
        assert!(media_query_matches("print, screen and (max-width: 1000px)", &context));
        assert!(media_query_matches("not print", &context));
        assert!(!media_query_matches("(min-width: 1200px)", &context));
    }
}
