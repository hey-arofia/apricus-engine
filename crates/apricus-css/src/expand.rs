use crate::color::{parse_color_spec, Color, ColorSpec};
use crate::parser::{serialize_tokens, Declaration};
use crate::properties::{
    css_wide_keyword, parse_background_position_property, parse_border_spacing_property,
    parse_border_style_keyword, parse_border_style_property, parse_clip_property,
    parse_color_property, parse_content_property, parse_distance_property,
    parse_font_family_property, parse_font_size_property, parse_font_style_property,
    parse_font_weight_property, parse_keyword_property, parse_line_height_property,
    parse_opacity_property, parse_spacing_property, parse_vertical_align_property,
    parse_width_property, parse_z_index_property, SpecValue, WidthSpec,
};
use crate::tokenizer::{Token, TokenKind};
use crate::value::{
    function_parts, parse_distance, single_token, split_components, trim_tokens, Distance,
    ViewportSize,
};

pub fn longhands_for_property(name: &str) -> Vec<String> {
    let list: &[&str] = match name {
        "margin" => &["margin-top", "margin-right", "margin-bottom", "margin-left"],
        "padding" => &[
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ],
        "border-width" => &[
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
        ],
        "border-color" => &[
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ],
        "border-style" => &[
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
        ],
        "border" => &[
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ],
        "border-top" => &["border-top-width", "border-top-style", "border-top-color"],
        "border-right" => &["border-right-width", "border-right-style", "border-right-color"],
        "border-bottom" => &[
            "border-bottom-width",
            "border-bottom-style",
            "border-bottom-color",
        ],
        "border-left" => &["border-left-width", "border-left-style", "border-left-color"],
        "outline" => &["outline-width", "outline-style", "outline-color"],
        "font" => &[
            "font-style",
            "font-weight",
            "font-size",
            "line-height",
            "font-family",
        ],
        "background" => &["background-color"],
        _ => return vec![name.to_owned()],
    };
    list.iter().map(|value| (*value).to_owned()).collect()
}

fn expand_quad<T: Clone>(items: Vec<T>) -> Option<[T; 4]> {
    match items.len() {
        1 => Some([
            items[0].clone(),
            items[0].clone(),
            items[0].clone(),
            items[0].clone(),
        ]),
        2 => Some([
            items[0].clone(),
            items[1].clone(),
            items[0].clone(),
            items[1].clone(),
        ]),
        3 => Some([
            items[0].clone(),
            items[1].clone(),
            items[2].clone(),
            items[1].clone(),
        ]),
        4 => Some([
            items[0].clone(),
            items[1].clone(),
            items[2].clone(),
            items[3].clone(),
        ]),
        _ => None,
    }
}

fn parse_border_shorthand(
    tokens: &[Token],
    viewport: ViewportSize,
) -> Option<(WidthSpec, String, ColorSpec)> {
    let components = split_components(tokens);
    if components.is_empty() {
        return None;
    }
    let mut width = None;
    let mut style = None;
    let mut color = None;
    for component in components {
        if color.is_none() {
            if let Some(found) = parse_color_spec(component, false, false) {
                color = Some(found);
                continue;
            }
        }
        if width.is_none() {
            if let Some(SpecValue::Width(found)) =
                parse_width_property(component, false, false, viewport)
            {
                width = Some(found);
                continue;
            }
        }
        if style.is_none() {
            if let Some(found) = parse_border_style_keyword(component) {
                style = Some(found);
                continue;
            }
        }
        return None;
    }
    Some((
        width.unwrap_or(WidthSpec::Medium),
        style.unwrap_or_else(|| "none".to_owned()),
        color.unwrap_or(ColorSpec::CurrentColor),
    ))
}

fn border_side_longhands(side: Option<&str>, width: WidthSpec, style: String, color: ColorSpec) -> Vec<(String, SpecValue)> {
    match side {
        Some(side) => vec![
            (
                format!("border-{side}-width"),
                SpecValue::Width(width),
            ),
            (
                format!("border-{side}-style"),
                SpecValue::Keyword(style),
            ),
            (
                format!("border-{side}-color"),
                SpecValue::Color(color),
            ),
        ],
        None => {
            let mut result = Vec::new();
            for side in ["top", "right", "bottom", "left"] {
                result.push((format!("border-{side}-width"), SpecValue::Width(width)));
                result.push((format!("border-{side}-style"), SpecValue::Keyword(style.clone())));
                result.push((format!("border-{side}-color"), SpecValue::Color(color)));
            }
            result
        }
    }
}

fn expand_background(
    tokens: &[Token],
    viewport: ViewportSize,
) -> Option<Vec<(String, SpecValue)>> {
    let components = split_components(tokens);
    if components.is_empty() {
        return None;
    }
    let mut color = None;
    let mut recognized = false;
    for component in components {
        if color.is_none() {
            if let Some(found) = parse_color_spec(component, false, false) {
                color = Some(found);
                recognized = true;
                continue;
            }
        }
        if let Some(token) = single_token(trim_tokens(component)) {
            match &token.kind {
                TokenKind::Url(_) | TokenKind::String(_) => {
                    recognized = true;
                    continue;
                }
                TokenKind::Ident(value) => {
                    let lower = value.to_ascii_lowercase();
                    if matches!(
                        lower.as_str(),
                        "repeat"
                            | "repeat-x"
                            | "repeat-y"
                            | "no-repeat"
                            | "space"
                            | "round"
                            | "scroll"
                            | "fixed"
                            | "local"
                            | "border-box"
                            | "padding-box"
                            | "content-box"
                            | "text"
                            | "center"
                            | "top"
                            | "bottom"
                            | "left"
                            | "right"
                            | "cover"
                            | "contain"
                            | "auto"
                            | "none"
                    ) {
                        recognized = true;
                        continue;
                    }
                }
                _ => {}
            }
        }
        if let Some((name, _)) = function_parts(component) {
            let lower = name.to_ascii_lowercase();
            if lower == "url" || lower.ends_with("gradient") {
                recognized = true;
                continue;
            }
        }
        if let Some(distance) = parse_distance(component, false, false, true, 16.0, viewport) {
            if matches!(
                distance,
                Distance::Length(_) | Distance::Percent(_) | Distance::Auto
            ) {
                recognized = true;
                continue;
            }
        }
        return None;
    }
    if !recognized {
        return None;
    }
    let color = color.unwrap_or(ColorSpec::Color(Color::TRANSPARENT));
    Some(vec![(
        "background-color".to_owned(),
        SpecValue::Color(color),
    )])
}

enum FontComponent<'a> {
    Tokens(&'a [Token]),
    Slash,
}

fn split_font_components(tokens: &[Token]) -> Vec<FontComponent<'_>> {
    let mut parts = Vec::new();
    let mut start: Option<usize> = None;
    let mut stack: Vec<u8> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.is_eof() {
            break;
        }
        let top = stack.is_empty();
        if top && matches!(token.kind, TokenKind::Whitespace) {
            if let Some(component_start) = start.take() {
                let slice = trim_tokens(&tokens[component_start..index]);
                if !slice.is_empty() {
                    parts.push(FontComponent::Tokens(slice));
                }
            }
            continue;
        }
        if top && matches!(token.kind, TokenKind::Delim('/')) {
            if let Some(component_start) = start.take() {
                let slice = trim_tokens(&tokens[component_start..index]);
                if !slice.is_empty() {
                    parts.push(FontComponent::Tokens(slice));
                }
            }
            parts.push(FontComponent::Slash);
            continue;
        }
        if start.is_none() {
            start = Some(index);
        }
        match token.kind {
            TokenKind::Function(_) | TokenKind::LeftParen => stack.push(b'('),
            TokenKind::LeftSquare => stack.push(b'['),
            TokenKind::LeftCurly => stack.push(b'{'),
            TokenKind::RightParen => {
                if let Some(position) = stack.iter().rposition(|entry| *entry == b'(') {
                    stack.truncate(position);
                }
            }
            TokenKind::RightSquare => {
                if let Some(position) = stack.iter().rposition(|entry| *entry == b'[') {
                    stack.truncate(position);
                }
            }
            TokenKind::RightCurly => {
                if let Some(position) = stack.iter().rposition(|entry| *entry == b'{') {
                    stack.truncate(position);
                }
            }
            _ => {}
        }
    }
    if let Some(component_start) = start {
        let slice = trim_tokens(&tokens[component_start..]);
        if !slice.is_empty() {
            parts.push(FontComponent::Tokens(slice));
        }
    }
    parts
}

fn expand_font(
    tokens: &[Token],
    viewport: ViewportSize,
) -> Option<Vec<(String, SpecValue)>> {
    let parts = split_font_components(tokens);
    if parts.is_empty() {
        return None;
    }
    let mut style = None;
    let mut weight = None;
    let mut size = None;
    let mut line_height = None;
    let mut index = 0usize;
    while index < parts.len() && size.is_none() {
        let FontComponent::Tokens(component) = parts[index] else {
            return None;
        };
        if let Some(found) = parse_font_size_property(component, false, false, viewport) {
            size = Some(found);
            index += 1;
            if matches!(parts.get(index), Some(FontComponent::Slash)) {
                index += 1;
                let FontComponent::Tokens(line_tokens) = parts.get(index)? else {
                    return None;
                };
                line_height =
                    parse_line_height_property(line_tokens, false, false, viewport);
                if line_height.is_none() {
                    return None;
                }
                index += 1;
            }
            break;
        }
        let token = single_token(trim_tokens(component))?;
        match &token.kind {
            TokenKind::Ident(value) => {
                let lower = value.to_ascii_lowercase();
                match lower.as_str() {
                    "normal" => {}
                    "italic" | "oblique" => style = Some(lower),
                    "small-caps" => {}
                    "bold" | "bolder" | "lighter" => weight = Some(lower),
                    _ => return None,
                }
            }
            TokenKind::Number(number)
                if number.integer && number.value >= 100.0 && number.value <= 900.0 =>
            {
                weight = Some(crate::value::format_number(number.value));
            }
            _ => return None,
        }
        index += 1;
    }
    let size = size?;
    if index >= parts.len() {
        return None;
    }
    let mut family_parts = Vec::new();
    for part in &parts[index..] {
        let FontComponent::Tokens(tokens) = part else {
            return None;
        };
        let text = serialize_tokens(tokens);
        if !text.trim().is_empty() {
            family_parts.push(text);
        }
    }
    if family_parts.is_empty() {
        return None;
    }
    let family = family_parts.join(" ");
    let mut result = Vec::new();
    result.push((
        "font-style".to_owned(),
        SpecValue::Keyword(style.unwrap_or_else(|| "normal".to_owned())),
    ));
    result.push((
        "font-weight".to_owned(),
        weight
            .map(SpecValue::StringValue)
            .unwrap_or_else(|| SpecValue::Keyword("normal".to_owned())),
    ));
    result.push(("font-size".to_owned(), size));
    result.push((
        "line-height".to_owned(),
        line_height.unwrap_or_else(|| SpecValue::Keyword("normal".to_owned())),
    ));
    result.push((
        "font-family".to_owned(),
        SpecValue::FontFamily(family),
    ));
    Some(result)
}

fn expand_quad_shorthand(
    tokens: &[Token],
    mut parse: impl FnMut(&[Token]) -> Option<SpecValue>,
    names: [&str; 4],
) -> Vec<(String, SpecValue)> {
    let components = split_components(tokens);
    if components.is_empty() || components.len() > 4 {
        return Vec::new();
    }
    let mut values = Vec::new();
    for component in components {
        let Some(value) = parse(component) else {
            return Vec::new();
        };
        values.push(value);
    }
    let Some(quad) = expand_quad(values) else {
        return Vec::new();
    };
    names
        .iter()
        .enumerate()
        .map(|(index, name)| ((*name).to_owned(), quad[index].clone()))
        .collect()
}

fn strip_vendor_prefix(name: &str) -> &str {
    for prefix in ["-webkit-", "-moz-", "-ms-", "-o-", "-khtml-", "-epub-"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if !rest.is_empty() {
                return rest;
            }
        }
    }
    name
}

fn parse_ident_sequence(tokens: &[Token]) -> Option<SpecValue> {
    let components = split_components(tokens);
    if components.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for component in components {
        let token = single_token(trim_tokens(component))?;
        let TokenKind::Ident(value) = &token.kind else {
            return None;
        };
        parts.push(value.to_ascii_lowercase());
    }
    Some(SpecValue::StringValue(parts.join(" ")))
}

fn parse_raw_value(tokens: &[Token]) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if trimmed.is_empty() {
        return None;
    }
    if let Some((name, args)) = function_parts(trimmed) {
        let lower = name.to_ascii_lowercase();
        let allowed = matches!(
            lower.as_str(),
            "url" | "image-set" | "-webkit-image-set" | "linear-gradient"
                | "radial-gradient" | "repeating-linear-gradient" | "repeating-radial-gradient"
                | "calc" | "var"
        );
        if allowed {
            if lower == "url" {
                if let Some(argument) = single_token(args) {
                    match &argument.kind {
                        TokenKind::String(value) => {
                            return Some(SpecValue::StringValue(format!(
                                "url(\"{}\")",
                                value.replace('"', "\\\"")
                            )));
                        }
                        TokenKind::Url(value) | TokenKind::Ident(value) => {
                            return Some(SpecValue::StringValue(format!("url({value})")));
                        }
                        _ => {}
                    }
                }
            }
            return Some(SpecValue::StringValue(serialize_tokens(trimmed)));
        }
    }
    if let Some(token) = single_token(trimmed) {
        let valid = match &token.kind {
            TokenKind::Ident(_) | TokenKind::Url(_) | TokenKind::String(_) => true,
            TokenKind::Function(name) => matches!(
                name.to_ascii_lowercase().as_str(),
                "url" | "none" | "image-set" | "-webkit-image-set" | "linear-gradient"
                    | "radial-gradient" | "repeating-linear-gradient" | "repeating-radial-gradient"
                    | "calc" | "var"
            ),
            _ => false,
        };
        if valid {
            return Some(SpecValue::StringValue(serialize_tokens(trimmed)));
        }
    }
    let components = split_components(trimmed);
    if components.is_empty() {
        return None;
    }
    for component in components {
        let Some(token) = single_token(trim_tokens(component)) else {
            return None;
        };
        match &token.kind {
            TokenKind::Ident(_)
            | TokenKind::Url(_)
            | TokenKind::String(_)
            | TokenKind::Percentage(_)
            | TokenKind::Dimension { .. } => {}
            TokenKind::Function(name) => {
                let lower = name.to_ascii_lowercase();
                if !lower.ends_with("gradient") && lower != "url" && lower != "calc" {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(SpecValue::StringValue(serialize_tokens(trimmed)))
}

fn expand_border_radius(tokens: &[Token], viewport: ViewportSize) -> Vec<(String, SpecValue)> {
    let horizontal: Vec<&[Token]> = split_components(tokens)
        .into_iter()
        .take_while(|component| {
            !matches!(
                single_token(trim_tokens(component)).map(|token| &token.kind),
                Some(TokenKind::Delim('/'))
            )
        })
        .collect();
    if horizontal.is_empty() || horizontal.len() > 4 {
        return Vec::new();
    }
    let mut values = Vec::new();
    for component in horizontal {
        let Some(value) = normal_distance(component, true, false, false, viewport) else {
            return Vec::new();
        };
        values.push(value);
    }
    let Some(quad) = expand_quad(values) else {
        return Vec::new();
    };
    [
        "border-top-left-radius",
        "border-top-right-radius",
        "border-bottom-right-radius",
        "border-bottom-left-radius",
    ]
    .iter()
    .enumerate()
    .map(|(index, name)| ((*name).to_owned(), quad[index].clone()))
    .collect()
}

fn expand_list_style(tokens: &[Token]) -> Vec<(String, SpecValue)> {
    let components = split_components(tokens);
    if components.is_empty() {
        return Vec::new();
    }
    let mut style_type = None;
    for component in components {
        let Some(token) = single_token(trim_tokens(component)) else {
            continue;
        };
        match &token.kind {
            TokenKind::Ident(value) => {
                let lower = value.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "none" | "disc" | "circle" | "square" | "decimal" | "decimal-leading-zero"
                        | "lower-roman" | "upper-roman" | "lower-alpha" | "upper-alpha"
                        | "lower-greek" | "lower-latin" | "upper-latin" | "armenian"
                        | "georgian" | "inside" | "outside"
                ) {
                    if lower != "inside" && lower != "outside" {
                        style_type = Some(lower);
                    }
                } else {
                    return Vec::new();
                }
            }
            TokenKind::Url(_) | TokenKind::String(_) => {}
            TokenKind::Function(name) if name.eq_ignore_ascii_case("url") => {}
            _ => return Vec::new(),
        }
    }
    match style_type {
        Some(value) => vec![(
            "list-style-type".to_owned(),
            SpecValue::Keyword(value),
        )],
        None => vec![(
            "list-style-type".to_owned(),
            SpecValue::Keyword("disc".to_owned()),
        )],
    }
}

pub fn expand_declaration(
    declaration: &Declaration,
    quirks: bool,
    viewport: ViewportSize,
) -> Vec<(String, SpecValue)> {
    if declaration.custom {
        return vec![(
            declaration.name.clone(),
            SpecValue::Custom {
                tokens: declaration.tokens.clone(),
                text: declaration.value.clone(),
            },
        )];
    }
    let raw_name = declaration.name.to_ascii_lowercase();
    let name = strip_vendor_prefix(&raw_name).to_owned();
    let tokens = declaration.tokens.as_slice();
    if let Some(wide) = css_wide_keyword(tokens) {
        return longhands_for_property(&name)
            .into_iter()
            .map(|property| (property, SpecValue::CssWide(wide)))
            .collect();
    }
    match name.as_str() {
        "color" | "background-color" => parse_color_property(tokens, quirks, true)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "outline-color" => parse_color_property(tokens, false, false)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "border-color" => expand_quad_shorthand(
            tokens,
            |component| parse_color_property(component, quirks, true),
            [
                "border-top-color",
                "border-right-color",
                "border-bottom-color",
                "border-left-color",
            ],
        ),
        "border-width" => expand_quad_shorthand(
            tokens,
            |component| parse_width_property(component, quirks, true, viewport),
            [
                "border-top-width",
                "border-right-width",
                "border-bottom-width",
                "border-left-width",
            ],
        ),
        "border-style" => expand_quad_shorthand(
            tokens,
            parse_border_style_property,
            [
                "border-top-style",
                "border-right-style",
                "border-bottom-style",
                "border-left-style",
            ],
        ),
        "border-top-color" | "border-right-color" | "border-bottom-color"
        | "border-left-color" | "border-top-width" | "border-right-width"
        | "border-bottom-width" | "border-left-width" | "border-top-style"
        | "border-right-style" | "border-bottom-style" | "border-left-style"
        | "outline-width" | "outline-style" => expand_single_border_property(
            &name,
            tokens,
            quirks,
            viewport,
        ),
        "border" => parse_border_shorthand(tokens, viewport)
            .map(|(width, style, color)| border_side_longhands(None, width, style, color))
            .unwrap_or_default(),
        "border-top" => parse_border_shorthand(tokens, viewport)
            .map(|(width, style, color)| border_side_longhands(Some("top"), width, style, color))
            .unwrap_or_default(),
        "border-right" => parse_border_shorthand(tokens, viewport)
            .map(|(width, style, color)| border_side_longhands(Some("right"), width, style, color))
            .unwrap_or_default(),
        "border-bottom" => parse_border_shorthand(tokens, viewport)
            .map(|(width, style, color)| border_side_longhands(Some("bottom"), width, style, color))
            .unwrap_or_default(),
        "border-left" => parse_border_shorthand(tokens, viewport)
            .map(|(width, style, color)| border_side_longhands(Some("left"), width, style, color))
            .unwrap_or_default(),
        "outline" => parse_border_shorthand(tokens, viewport)
            .map(|(width, style, color)| {
                vec![
                    ("outline-width".to_owned(), SpecValue::Width(width)),
                    ("outline-style".to_owned(), SpecValue::Keyword(style)),
                    ("outline-color".to_owned(), SpecValue::Color(color)),
                ]
            })
            .unwrap_or_default(),
        "margin" | "padding" => {
            let allow_auto = name == "margin";
            let prefix = name.as_str();
            expand_quad_shorthand(
                tokens,
                |component| {
                    parse_distance_property(
                        component, quirks, true, true, allow_auto, false, viewport,
                    )
                },
                [
                    if prefix == "margin" {
                        "margin-top"
                    } else {
                        "padding-top"
                    },
                    if prefix == "margin" {
                        "margin-right"
                    } else {
                        "padding-right"
                    },
                    if prefix == "margin" {
                        "margin-bottom"
                    } else {
                        "padding-bottom"
                    },
                    if prefix == "margin" {
                        "margin-left"
                    } else {
                        "padding-left"
                    },
                ],
            )
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            parse_distance_property(tokens, quirks, true, true, true, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            parse_distance_property(tokens, quirks, true, true, false, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "width" | "height" | "top" | "right" | "bottom" | "left" | "min-width"
        | "min-height" => parse_distance_property(tokens, quirks, true, true, true, false, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "max-width" | "max-height" => {
            parse_distance_property(tokens, quirks, true, true, false, true, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "font-size" => parse_font_size_property(tokens, quirks, true, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "font-style" => parse_font_style_property(tokens)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "font-weight" => parse_font_weight_property(tokens)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "font-family" => parse_font_family_property(tokens)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "line-height" => parse_line_height_property(tokens, quirks, false, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "letter-spacing" | "word-spacing" => parse_spacing_property(tokens, quirks, true, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "text-indent" => {
            parse_distance_property(tokens, quirks, true, true, false, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "vertical-align" => parse_vertical_align_property(tokens, quirks, true, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "background-position" => parse_background_position_property(tokens, quirks, true, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "border-spacing" => parse_border_spacing_property(tokens, quirks, true, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "clip" => parse_clip_property(tokens, quirks, true, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "background" => expand_background(tokens, viewport).unwrap_or_default(),
        "font" => expand_font(tokens, viewport).unwrap_or_default(),
        "display" | "position" | "visibility" | "float" | "clear" | "text-align"
        | "text-transform" | "white-space" | "overflow" | "overflow-x" | "overflow-y"
        | "box-sizing" | "cursor" | "direction" | "border-collapse" | "list-style-type"
        | "pointer-events" | "flex-direction" | "flex-wrap" | "justify-content"
        | "align-items" | "align-self" | "align-content" => parse_keyword_property(tokens)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "content" => parse_content_property(tokens)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "text-decoration" | "text-decoration-line" | "font-variant" | "text-overflow" => {
            parse_ident_sequence(tokens)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "word-wrap" | "overflow-wrap" => parse_ident_sequence(tokens)
            .map(|value| vec![("overflow-wrap".to_owned(), value)])
            .unwrap_or_default(),
        "background-image" | "background-repeat" | "background-size"
        | "background-attachment" | "background-clip" | "background-origin" => {
            parse_raw_value(tokens)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "border-radius" => expand_border_radius(tokens, viewport),
        "list-style" => expand_list_style(tokens),
        "opacity" => parse_opacity_property(tokens)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "z-index" => parse_z_index_property(tokens)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "inset" => expand_quad_shorthand(
            tokens,
            |component| normal_distance(component, true, true, false, viewport),
            ["top", "right", "bottom", "left"],
        ),
        "inset-block" => expand_pair_shorthand(
            tokens,
            |component| normal_distance(component, true, true, false, viewport),
            ["top", "bottom"],
        ),
        "inset-inline" => expand_pair_shorthand(
            tokens,
            |component| normal_distance(component, true, true, false, viewport),
            ["left", "right"],
        ),
        "background-position-x" | "background-position-y" => {
            normal_distance(tokens, true, false, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "block-size" | "inline-size" | "min-block-size" | "min-inline-size" => {
            normal_distance(tokens, true, true, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "border-bottom-left-radius" | "border-bottom-right-radius"
        | "border-top-left-radius" | "border-top-right-radius" => {
            normal_distance(tokens, true, false, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "column-gap" | "row-gap" => keyword_or_distance(tokens, &["normal"], true, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "gap" => expand_pair_shorthand(
            tokens,
            |component| keyword_or_distance(component, &["normal"], true, viewport),
            ["row-gap", "column-gap"],
        ),
        "column-rule-width" => {
            parse_width_property(tokens, false, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "column-width" | "perspective" => keyword_or_distance(
            tokens,
            &["auto", "none"],
            false,
            viewport,
        )
        .map(|value| vec![(name.clone(), value)])
        .unwrap_or_default(),
        "flex-basis" => keyword_or_distance(
            tokens,
            &["auto", "content"],
            true,
            viewport,
        )
        .map(|value| vec![(name.clone(), value)])
        .unwrap_or_default(),
        "grid-auto-columns" | "grid-auto-rows" => {
            keyword_or_distance(tokens, &["auto"], true, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "grid-template-columns" | "grid-template-rows" => {
            keyword_or_distance(tokens, &["none"], true, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "inset-block-end" | "inset-block-start" | "inset-inline-end" | "inset-inline-start" => {
            normal_distance(tokens, true, true, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "margin-block-end" | "margin-block-start" | "margin-inline-end"
        | "margin-inline-start" => {
            normal_distance(tokens, true, true, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "padding-block-end" | "padding-block-start" | "padding-inline-end"
        | "padding-inline-start" | "offset-distance" | "outline-offset"
        | "shape-margin" => normal_distance(tokens, name != "outline-offset", false, false, viewport)
            .map(|value| vec![(name.clone(), value)])
            .unwrap_or_default(),
        "scroll-margin-block-end" | "scroll-margin-block-start" | "scroll-margin-bottom"
        | "scroll-margin-inline-end" | "scroll-margin-inline-start" | "scroll-margin-left"
        | "scroll-margin-right" | "scroll-margin-top" => {
            normal_distance(tokens, false, false, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        "scroll-padding-block-end" | "scroll-padding-block-start" | "scroll-padding-bottom"
        | "scroll-padding-inline-end" | "scroll-padding-inline-start" | "scroll-padding-left"
        | "scroll-padding-right" | "scroll-padding-top" => {
            normal_distance(tokens, true, true, false, viewport)
                .map(|value| vec![(name.clone(), value)])
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

fn normal_distance(
    tokens: &[Token],
    allow_percent: bool,
    allow_auto: bool,
    allow_none: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    parse_distance_property(
        tokens,
        false,
        allow_percent,
        false,
        allow_auto,
        allow_none,
        viewport,
    )
}

fn keyword_or_distance(
    tokens: &[Token],
    keywords: &[&str],
    allow_percent: bool,
    viewport: ViewportSize,
) -> Option<SpecValue> {
    let trimmed = trim_tokens(tokens);
    if let Some(token) = single_token(trimmed) {
        if let TokenKind::Ident(value) = &token.kind {
            let lower = value.to_ascii_lowercase();
            if keywords.iter().any(|keyword| *keyword == lower) {
                return Some(SpecValue::Keyword(lower));
            }
        }
    }
    normal_distance(trimmed, allow_percent, false, false, viewport)
}

fn expand_pair_shorthand(
    tokens: &[Token],
    mut parse: impl FnMut(&[Token]) -> Option<SpecValue>,
    names: [&str; 2],
) -> Vec<(String, SpecValue)> {
    let components = split_components(tokens);
    if components.is_empty() || components.len() > 2 {
        return Vec::new();
    }
    let first = parse(components[0]);
    let second = if components.len() == 2 {
        parse(components[1])
    } else {
        first.clone()
    };
    let (Some(first), Some(second)) = (first, second) else {
        return Vec::new();
    };
    vec![
        (names[0].to_owned(), first),
        (names[1].to_owned(), second),
    ]
}

fn expand_single_border_property(
    name: &str,
    tokens: &[Token],
    quirks: bool,
    viewport: ViewportSize,
) -> Vec<(String, SpecValue)> {
    if name.ends_with("-color") {
        let allow_quirky = name.starts_with("border-");
        parse_color_property(tokens, quirks && allow_quirky, allow_quirky)
            .map(|value| vec![(name.to_owned(), value)])
            .unwrap_or_default()
    } else if name.ends_with("-width") {
        let allow_quirky = name.starts_with("border-");
        parse_width_property(tokens, quirks && allow_quirky, allow_quirky, viewport)
            .map(|value| vec![(name.to_owned(), value)])
            .unwrap_or_default()
    } else {
        parse_border_style_property(tokens)
            .map(|value| vec![(name.to_owned(), value)])
            .unwrap_or_default()
    }
}
