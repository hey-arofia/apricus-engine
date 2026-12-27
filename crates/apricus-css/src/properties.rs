use crate::color::{parse_color_spec, ColorSpec};
use crate::parser::serialize_tokens;
use crate::tokenizer::{Token, TokenKind};
use crate::value::{
    format_number, function_parts, parse_distance, single_token, split_commas, split_components,
    trim_tokens, Distance, Length, ViewportSize,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CssWide {
    Initial,
    Inherit,
    Unset,
    Revert,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WidthSpec {
    Thin,
    Medium,
    Thick,
    Length(Length),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpacingSpec {
    Normal,
    Length(Length),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RectArg {
    Auto,
    Length(Length),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectSpec {
    pub top: RectArg,
    pub right: RectArg,
    pub bottom: RectArg,
    pub left: RectArg,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PositionSpec {
    Keyword(String),
    Length(Length),
    Percent(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpecValue {
    Color(ColorSpec),
    Distance(Distance),
    Width(WidthSpec),
    Spacing(SpacingSpec),
    Keyword(String),
    StringValue(String),
    Rect(RectSpec),
    BorderSpacing(Length, Length),
    BackgroundPosition(Vec<PositionSpec>),
    FontFamily(String),
    Custom { tokens: Vec<Token>, text: String },
    CssWide(CssWide),
}

pub fn css_wide_keyword(tokens: &[Token]) -> Option<CssWide> {
    let token = single_token(trim_tokens(tokens))?;
    let TokenKind::Ident(value) = &token.kind else {
        return None;
    };
    match value.to_ascii_lowercase().as_str() {
        "initial" => Some(CssWide::Initial),
        "inherit" => Some(CssWide::Inherit),
        "unset" => Some(CssWide::Unset),
        "revert" => Some(CssWide::Revert),
        _ => None,
    }
}

pub fn parse_color_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
) -> Option<SpecValue> {
    parse_color_spec(tokens, quirks, allow_quirky).map(SpecValue::Color)
}

pub fn parse_distance_property(
    tokens: &[Token],
    quirks: bool,
    allow_percent: bool,
    allow_quirky: bool,
    allow_auto: bool,
    allow_none: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let distance = parse_distance(tokens, quirks, allow_quirky, allow_percent, 16.0, viewport)?;
    match distance {
        Distance::Auto if !allow_auto => None,
        Distance::None if !allow_none => None,
        other => Some(SpecValue::Distance(other)),
    }
}

pub fn parse_width_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if let Some(token) = single_token(trimmed) {
        if let TokenKind::Ident(value) = &token.kind {
            match value.to_ascii_lowercase().as_str() {
                "thin" => return Some(SpecValue::Width(WidthSpec::Thin)),
                "medium" => return Some(SpecValue::Width(WidthSpec::Medium)),
                "thick" => return Some(SpecValue::Width(WidthSpec::Thick)),
                _ => {}
            }
        }
    }
    let distance = parse_distance(trimmed, quirks, allow_quirky, false, 16.0, viewport)?;
    match distance {
        Distance::Length(length) => Some(SpecValue::Width(WidthSpec::Length(length))),
        _ => None,
    }
}

pub fn parse_spacing_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if let Some(token) = single_token(trimmed) {
        if let TokenKind::Ident(value) = &token.kind {
            if value.eq_ignore_ascii_case("normal") {
                return Some(SpecValue::Spacing(SpacingSpec::Normal));
            }
        }
    }
    let distance = parse_distance(trimmed, quirks, allow_quirky, false, 16.0, viewport)?;
    match distance {
        Distance::Length(length) => Some(SpecValue::Spacing(SpacingSpec::Length(length))),
        _ => None,
    }
}

pub fn parse_vertical_align_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if let Some(token) = single_token(trimmed) {
        if let TokenKind::Ident(value) = &token.kind {
            let lower = value.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "baseline"
                    | "sub"
                    | "super"
                    | "text-top"
                    | "text-bottom"
                    | "middle"
                    | "top"
                    | "bottom"
            ) {
                return Some(SpecValue::Keyword(lower));
            }
        }
    }
    let distance = parse_distance(trimmed, quirks, allow_quirky, true, 16.0, viewport)?;
    match distance {
        Distance::Length(_) | Distance::Percent(_) => Some(SpecValue::Distance(distance)),
        _ => None,
    }
}

pub fn parse_background_position_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let components = split_components(tokens);
    if components.is_empty() || components.len() > 4 {
        return None;
    }
    let mut values = Vec::new();
    for component in components {
        if let Some(token) = single_token(trim_tokens(component)) {
            if let TokenKind::Ident(value) = &token.kind {
                let lower = value.to_ascii_lowercase();
                if matches!(lower.as_str(), "left" | "right" | "top" | "bottom" | "center") {
                    values.push(PositionSpec::Keyword(lower));
                    continue;
                }
            }
        }
        let distance =
            parse_distance(component, quirks, allow_quirky, true, 16.0, viewport)?;
        match distance {
            Distance::Length(length) => values.push(PositionSpec::Length(length)),
            Distance::Percent(percent) => values.push(PositionSpec::Percent(percent)),
            _ => return None,
        }
    }
    Some(SpecValue::BackgroundPosition(values))
}

pub fn parse_border_spacing_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let components = split_components(tokens);
    if components.is_empty() || components.len() > 2 {
        return None;
    }
    let mut lengths = Vec::new();
    for component in components {
        let distance = parse_distance(component, quirks, allow_quirky, false, 16.0, viewport)?;
        match distance {
            Distance::Length(length) => lengths.push(length),
            _ => return None,
        }
    }
    let horizontal = lengths[0];
    let vertical = *lengths.get(1).unwrap_or(&horizontal);
    Some(SpecValue::BorderSpacing(horizontal, vertical))
}

fn parse_rect_arg(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<RectArg> {
    let trimmed = trim_tokens(tokens);
    if let Some(token) = single_token(trimmed) {
        if let TokenKind::Ident(value) = &token.kind {
            if value.eq_ignore_ascii_case("auto") {
                return Some(RectArg::Auto);
            }
            return None;
        }
    }
    let distance = parse_distance(trimmed, quirks, allow_quirky, false, 16.0, viewport)?;
    match distance {
        Distance::Length(length) => Some(RectArg::Length(length)),
        _ => None,
    }
}

pub fn parse_clip_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if let Some(token) = single_token(trimmed) {
        if let TokenKind::Ident(value) = &token.kind {
            if value.eq_ignore_ascii_case("auto") {
                return Some(SpecValue::Keyword("auto".to_owned()));
            }
            return None;
        }
    }
    let (name, inner) = function_parts(trimmed)?;
    if !name.eq_ignore_ascii_case("rect") {
        return None;
    }
    let mut parts = split_commas(inner);
    if parts.len() == 1 {
        parts = split_components(inner);
    }
    if parts.len() != 4 {
        return None;
    }
    let top = parse_rect_arg(parts[0], quirks, allow_quirky, viewport)?;
    let right = parse_rect_arg(parts[1], quirks, allow_quirky, viewport)?;
    let bottom = parse_rect_arg(parts[2], quirks, allow_quirky, viewport)?;
    let left = parse_rect_arg(parts[3], quirks, allow_quirky, viewport)?;
    Some(SpecValue::Rect(RectSpec {
        top,
        right,
        bottom,
        left,
    }))
}

fn font_size_keyword_keyword(value: &str) -> bool {
    matches!(
        value,
        "xx-small"
            | "x-small"
            | "small"
            | "medium"
            | "large"
            | "x-large"
            | "xx-large"
            | "xxx-large"
            | "smaller"
            | "larger"
    )
}

pub fn parse_font_size_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if let Some(token) = single_token(trimmed) {
        if let TokenKind::Ident(value) = &token.kind {
            let lower = value.to_ascii_lowercase();
            if font_size_keyword_keyword(&lower) {
                return Some(SpecValue::Keyword(lower));
            }
            return None;
        }
    }
    let distance = parse_distance(trimmed, quirks, allow_quirky, true, 16.0, viewport)?;
    match distance {
        Distance::Length(_) | Distance::Percent(_) => Some(SpecValue::Distance(distance)),
        _ => None,
    }
}

pub fn parse_font_style_property(tokens: &[Token]) -> Option<SpecValue> {
    let token = single_token(trim_tokens(tokens))?;
    let TokenKind::Ident(value) = &token.kind else {
        return None;
    };
    let lower = value.to_ascii_lowercase();
    if matches!(lower.as_str(), "normal" | "italic" | "oblique") {
        Some(SpecValue::Keyword(lower))
    } else {
        None
    }
}

pub fn parse_font_weight_property(tokens: &[Token]) -> Option<SpecValue> {
    let token = single_token(trim_tokens(tokens))?;
    match &token.kind {
        TokenKind::Ident(value) => {
            let lower = value.to_ascii_lowercase();
            if matches!(lower.as_str(), "normal" | "bold" | "bolder" | "lighter") {
                Some(SpecValue::Keyword(lower))
            } else {
                None
            }
        }
        TokenKind::Number(number) if number.value >= 1.0 && number.value <= 1000.0 => {
            Some(SpecValue::StringValue(format_number(number.value)))
        }
        _ => None,
    }
}

pub fn parse_font_family_property(tokens: &[Token]) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if trimmed.is_empty() {
        return None;
    }
    let value = serialize_tokens(trimmed);
    if value.trim().is_empty() {
        None
    } else {
        Some(SpecValue::FontFamily(value.trim().to_owned()))
    }
}

pub fn parse_line_height_property(
    tokens: &[Token],
    quirks: bool,
    allow_quirky: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if let Some(token) = single_token(trimmed) {
        match &token.kind {
            TokenKind::Ident(value) if value.eq_ignore_ascii_case("normal") => {
                return Some(SpecValue::Keyword("normal".to_owned()));
            }
            TokenKind::Number(number) if number.value >= 0.0 => {
                return Some(SpecValue::StringValue(format_number(number.value)));
            }
            _ => {}
        }
    }
    let distance = parse_distance(trimmed, quirks, allow_quirky, true, 16.0, viewport)?;
    match distance {
        Distance::Length(_) | Distance::Percent(_) => Some(SpecValue::Distance(distance)),
        _ => None,
    }
}

pub fn parse_keyword_property(tokens: &[Token]) -> Option<SpecValue> {
    let token = single_token(trim_tokens(tokens))?;
    let TokenKind::Ident(value) = &token.kind else {
        return None;
    };
    Some(SpecValue::Keyword(value.to_ascii_lowercase()))
}

pub fn parse_content_property(tokens: &[Token]) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if trimmed.is_empty() {
        return None;
    }
    if let Some(token) = single_token(trimmed) {
        match &token.kind {
            TokenKind::String(_) | TokenKind::Ident(_) => {
                return Some(SpecValue::StringValue(serialize_tokens(trimmed)));
            }
            _ => {}
        }
    }
    let components = split_components(trimmed);
    if components.is_empty() {
        return None;
    }
    for component in components {
        let token = single_token(trim_tokens(component))?;
        if !matches!(token.kind, TokenKind::String(_) | TokenKind::Ident(_)) {
            return None;
        }
    }
    Some(SpecValue::StringValue(serialize_tokens(trimmed)))
}

pub fn parse_opacity_property(tokens: &[Token]) -> Option<SpecValue> {
    let token = single_token(trim_tokens(tokens))?;
    match &token.kind {
        TokenKind::Number(number) => {
            Some(SpecValue::StringValue(format_number(number.value.clamp(0.0, 1.0))))
        }
        TokenKind::Percentage(number) => Some(SpecValue::StringValue(format_number(
            (number.value / 100.0).clamp(0.0, 1.0),
        ))),
        _ => None,
    }
}

pub fn parse_z_index_property(tokens: &[Token]) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    let token = single_token(trimmed)?;
    match &token.kind {
        TokenKind::Ident(value) if value.eq_ignore_ascii_case("auto") => {
            Some(SpecValue::Keyword("auto".to_owned()))
        }
        TokenKind::Number(number) if number.integer => {
            Some(SpecValue::StringValue(format_number(number.value)))
        }
        _ => None,
    }
}

pub fn parse_border_style_keyword(tokens: &[Token]) -> Option<String> {
    let token = single_token(trim_tokens(tokens))?;
    let TokenKind::Ident(value) = &token.kind else {
        return None;
    };
    let lower = value.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "none" | "hidden" | "dotted" | "dashed" | "solid" | "double" | "groove" | "ridge"
            | "inset" | "outset"
    ) {
        Some(lower)
    } else {
        None
    }
}

pub fn parse_border_style_property(tokens: &[Token]) -> Option<SpecValue> {
    parse_border_style_keyword(tokens).map(SpecValue::Keyword)
}
