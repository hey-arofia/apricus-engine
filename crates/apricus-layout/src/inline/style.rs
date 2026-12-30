use crate::font::{parse_weight, FontDatabase, FontMetrics, FontRequest, FontStyle};
use crate::layout::{parse_length_value, LengthValue};
use apricus_css::computed::ComputedStyle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WhiteSpace {
    Normal,
    Nowrap,
    Pre,
    PreWrap,
    PreLine,
}

impl WhiteSpace {
    pub(super) fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "nowrap" => Self::Nowrap,
            "pre" => Self::Pre,
            "pre-wrap" | "break-spaces" => Self::PreWrap,
            "pre-line" => Self::PreLine,
            _ => Self::Normal,
        }
    }

    pub(super) fn preserves_spaces(self) -> bool {
        matches!(self, Self::Pre | Self::PreWrap)
    }

    pub(super) fn preserves_newlines(self) -> bool {
        matches!(self, Self::Pre | Self::PreWrap | Self::PreLine)
    }

    pub(super) fn wraps(self) -> bool {
        !matches!(self, Self::Nowrap | Self::Pre)
    }

    pub(super) fn trims_trailing_space(self) -> bool {
        matches!(self, Self::Normal | Self::Nowrap | Self::PreLine)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum VerticalAlign {
    Baseline,
    Middle,
    Sub,
    Super,
    TextTop,
    TextBottom,
    Top,
    Bottom,
    Length(f64),
    Percent(f64),
}

impl VerticalAlign {
    pub(super) fn parse(style: &ComputedStyle) -> Self {
        let value = style.get_property("vertical-align");
        let trimmed = value.trim().to_ascii_lowercase();
        match trimmed.as_str() {
            "baseline" => Self::Baseline,
            "middle" => Self::Middle,
            "sub" => Self::Sub,
            "super" => Self::Super,
            "text-top" => Self::TextTop,
            "text-bottom" => Self::TextBottom,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            _ => match parse_length_value(&value) {
                LengthValue::Px(px) => Self::Length(px),
                LengthValue::Percent(percent) => Self::Percent(percent),
                _ => Self::Baseline,
            },
        }
    }

    pub(super) fn is_edge(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

#[derive(Clone, Debug)]
pub(super) struct ResolvedTextStyle {
    pub white_space: WhiteSpace,
    pub line_height: f64,
    pub metrics: FontMetrics,
}

#[derive(Clone, Copy)]
enum LineHeightSpec {
    Normal,
    Number(f64),
    Px(f64),
    Percent(f64),
}

fn parse_line_height(value: &str) -> LineHeightSpec {
    let trimmed = value.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "normal" {
        return LineHeightSpec::Normal;
    }
    if let Some(number) = trimmed.strip_suffix('%') {
        if let Ok(percent) = number.trim().parse::<f64>() {
            return LineHeightSpec::Percent(percent);
        }
    }
    if let Some(number) = trimmed.strip_suffix("px") {
        if let Ok(px) = number.trim().parse::<f64>() {
            return LineHeightSpec::Px(px);
        }
    }
    if let Some(number) = trimmed.strip_suffix("em") {
        if let Ok(em) = number.trim().parse::<f64>() {
            return LineHeightSpec::Number(em);
        }
    }
    if let Ok(multiplier) = trimmed.parse::<f64>() {
        return LineHeightSpec::Number(multiplier);
    }
    LineHeightSpec::Normal
}

fn resolve_line_height(spec: LineHeightSpec, font_size: f64, metrics: FontMetrics) -> f64 {
    match spec {
        LineHeightSpec::Normal => metrics.line_height().max(0.0),
        LineHeightSpec::Number(value) => (font_size * value).max(0.0),
        LineHeightSpec::Px(px) => px.max(0.0),
        LineHeightSpec::Percent(percent) => (font_size * percent / 100.0).max(0.0),
    }
}

pub(super) fn parse_spacing(value: &str, font_size: f64) -> f64 {
    let trimmed = value.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "normal" {
        return 0.0;
    }
    let (number, percent) = if let Some(number) = trimmed.strip_suffix("px") {
        (number.trim().parse::<f64>().unwrap_or(0.0), false)
    } else if let Some(number) = trimmed.strip_suffix('%') {
        (number.trim().parse::<f64>().unwrap_or(0.0), true)
    } else if let Ok(number) = trimmed.parse::<f64>() {
        (number, false)
    } else {
        return 0.0;
    };
    if percent {
        font_size * number / 100.0
    } else {
        number
    }
}

pub(crate) fn font_request(style: &ComputedStyle) -> FontRequest<'_> {
    FontRequest {
        family: &style.font_family,
        weight: parse_weight(&style.font_weight),
        style: FontStyle::parse(&style.font_style),
        font_size: style.font_size,
        letter_spacing: parse_spacing(&style.get_property("letter-spacing"), style.font_size),
        word_spacing: parse_spacing(&style.get_property("word-spacing"), style.font_size),
    }
}

pub(super) fn resolve_text_style(style: &ComputedStyle, fonts: &FontDatabase) -> ResolvedTextStyle {
    let request = font_request(style);
    let metrics = fonts
        .metrics_for(&request)
        .unwrap_or_else(|| fonts.fallback_metrics(style.font_size));
    let line_height = resolve_line_height(
        parse_line_height(&style.get_property("line-height")),
        style.font_size,
        metrics,
    );
    ResolvedTextStyle {
        white_space: WhiteSpace::parse(&style.get_property("white-space")),
        line_height,
        metrics,
    }
}

pub(super) fn line_box_metrics(style: &ResolvedTextStyle, line_height: f64) -> (f64, f64) {
    let content = style.metrics.ascent + style.metrics.descent;
    let half_leading = (line_height - content) / 2.0;
    (
        style.metrics.ascent + half_leading,
        style.metrics.descent + half_leading,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn vertical_shift_up(
    align: VerticalAlign,
    own_font_size: f64,
    percent_base: f64,
    height: f64,
    baseline_offset: f64,
    parent_font_size: f64,
    parent_ascent: f64,
    parent_descent: f64,
) -> f64 {
    match align {
        VerticalAlign::Baseline | VerticalAlign::Top | VerticalAlign::Bottom => 0.0,
        VerticalAlign::Sub => -own_font_size * 0.2,
        VerticalAlign::Super => own_font_size * 0.4,
        VerticalAlign::Length(px) => px,
        VerticalAlign::Percent(percent) => percent_base * percent / 100.0,
        VerticalAlign::Middle => parent_font_size * 0.25 + height / 2.0 - baseline_offset,
        VerticalAlign::TextTop => parent_ascent - baseline_offset,
        VerticalAlign::TextBottom => -parent_descent + height - baseline_offset,
    }
}
