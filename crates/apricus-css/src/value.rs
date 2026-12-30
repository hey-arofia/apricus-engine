use crate::tokenizer::{Token, TokenKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
    Paren,
    Square,
    Curly,
}

fn group_opening(kind: &TokenKind) -> Option<Group> {
    match kind {
        TokenKind::Function(_) | TokenKind::LeftParen => Some(Group::Paren),
        TokenKind::LeftSquare => Some(Group::Square),
        TokenKind::LeftCurly => Some(Group::Curly),
        _ => None,
    }
}

fn group_closing(kind: &TokenKind) -> Option<Group> {
    match kind {
        TokenKind::RightParen => Some(Group::Paren),
        TokenKind::RightSquare => Some(Group::Square),
        TokenKind::RightCurly => Some(Group::Curly),
        _ => None,
    }
}

pub fn trim_tokens(mut tokens: &[Token]) -> &[Token] {
    while let Some(token) = tokens.first() {
        if matches!(token.kind, TokenKind::Whitespace | TokenKind::Eof) {
            tokens = &tokens[1..];
        } else {
            break;
        }
    }
    while let Some(token) = tokens.last() {
        if matches!(token.kind, TokenKind::Whitespace | TokenKind::Eof) {
            tokens = &tokens[..tokens.len() - 1];
        } else {
            break;
        }
    }
    tokens
}

pub fn single_token(tokens: &[Token]) -> Option<&Token> {
    let trimmed = trim_tokens(tokens);
    if trimmed.len() == 1 {
        trimmed.first()
    } else {
        None
    }
}

pub fn split_components(tokens: &[Token]) -> Vec<&[Token]> {
    let mut components = Vec::new();
    let mut start: Option<usize> = None;
    let mut stack: Vec<Group> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.is_eof() {
            break;
        }
        if matches!(token.kind, TokenKind::Whitespace) && stack.is_empty() {
            if let Some(component_start) = start.take() {
                let slice = trim_tokens(&tokens[component_start..index]);
                if !slice.is_empty() {
                    components.push(slice);
                }
            }
            continue;
        }
        if start.is_none() {
            start = Some(index);
        }
        if let Some(group) = group_opening(&token.kind) {
            stack.push(group);
        } else if let Some(group) = group_closing(&token.kind) {
            if let Some(position) = stack.iter().rposition(|entry| *entry == group) {
                stack.truncate(position);
            }
        }
    }
    if let Some(component_start) = start {
        let slice = trim_tokens(&tokens[component_start..]);
        if !slice.is_empty() {
            components.push(slice);
        }
    }
    components
}

pub fn split_commas(tokens: &[Token]) -> Vec<&[Token]> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut stack: Vec<Group> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.is_eof() {
            break;
        }
        if let Some(group) = group_opening(&token.kind) {
            stack.push(group);
            continue;
        }
        if let Some(group) = group_closing(&token.kind) {
            if let Some(position) = stack.iter().rposition(|entry| *entry == group) {
                stack.truncate(position);
            }
            continue;
        }
        if matches!(token.kind, TokenKind::Comma) && stack.is_empty() {
            parts.push(trim_tokens(&tokens[start..index]));
            start = index + 1;
        }
    }
    let end = tokens
        .iter()
        .position(|token| token.is_eof())
        .unwrap_or(tokens.len());
    if start <= end {
        parts.push(trim_tokens(&tokens[start..end]));
    }
    parts
}

pub fn function_parts(tokens: &[Token]) -> Option<(&str, &[Token])> {
    let trimmed = trim_tokens(tokens);
    let first = trimmed.first()?;
    let TokenKind::Function(name) = &first.kind else {
        return None;
    };
    let mut depth = 1usize;
    for (index, token) in trimmed.iter().enumerate().skip(1) {
        match &token.kind {
            TokenKind::Function(_) | TokenKind::LeftParen => depth += 1,
            TokenKind::RightParen => {
                depth -= 1;
                if depth == 0 {
                    let rest = trim_tokens(&trimmed[index + 1..]);
                    if !rest.is_empty() {
                        return None;
                    }
                    return Some((name, &trimmed[1..index]));
                }
            }
            TokenKind::LeftSquare | TokenKind::LeftCurly => depth += 1,
            TokenKind::RightSquare | TokenKind::RightCurly => {
                depth = depth.saturating_sub(1);
            }
            TokenKind::Eof => break,
            _ => {}
        }
    }
    None
}

pub fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let value = if value == 0.0 { 0.0 } else { value };
    if (value - value.round()).abs() < 1e-9 {
        return format!("{}", value.round() as i64);
    }
    let mut text = format!("{:.6}", value);
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

pub fn format_px(value: f64) -> String {
    format!("{}px", format_number(value))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LengthUnit {
    Px,
    Em,
    Rem,
    Ex,
    Ch,
    Vw,
    Vh,
    Vmin,
    Vmax,
    Cm,
    Mm,
    In,
    Pt,
    Pc,
}

impl LengthUnit {
    pub fn parse(unit: &str) -> Option<Self> {
        match unit.to_ascii_lowercase().as_str() {
            "px" => Some(Self::Px),
            "em" => Some(Self::Em),
            "rem" => Some(Self::Rem),
            "ex" => Some(Self::Ex),
            "ch" => Some(Self::Ch),
            "vw" => Some(Self::Vw),
            "vh" => Some(Self::Vh),
            "vmin" => Some(Self::Vmin),
            "vmax" => Some(Self::Vmax),
            "cm" => Some(Self::Cm),
            "mm" => Some(Self::Mm),
            "in" => Some(Self::In),
            "pt" => Some(Self::Pt),
            "pc" => Some(Self::Pc),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Length {
    pub value: f64,
    pub unit: LengthUnit,
}

impl Length {
    pub fn new(value: f64, unit: LengthUnit) -> Self {
        Self { value, unit }
    }

    pub fn px(value: f64) -> Self {
        Self {
            value,
            unit: LengthUnit::Px,
        }
    }

    pub fn parse_dimension(value: f64, unit: &str) -> Option<Self> {
        LengthUnit::parse(unit).map(|unit| Self { value, unit })
    }

    pub fn to_px(self, font_size: f64, viewport: ViewportSize) -> f64 {
        match self.unit {
            LengthUnit::Px => self.value,
            LengthUnit::Em => self.value * font_size,
            LengthUnit::Rem => self.value * 16.0,
            LengthUnit::Ex => self.value * font_size * 0.5,
            LengthUnit::Ch => self.value * font_size * 0.5,
            LengthUnit::Vw => self.value * viewport.width / 100.0,
            LengthUnit::Vh => self.value * viewport.height / 100.0,
            LengthUnit::Vmin => self.value * viewport.width.min(viewport.height) / 100.0,
            LengthUnit::Vmax => self.value * viewport.width.max(viewport.height) / 100.0,
            LengthUnit::Cm => self.value * 96.0 / 2.54,
            LengthUnit::Mm => self.value * 96.0 / 25.4,
            LengthUnit::In => self.value * 96.0,
            LengthUnit::Pt => self.value * 96.0 / 72.0,
            LengthUnit::Pc => self.value * 16.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportSize {
    pub width: f64,
    pub height: f64,
}

impl Default for ViewportSize {
    fn default() -> Self {
        Self {
            width: 1024.0,
            height: 768.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Distance {
    Auto,
    None,
    Length(Length),
    Percent(f64),
}

impl Distance {
    pub fn to_px(self, font_size: f64, viewport: ViewportSize) -> Option<f64> {
        match self {
            Self::Length(length) => Some(length.to_px(font_size, viewport)),
            Self::Percent(percent) => Some(percent / 100.0 * viewport.width),
            Self::Auto | Self::None => None,
        }
    }

    pub fn format(self, font_size: f64, viewport: ViewportSize) -> String {
        match self {
            Self::Auto => "auto".to_owned(),
            Self::None => "none".to_owned(),
            Self::Length(length) => format_px(length.to_px(font_size, viewport)),
            Self::Percent(percent) => format!("{}%", format_number(percent)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CalcQuantity {
    Number(f64),
    Length(f64),
    Percent(f64),
}

impl CalcQuantity {
    fn add(self, other: Self, subtract: bool) -> Option<Self> {
        let sign = if subtract { -1.0 } else { 1.0 };
        match (self, other) {
            (Self::Number(left), Self::Number(right)) => Some(Self::Number(left + sign * right)),
            (Self::Length(left), Self::Length(right)) => Some(Self::Length(left + sign * right)),
            (Self::Percent(left), Self::Percent(right)) => {
                Some(Self::Percent(left + sign * right))
            }
            _ => None,
        }
    }

    fn multiply(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Number(left), Self::Number(right)) => Some(Self::Number(left * right)),
            (Self::Number(left), Self::Length(right)) => Some(Self::Length(left * right)),
            (Self::Length(left), Self::Number(right)) => Some(Self::Length(left * right)),
            (Self::Number(left), Self::Percent(right)) => Some(Self::Percent(left * right)),
            (Self::Percent(left), Self::Number(right)) => Some(Self::Percent(left * right)),
            _ => None,
        }
    }

    fn divide(self, other: Self) -> Option<Self> {
        let Self::Number(divisor) = other else {
            return None;
        };
        if divisor == 0.0 {
            return None;
        }
        match self {
            Self::Number(value) => Some(Self::Number(value / divisor)),
            Self::Length(value) => Some(Self::Length(value / divisor)),
            Self::Percent(value) => Some(Self::Percent(value / divisor)),
        }
    }

    fn negate(self) -> Self {
        match self {
            Self::Number(value) => Self::Number(-value),
            Self::Length(value) => Self::Length(-value),
            Self::Percent(value) => Self::Percent(-value),
        }
    }
}

struct CalcParser<'a> {
    tokens: Vec<&'a Token>,
    pos: usize,
    depth: usize,
    font_size: f64,
    viewport: ViewportSize,
}

impl<'a> CalcParser<'a> {
    fn new(tokens: &'a [Token], font_size: f64, viewport: ViewportSize) -> Self {
        Self {
            tokens: tokens
                .iter()
                .filter(|token| {
                    !matches!(token.kind, TokenKind::Whitespace | TokenKind::Eof)
                })
                .collect(),
            pos: 0,
            depth: 0,
            font_size,
            viewport,
        }
    }

    fn peek(&self) -> Option<&TokenKind> {
        self.tokens.get(self.pos).map(|token| &token.kind)
    }

    fn advance(&mut self) -> Option<&'a Token> {
        let token = self.tokens.get(self.pos).copied();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn parse_expression(&mut self) -> Option<CalcQuantity> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let mut value = self.parse_term()?;
        loop {
            let subtract = match self.peek() {
                Some(TokenKind::Delim('+')) => false,
                Some(TokenKind::Delim('-')) => true,
                _ => break,
            };
            self.pos += 1;
            let right = self.parse_term()?;
            value = value.add(right, subtract)?;
        }
        self.depth -= 1;
        Some(value)
    }

    fn parse_term(&mut self) -> Option<CalcQuantity> {
        let mut value = self.parse_factor()?;
        loop {
            let multiply = match self.peek() {
                Some(TokenKind::Delim('*')) => true,
                Some(TokenKind::Delim('/')) => false,
                _ => break,
            };
            self.pos += 1;
            let right = self.parse_factor()?;
            value = if multiply {
                value.multiply(right)?
            } else {
                value.divide(right)?
            };
        }
        Some(value)
    }

    fn parse_factor(&mut self) -> Option<CalcQuantity> {
        match self.peek() {
            Some(TokenKind::Delim('+')) => {
                self.pos += 1;
                self.parse_factor()
            }
            Some(TokenKind::Delim('-')) => {
                self.pos += 1;
                Some(self.parse_factor()?.negate())
            }
            _ => self.parse_atom(),
        }
    }

    fn parse_atom(&mut self) -> Option<CalcQuantity> {
        let kind = self.peek()?.clone();
        match kind {
            TokenKind::Number(number) => {
                self.pos += 1;
                Some(CalcQuantity::Number(number.value))
            }
            TokenKind::Percentage(number) => {
                self.pos += 1;
                Some(CalcQuantity::Percent(number.value))
            }
            TokenKind::Dimension { number, unit } => {
                self.pos += 1;
                let length = Length::parse_dimension(number.value, &unit)?;
                Some(CalcQuantity::Length(
                    length.to_px(self.font_size, self.viewport),
                ))
            }
            TokenKind::Function(name) if name.eq_ignore_ascii_case("calc") => {
                self.pos += 1;
                let value = self.parse_expression()?;
                match self.advance().map(|token| &token.kind) {
                    Some(TokenKind::RightParen) => Some(value),
                    _ => None,
                }
            }
            TokenKind::LeftParen => {
                self.pos += 1;
                let value = self.parse_expression()?;
                match self.advance().map(|token| &token.kind) {
                    Some(TokenKind::RightParen) => Some(value),
                    _ => None,
                }
            }
            TokenKind::Ident(name) if name.eq_ignore_ascii_case("pi") => {
                self.pos += 1;
                Some(CalcQuantity::Number(std::f64::consts::PI))
            }
            _ => None,
        }
    }
}

pub fn parse_calc_quantity(
    component: &[Token],
    font_size: f64,
    viewport: ViewportSize,
) -> Option<CalcQuantity> {
    let (name, inner) = function_parts(component)?;
    if !name.eq_ignore_ascii_case("calc") {
        return None;
    }
    let mut parser = CalcParser::new(inner, font_size, viewport);
    let value = parser.parse_expression()?;
    if parser.pos != parser.tokens.len() {
        return None;
    }
    Some(value)
}

pub fn parse_distance(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    allow_percent: bool,
    font_size: f64,
    viewport: ViewportSize,
) -> Option<Distance> {
    let trimmed = trim_tokens(tokens);
    if trimmed.is_empty() {
        return None;
    }
    if let Some((name, _)) = function_parts(trimmed) {
        if !name.eq_ignore_ascii_case("calc") {
            return None;
        }
        return match parse_calc_quantity(trimmed, font_size, viewport)? {
            CalcQuantity::Length(px) => Some(Distance::Length(Length::px(px))),
            CalcQuantity::Percent(percent) if allow_percent => Some(Distance::Percent(percent)),
            _ => None,
        };
    }
    let token = single_token(trimmed)?;
    match &token.kind {
        TokenKind::Ident(value) => match value.to_ascii_lowercase().as_str() {
            "auto" => Some(Distance::Auto),
            "none" => Some(Distance::None),
            _ => None,
        },
        TokenKind::Number(number) if number.value == 0.0 || (quirks && allow_quirky) => {
            Some(Distance::Length(Length::px(number.value)))
        }
        TokenKind::Percentage(number) if allow_percent => Some(Distance::Percent(number.value)),
        TokenKind::Dimension { number, unit } => {
            Length::parse_dimension(number.value, unit).map(Distance::Length)
        }
        _ => None,
    }
}

pub fn parse_quirky_number_like(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
) -> Option<f64> {
    let token = single_token(trim_tokens(tokens))?;
    match &token.kind {
        TokenKind::Number(number) if quirks && allow_quirky => Some(number.value),
        _ => None,
    }
}

pub fn parse_number_token(tokens: &[Token]) -> Option<f64> {
    let token = single_token(trim_tokens(tokens))?;
    match &token.kind {
        TokenKind::Number(number) => Some(number.value),
        TokenKind::Percentage(number) => Some(number.value),
        TokenKind::Function(_) => match parse_calc_quantity(trim_tokens(tokens), 16.0, ViewportSize::default())? {
            CalcQuantity::Number(value) => Some(value),
            CalcQuantity::Percent(value) => Some(value / 100.0),
            CalcQuantity::Length(_) => None,
        },
        _ => None,
    }
}

pub fn parse_angle_degrees(tokens: &[Token]) -> Option<f64> {
    let trimmed = trim_tokens(tokens);
    if let Some((name, _)) = function_parts(trimmed) {
        if !name.eq_ignore_ascii_case("calc") {
            return None;
        }
        return match parse_calc_quantity(trimmed, 16.0, ViewportSize::default())? {
            CalcQuantity::Number(value) => Some(value),
            _ => None,
        };
    }
    let token = single_token(trimmed)?;
    match &token.kind {
        TokenKind::Number(number) => Some(number.value),
        TokenKind::Dimension { number, unit } => {
            let value = match unit.to_ascii_lowercase().as_str() {
                "deg" => number.value,
                "grad" => number.value * 0.9,
                "rad" => number.value.to_degrees(),
                "turn" => number.value * 360.0,
                _ => return None,
            };
            Some(value)
        }
        _ => None,
    }
}
