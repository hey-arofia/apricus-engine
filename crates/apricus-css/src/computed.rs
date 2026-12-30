use crate::color::Color;
use crate::properties::{
    PositionSpec, RectArg, RectSpec, SpacingSpec, SpecValue, WidthSpec,
};
use crate::value::{format_number, format_px, Distance, Length, ViewportSize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    pub values: BTreeMap<String, String>,
    pub custom_properties: BTreeMap<String, String>,
    pub color: Color,
    pub background_color: Color,
    pub border_colors: [Color; 4],
    pub outline_color: Color,
    pub display: String,
    pub position: String,
    pub font_size: f64,
    pub font_style: String,
    pub font_weight: String,
    pub font_family: String,
}

impl ComputedStyle {
    pub fn initial() -> Self {
        Self {
            values: initial_values(),
            custom_properties: BTreeMap::new(),
            color: Color::BLACK,
            background_color: Color::TRANSPARENT,
            border_colors: [Color::BLACK; 4],
            outline_color: Color::BLACK,
            display: "inline".to_owned(),
            position: "static".to_owned(),
            font_size: 16.0,
            font_style: "normal".to_owned(),
            font_weight: "normal".to_owned(),
            font_family: "serif".to_owned(),
        }
    }

    pub fn get_property(&self, name: &str) -> String {
        if name.starts_with("--") {
            return self
                .custom_properties
                .get(name)
                .cloned()
                .unwrap_or_default();
        }
        let key = name.trim().to_ascii_lowercase();
        if let Some(value) = self.values.get(&key) {
            return value.clone();
        }
        let sides = match key.as_str() {
            "margin" => Some([
                "margin-top",
                "margin-right",
                "margin-bottom",
                "margin-left",
            ]),
            "padding" => Some([
                "padding-top",
                "padding-right",
                "padding-bottom",
                "padding-left",
            ]),
            "border-color" => Some([
                "border-top-color",
                "border-right-color",
                "border-bottom-color",
                "border-left-color",
            ]),
            "border-width" => Some([
                "border-top-width",
                "border-right-width",
                "border-bottom-width",
                "border-left-width",
            ]),
            "border-style" => Some([
                "border-top-style",
                "border-right-style",
                "border-bottom-style",
                "border-left-style",
            ]),
            "inset" => Some(["top", "right", "bottom", "left"]),
            _ => None,
        };
        if key == "inset-block" {
            return collapse_pair(
                self.values.get("top").cloned().unwrap_or_default(),
                self.values.get("bottom").cloned().unwrap_or_default(),
            );
        }
        if key == "inset-inline" {
            return collapse_pair(
                self.values.get("left").cloned().unwrap_or_default(),
                self.values.get("right").cloned().unwrap_or_default(),
            );
        }
        if let Some(sides) = sides {
            let values: Vec<String> = sides
                .iter()
                .map(|side| self.values.get(*side).cloned().unwrap_or_default())
                .collect();
            return collapse_four_sides(&values);
        }
        match key.as_str() {
            "border-top" | "border-right" | "border-bottom" | "border-left" => {
                let side = &key["border-".len()..];
                let width = self
                    .values
                    .get(&format!("border-{side}-width"))
                    .cloned()
                    .unwrap_or_default();
                let style = self
                    .values
                    .get(&format!("border-{side}-style"))
                    .cloned()
                    .unwrap_or_default();
                let color = self
                    .values
                    .get(&format!("border-{side}-color"))
                    .cloned()
                    .unwrap_or_default();
                format!("{width} {style} {color}")
            }
            "outline" => {
                let width = self.values.get("outline-width").cloned().unwrap_or_default();
                let style = self.values.get("outline-style").cloned().unwrap_or_default();
                let color = self.values.get("outline-color").cloned().unwrap_or_default();
                format!("{width} {style} {color}")
            }
            _ => String::new(),
        }
    }

    pub fn get_property_value(&self, name: &str) -> String {
        self.get_property(name)
    }

    pub fn property(&self, name: &str) -> String {
        self.get_property(name)
    }
}

fn collapse_pair(first: String, second: String) -> String {
    if first == second {
        first
    } else {
        format!("{first} {second}")
    }
}

fn collapse_four_sides(values: &[String]) -> String {
    if values.len() != 4 {
        return String::new();
    }
    let [top, right, bottom, left] = [&values[0], &values[1], &values[2], &values[3]];
    if top == right && right == bottom && bottom == left {
        return top.clone();
    }
    if top == bottom && right == left {
        return format!("{top} {right}");
    }
    if right == left {
        return format!("{top} {right} {bottom}");
    }
    format!("{top} {right} {bottom} {left}")
}

pub fn is_inherited_property(name: &str) -> bool {
    matches!(
        name,
        "color"
            | "font-size"
            | "font-style"
            | "font-weight"
            | "font-family"
            | "line-height"
            | "letter-spacing"
            | "word-spacing"
            | "text-indent"
            | "visibility"
            | "cursor"
            | "direction"
            | "text-align"
            | "white-space"
            | "border-spacing"
            | "border-collapse"
            | "list-style-type"
            | "pointer-events"
    )
}

pub fn initial_values() -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    let entries = [
        ("display", "inline"),
        ("position", "static"),
        ("visibility", "visible"),
        ("color", "rgb(0, 0, 0)"),
        ("background-color", "rgba(0, 0, 0, 0)"),
        ("border-top-color", "rgb(0, 0, 0)"),
        ("border-right-color", "rgb(0, 0, 0)"),
        ("border-bottom-color", "rgb(0, 0, 0)"),
        ("border-left-color", "rgb(0, 0, 0)"),
        ("outline-color", "rgb(0, 0, 0)"),
        ("border-top-width", "3px"),
        ("border-right-width", "3px"),
        ("border-bottom-width", "3px"),
        ("border-left-width", "3px"),
        ("outline-width", "3px"),
        ("border-top-style", "none"),
        ("border-right-style", "none"),
        ("border-bottom-style", "none"),
        ("border-left-style", "none"),
        ("outline-style", "none"),
        ("width", "auto"),
        ("height", "auto"),
        ("min-width", "auto"),
        ("min-height", "auto"),
        ("max-width", "none"),
        ("max-height", "none"),
        ("top", "auto"),
        ("right", "auto"),
        ("bottom", "auto"),
        ("left", "auto"),
        ("margin-top", "0px"),
        ("margin-right", "0px"),
        ("margin-bottom", "0px"),
        ("margin-left", "0px"),
        ("padding-top", "0px"),
        ("padding-right", "0px"),
        ("padding-bottom", "0px"),
        ("padding-left", "0px"),
        ("font-size", "16px"),
        ("font-style", "normal"),
        ("font-weight", "normal"),
        ("font-family", "serif"),
        ("line-height", "normal"),
        ("letter-spacing", "normal"),
        ("word-spacing", "normal"),
        ("text-indent", "0px"),
        ("vertical-align", "baseline"),
        ("background-position", "0% 0%"),
        ("border-spacing", "0px 0px"),
        ("clip", "auto"),
        ("float", "none"),
        ("clear", "none"),
        ("text-align", "start"),
        ("text-transform", "none"),
        ("white-space", "normal"),
        ("overflow", "visible"),
        ("overflow-x", "visible"),
        ("overflow-y", "visible"),
        ("box-sizing", "content-box"),
        ("cursor", "auto"),
        ("direction", "ltr"),
        ("border-collapse", "separate"),
        ("list-style-type", "disc"),
        ("pointer-events", "auto"),
        ("content", "normal"),
        ("opacity", "1"),
        ("z-index", "auto"),
        ("background-position-x", "0%"),
        ("background-position-y", "0%"),
        ("block-size", "auto"),
        ("inline-size", "auto"),
        ("border-bottom-left-radius", "0px"),
        ("border-bottom-right-radius", "0px"),
        ("border-top-left-radius", "0px"),
        ("border-top-right-radius", "0px"),
        ("column-gap", "normal"),
        ("column-rule-width", "3px"),
        ("column-width", "auto"),
        ("flex-basis", "auto"),
        ("flex-direction", "row"),
        ("flex-wrap", "nowrap"),
        ("justify-content", "normal"),
        ("align-items", "normal"),
        ("align-self", "auto"),
        ("align-content", "normal"),
        ("grid-auto-columns", "auto"),
        ("grid-auto-rows", "auto"),
        ("grid-template-columns", "none"),
        ("grid-template-rows", "none"),
        ("inset-block-end", "auto"),
        ("inset-block-start", "auto"),
        ("inset-inline-end", "auto"),
        ("inset-inline-start", "auto"),
        ("margin-block-end", "0px"),
        ("margin-block-start", "0px"),
        ("margin-inline-end", "0px"),
        ("margin-inline-start", "0px"),
        ("min-block-size", "auto"),
        ("min-inline-size", "auto"),
        ("offset-distance", "0px"),
        ("outline-offset", "0px"),
        ("padding-block-end", "0px"),
        ("padding-block-start", "0px"),
        ("padding-inline-end", "0px"),
        ("padding-inline-start", "0px"),
        ("perspective", "none"),
        ("row-gap", "normal"),
        ("scroll-margin-block-end", "0px"),
        ("scroll-margin-block-start", "0px"),
        ("scroll-margin-bottom", "0px"),
        ("scroll-margin-inline-end", "0px"),
        ("scroll-margin-inline-start", "0px"),
        ("scroll-margin-left", "0px"),
        ("scroll-margin-right", "0px"),
        ("scroll-margin-top", "0px"),
        ("scroll-padding-block-end", "auto"),
        ("scroll-padding-block-start", "auto"),
        ("scroll-padding-bottom", "auto"),
        ("scroll-padding-inline-end", "auto"),
        ("scroll-padding-inline-start", "auto"),
        ("scroll-padding-left", "auto"),
        ("scroll-padding-right", "auto"),
        ("scroll-padding-top", "auto"),
        ("shape-margin", "0px"),
        ("background-blend-mode", "normal"),
        ("background-size", "auto"),
        ("box-shadow", "none"),
        ("clip-path", "none"),
        ("column-span", "none"),
        ("filter", "none"),
        ("mask", "none"),
        ("object-position", "50% 50%"),
        ("perspective-origin", "50% 50%"),
        ("text-shadow", "none"),
        ("text-decoration", "none"),
        ("background-image", "none"),
        ("text-overflow", "clip"),
        ("overflow-wrap", "normal"),
        ("font-variant", "normal"),
        ("transform-origin", "50% 50%"),
    ];
    for (name, value) in entries {
        values.insert(name.to_owned(), value.to_owned());
    }
    values
}

pub fn distance_to_string(distance: Distance, font_size: f64, viewport: ViewportSize) -> String {
    match distance {
        Distance::Auto => "auto".to_owned(),
        Distance::None => "none".to_owned(),
        Distance::Length(length) => format_px(length.to_px(font_size, viewport)),
        Distance::Percent(percent) => format!("{}%", format_number(percent)),
    }
}

pub fn width_to_string(width: WidthSpec, font_size: f64, viewport: ViewportSize) -> String {
    match width {
        WidthSpec::Thin => "1px".to_owned(),
        WidthSpec::Medium => "3px".to_owned(),
        WidthSpec::Thick => "5px".to_owned(),
        WidthSpec::Length(length) => format_px(length.to_px(font_size, viewport)),
    }
}

pub fn spacing_to_string(spec: SpacingSpec, font_size: f64, viewport: ViewportSize) -> String {
    match spec {
        SpacingSpec::Normal => "normal".to_owned(),
        SpacingSpec::Length(length) => format_px(length.to_px(font_size, viewport)),
    }
}

fn rect_arg_to_string(arg: RectArg, font_size: f64, viewport: ViewportSize) -> String {
    match arg {
        RectArg::Auto => "auto".to_owned(),
        RectArg::Length(length) => format_px(length.to_px(font_size, viewport)),
    }
}

fn rect_to_string(rect: RectSpec, font_size: f64, viewport: ViewportSize) -> String {
    format!(
        "rect({}, {}, {}, {})",
        rect_arg_to_string(rect.top, font_size, viewport),
        rect_arg_to_string(rect.right, font_size, viewport),
        rect_arg_to_string(rect.bottom, font_size, viewport),
        rect_arg_to_string(rect.left, font_size, viewport)
    )
}

fn length_to_px_string(length: Length, font_size: f64, viewport: ViewportSize) -> String {
    format_px(length.to_px(font_size, viewport))
}

fn position_to_string(spec: &PositionSpec, font_size: f64, viewport: ViewportSize) -> String {
    match spec {
        PositionSpec::Keyword(keyword) => keyword.clone(),
        PositionSpec::Length(length) => length_to_px_string(*length, font_size, viewport),
        PositionSpec::Percent(percent) => format!("{}%", format_number(*percent)),
    }
}

pub fn format_spec_value(
    value: &SpecValue,
    font_size: f64,
    viewport: ViewportSize,
) -> Option<String> {
    match value {
        SpecValue::Color(color_spec) => match color_spec {
            crate::color::ColorSpec::Color(color) => Some(color.to_css_string()),
            crate::color::ColorSpec::CurrentColor => None,
        },
        SpecValue::Distance(distance) => Some(distance_to_string(*distance, font_size, viewport)),
        SpecValue::Width(width) => Some(width_to_string(*width, font_size, viewport)),
        SpecValue::Spacing(spacing) => Some(spacing_to_string(*spacing, font_size, viewport)),
        SpecValue::Keyword(keyword) => Some(keyword.clone()),
        SpecValue::StringValue(value) => Some(value.clone()),
        SpecValue::Rect(rect) => Some(rect_to_string(*rect, font_size, viewport)),
        SpecValue::BorderSpacing(horizontal, vertical) => Some(format!(
            "{} {}",
            length_to_px_string(*horizontal, font_size, viewport),
            length_to_px_string(*vertical, font_size, viewport)
        )),
        SpecValue::BackgroundPosition(positions) => Some(
            positions
                .iter()
                .map(|position| position_to_string(position, font_size, viewport))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        SpecValue::FontFamily(family) => Some(family.clone()),
        SpecValue::Custom { .. } | SpecValue::CssWide(_) => None,
    }
}
