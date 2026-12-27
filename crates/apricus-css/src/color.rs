use crate::tokenizer::{Token, TokenKind};
use crate::value::{
    format_number, function_parts, parse_angle_degrees, parse_calc_quantity, single_token,
    split_commas, split_components, trim_tokens, CalcQuantity, ViewportSize,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f64,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: f64) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0.0);

    pub fn from_hex(value: &str) -> Option<Self> {
        let bytes = value.as_bytes();
        let all_hex = bytes.iter().all(|byte| byte.is_ascii_hexdigit());
        if !all_hex {
            return None;
        }
        let digit = |index: usize| -> u8 {
            let byte = bytes[index];
            match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => 0,
            }
        };
        match bytes.len() {
            3 => Some(Self::rgb(
                digit(0) * 17,
                digit(1) * 17,
                digit(2) * 17,
            )),
            4 => Some(Self::rgba(
                digit(0) * 17,
                digit(1) * 17,
                digit(2) * 17,
                (digit(3) * 17) as f64 / 255.0,
            )),
            6 => Some(Self::rgb(
                digit(0) * 16 + digit(1),
                digit(2) * 16 + digit(3),
                digit(4) * 16 + digit(5),
            )),
            8 => Some(Self::rgba(
                digit(0) * 16 + digit(1),
                digit(2) * 16 + digit(3),
                digit(4) * 16 + digit(5),
                (digit(6) * 16 + digit(7)) as f64 / 255.0,
            )),
            _ => None,
        }
    }

    pub fn to_css_string(self) -> String {
        let alpha = self.a.clamp(0.0, 1.0);
        if (alpha - 1.0).abs() < 1e-9 {
            format!("rgb({}, {}, {})", self.r, self.g, self.b)
        } else {
            format!(
                "rgba({}, {}, {}, {})",
                self.r,
                self.g,
                self.b,
                format_number(alpha)
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorSpec {
    Color(Color),
    CurrentColor,
}

pub fn named_color(name: &str) -> Option<Color> {
    let lower = name.to_ascii_lowercase();
    let hex = match lower.as_str() {
        "aliceblue" => "f0f8ff",
        "antiquewhite" => "faebd7",
        "aqua" => "00ffff",
        "aquamarine" => "7fffd4",
        "azure" => "f0ffff",
        "beige" => "f5f5dc",
        "bisque" => "ffe4c4",
        "black" => "000000",
        "blanchedalmond" => "ffebcd",
        "blue" => "0000ff",
        "blueviolet" => "8a2be2",
        "brown" => "a52a2a",
        "burlywood" => "deb887",
        "cadetblue" => "5f9ea0",
        "chartreuse" => "7fff00",
        "chocolate" => "d2691e",
        "coral" => "ff7f50",
        "cornflowerblue" => "6495ed",
        "cornsilk" => "fff8dc",
        "crimson" => "dc143c",
        "cyan" => "00ffff",
        "darkblue" => "00008b",
        "darkcyan" => "008b8b",
        "darkgoldenrod" => "b8860b",
        "darkgray" | "darkgrey" => "a9a9a9",
        "darkgreen" => "006400",
        "darkkhaki" => "bdb76b",
        "darkmagenta" => "8b008b",
        "darkolivegreen" => "556b2f",
        "darkorange" => "ff8c00",
        "darkorchid" => "9932cc",
        "darkred" => "8b0000",
        "darksalmon" => "e9967a",
        "darkseagreen" => "8fbc8f",
        "darkslateblue" => "483d8b",
        "darkslategray" | "darkslategrey" => "2f4f4f",
        "darkturquoise" => "00ced1",
        "darkviolet" => "9400d3",
        "deeppink" => "ff1493",
        "deepskyblue" => "00bfff",
        "dimgray" | "dimgrey" => "696969",
        "dodgerblue" => "1e90ff",
        "firebrick" => "b22222",
        "floralwhite" => "fffaf0",
        "forestgreen" => "228b22",
        "fuchsia" => "ff00ff",
        "gainsboro" => "dcdcdc",
        "ghostwhite" => "f8f8ff",
        "gold" => "ffd700",
        "goldenrod" => "daa520",
        "gray" | "grey" => "808080",
        "green" => "008000",
        "greenyellow" => "adff2f",
        "honeydew" => "f0fff0",
        "hotpink" => "ff69b4",
        "indianred" => "cd5c5c",
        "indigo" => "4b0082",
        "ivory" => "fffff0",
        "khaki" => "f0e68c",
        "lavender" => "e6e6fa",
        "lavenderblush" => "fff0f5",
        "lawngreen" => "7cfc00",
        "lemonchiffon" => "fffacd",
        "lightblue" => "add8e6",
        "lightcoral" => "f08080",
        "lightcyan" => "e0ffff",
        "lightgoldenrodyellow" => "fafad2",
        "lightgray" | "lightgrey" => "d3d3d3",
        "lightgreen" => "90ee90",
        "lightpink" => "ffb6c1",
        "lightsalmon" => "ffa07a",
        "lightseagreen" => "20b2aa",
        "lightskyblue" => "87cefa",
        "lightslategray" | "lightslategrey" => "778899",
        "lightsteelblue" => "b0c4de",
        "lightyellow" => "ffffe0",
        "lime" => "00ff00",
        "limegreen" => "32cd32",
        "linen" => "faf0e6",
        "magenta" => "ff00ff",
        "maroon" => "800000",
        "mediumaquamarine" => "66cdaa",
        "mediumblue" => "0000cd",
        "mediumorchid" => "ba55d3",
        "mediumpurple" => "9370db",
        "mediumseagreen" => "3cb371",
        "mediumslateblue" => "7b68ee",
        "mediumspringgreen" => "00fa9a",
        "mediumturquoise" => "48d1cc",
        "mediumvioletred" => "c71585",
        "midnightblue" => "191970",
        "mintcream" => "f5fffa",
        "mistyrose" => "ffe4e1",
        "moccasin" => "ffe4b5",
        "navajowhite" => "ffdead",
        "navy" => "000080",
        "oldlace" => "fdf5e6",
        "olive" => "808000",
        "olivedrab" => "6b8e23",
        "orange" => "ffa500",
        "orangered" => "ff4500",
        "orchid" => "da70d6",
        "palegoldenrod" => "eee8aa",
        "palegreen" => "98fb98",
        "paleturquoise" => "afeeee",
        "palevioletred" => "db7093",
        "papayawhip" => "ffefd5",
        "peachpuff" => "ffdab9",
        "peru" => "cd853f",
        "pink" => "ffc0cb",
        "plum" => "dda0dd",
        "powderblue" => "b0e0e6",
        "purple" => "800080",
        "rebeccapurple" => "663399",
        "red" => "ff0000",
        "rosybrown" => "bc8f8f",
        "royalblue" => "4169e1",
        "saddlebrown" => "8b4513",
        "salmon" => "fa8072",
        "sandybrown" => "f4a460",
        "seagreen" => "2e8b57",
        "seashell" => "fff5ee",
        "sienna" => "a0522d",
        "silver" => "c0c0c0",
        "skyblue" => "87ceeb",
        "slateblue" => "6a5acd",
        "slategray" | "slategrey" => "708090",
        "snow" => "fffafa",
        "springgreen" => "00ff7f",
        "steelblue" => "4682b4",
        "tan" => "d2b48c",
        "teal" => "008080",
        "thistle" => "d8bfd8",
        "tomato" => "ff6347",
        "turquoise" => "40e0d0",
        "violet" => "ee82ee",
        "wheat" => "f5deb3",
        "white" => "ffffff",
        "whitesmoke" => "f5f5f5",
        "yellow" => "ffff00",
        "yellowgreen" => "9acd32",
        "transparent" => return Some(Color::TRANSPARENT),
        _ => return None,
    };
    Color::from_hex(hex)
}

fn hex_from_integer_parts(number: &crate::tokenizer::Number, unit: &str) -> Option<Color> {
    if !number.integer {
        return None;
    }
    let integer = number.int_value?;
    if integer < 0 {
        return None;
    }
    let mut digits = integer.to_string();
    digits.push_str(unit);
    if digits.len() > 6 {
        return None;
    }
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    while digits.len() < 6 {
        digits.insert(0, '0');
    }
    Color::from_hex(&digits)
}

fn quirky_ident_color(value: &str, allow_quirky: bool) -> Option<Color> {
    if !allow_quirky {
        return None;
    }
    if value.len() == 3 || value.len() == 6 {
        Color::from_hex(value)
    } else {
        None
    }
}

fn parse_channel(tokens: &[Token]) -> Option<CalcQuantity> {
    let trimmed = trim_tokens(tokens);
    if trimmed.is_empty() {
        return None;
    }
    if let Some((name, _)) = function_parts(trimmed) {
        if name.eq_ignore_ascii_case("calc") {
            return parse_calc_quantity(trimmed, 16.0, ViewportSize::default());
        }
        return None;
    }
    let token = single_token(trimmed)?;
    match &token.kind {
        TokenKind::Number(number) => Some(CalcQuantity::Number(number.value)),
        TokenKind::Percentage(number) => Some(CalcQuantity::Percent(number.value)),
        _ => None,
    }
}

fn rgb_channel(tokens: &[Token]) -> Option<f64> {
    match parse_channel(tokens)? {
        CalcQuantity::Number(value) => Some(value.clamp(0.0, 255.0)),
        CalcQuantity::Percent(value) => Some((value / 100.0 * 255.0).clamp(0.0, 255.0)),
        CalcQuantity::Length(_) => None,
    }
}

fn alpha_channel(tokens: &[Token]) -> Option<f64> {
    match parse_channel(tokens)? {
        CalcQuantity::Number(value) => Some(value.clamp(0.0, 1.0)),
        CalcQuantity::Percent(value) => Some((value / 100.0).clamp(0.0, 1.0)),
        CalcQuantity::Length(_) => None,
    }
}

fn hsl_percent(tokens: &[Token]) -> Option<f64> {
    match parse_channel(tokens)? {
        CalcQuantity::Number(value) => Some((value / 100.0).clamp(0.0, 1.0)),
        CalcQuantity::Percent(value) => Some((value / 100.0).clamp(0.0, 1.0)),
        CalcQuantity::Length(_) => None,
    }
}

fn hue_component(tokens: &[Token]) -> Option<f64> {
    let trimmed = trim_tokens(tokens);
    if let Some((name, _)) = function_parts(trimmed) {
        if name.eq_ignore_ascii_case("calc") {
            return match parse_calc_quantity(trimmed, 16.0, ViewportSize::default())? {
                CalcQuantity::Number(value) => Some(value),
                _ => None,
            };
        }
        return None;
    }
    parse_angle_degrees(trimmed)
}

fn hsl_to_rgb(hue: f64, saturation: f64, lightness: f64) -> (u8, u8, u8) {
    let h = ((hue % 360.0) + 360.0) % 360.0 / 360.0;
    let s = saturation.clamp(0.0, 1.0);
    let l = lightness.clamp(0.0, 1.0);
    if s == 0.0 {
        let value = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return (value, value, value);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |mut t: f64| -> u8 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        let value = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (value * 255.0).round().clamp(0.0, 255.0) as u8
    };
    (
        channel(h + 1.0 / 3.0),
        channel(h),
        channel(h - 1.0 / 3.0),
    )
}

fn parse_color_function(name: &str, inner: &[Token]) -> Option<Color> {
    let lower = name.to_ascii_lowercase();
    let comma_parts = split_commas(inner);
    let is_rgb = matches!(lower.as_str(), "rgb" | "rgba");
    let is_hsl = matches!(lower.as_str(), "hsl" | "hsla");
    if !is_rgb && !is_hsl {
        return None;
    }
    let (components, alpha_tokens): (Vec<&[Token]>, Option<&[Token]>) =
        if comma_parts.len() >= 2 {
            if !(3..=4).contains(&comma_parts.len()) {
                return None;
            }
            if comma_parts.iter().any(|part| trim_tokens(part).is_empty()) {
                return None;
            }
            let alpha = if comma_parts.len() == 4 {
                Some(comma_parts[3])
            } else {
                None
            };
            (comma_parts[..3].to_vec(), alpha)
        } else {
            let parts = split_components(inner);
            let mut values = Vec::new();
            let mut alpha = None;
            let mut expect_alpha = false;
            for part in parts {
                let trimmed = trim_tokens(part);
                if matches!(single_token(trimmed).map(|token| &token.kind), Some(TokenKind::Delim('/'))) {
                    expect_alpha = true;
                    continue;
                }
                let slash_parts = split_slash(trimmed);
                if slash_parts.len() == 2 {
                    values.push(slash_parts[0]);
                    token_assign(&mut alpha, slash_parts[1]);
                    expect_alpha = false;
                    continue;
                }
                if slash_parts.len() > 2 {
                    return None;
                }
                if expect_alpha {
                    token_assign(&mut alpha, trimmed);
                    expect_alpha = false;
                } else {
                    values.push(trimmed);
                }
            }
            if values.len() != 3 {
                return None;
            }
            (values, alpha)
        };
    let alpha = match alpha_tokens {
        Some(tokens) => alpha_channel(tokens)?,
        None => 1.0,
    };
    if is_rgb {
        let r = rgb_channel(components[0])?.round().clamp(0.0, 255.0) as u8;
        let g = rgb_channel(components[1])?.round().clamp(0.0, 255.0) as u8;
        let b = rgb_channel(components[2])?.round().clamp(0.0, 255.0) as u8;
        Some(Color::rgba(r, g, b, alpha))
    } else {
        let hue = hue_component(components[0])?;
        let saturation = hsl_percent(components[1])?;
        let lightness = hsl_percent(components[2])?;
        let (r, g, b) = hsl_to_rgb(hue, saturation, lightness);
        Some(Color::rgba(r, g, b, alpha))
    }
}

fn token_assign<'a>(slot: &mut Option<&'a [Token]>, value: &'a [Token]) {
    if slot.is_none() {
        *slot = Some(value);
    }
}

fn split_slash(tokens: &[Token]) -> Vec<&[Token]> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Function(_) | TokenKind::LeftParen => depth += 1,
            TokenKind::RightParen => depth = depth.saturating_sub(1),
            TokenKind::Delim('/') if depth == 0 => {
                parts.push(trim_tokens(&tokens[start..index]));
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(trim_tokens(&tokens[start..]));
    if parts.len() == 1 {
        let sole = parts[0];
        if matches!(
            single_token(sole).map(|token| &token.kind),
            Some(TokenKind::Delim('/'))
        ) {
            return Vec::new();
        }
    }
    parts
}

pub fn parse_color_spec(tokens: &[Token], quirks: bool, allow_quirky: bool) -> Option<ColorSpec> {
    let trimmed = trim_tokens(tokens);
    if trimmed.is_empty() {
        return None;
    }
    if let Some((name, inner)) = function_parts(trimmed) {
        return parse_color_function(name, inner).map(ColorSpec::Color);
    }
    let token = single_token(trimmed)?;
    match &token.kind {
        TokenKind::Ident(value) => {
            if value.eq_ignore_ascii_case("currentcolor") {
                return Some(ColorSpec::CurrentColor);
            }
            if let Some(color) = named_color(value) {
                return Some(ColorSpec::Color(color));
            }
            let quirky = quirks && allow_quirky;
            quirky_ident_color(value, quirky).map(ColorSpec::Color)
        }
        TokenKind::Hash { value, .. } => Color::from_hex(value).map(ColorSpec::Color),
        TokenKind::Number(number) if quirks && allow_quirky => {
            hex_from_integer_parts(number, "").map(ColorSpec::Color)
        }
        TokenKind::Dimension { number, unit } if quirks && allow_quirky => {
            hex_from_integer_parts(number, unit).map(ColorSpec::Color)
        }
        _ => None,
    }
}

pub fn parse_color(tokens: &[Token], quirks: bool, allow_quirky: bool) -> Option<Color> {
    match parse_color_spec(tokens, quirks, allow_quirky)? {
        ColorSpec::Color(color) => Some(color),
        ColorSpec::CurrentColor => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenizer::tokenize;

    fn color_of(input: &str, quirks: bool) -> Option<Color> {
        let tokens = tokenize(input);
        let tokens: Vec<Token> = tokens
            .into_iter()
            .filter(|token| !token.is_eof())
            .collect();
        parse_color(&tokens, quirks, true)
    }

    #[test]
    fn parses_named_hash_and_function_colors() {
        assert_eq!(color_of("red", false), Some(Color::rgb(255, 0, 0)));
        assert_eq!(color_of("green", false), Some(Color::rgb(0, 128, 0)));
        assert_eq!(color_of("#7ff", false), Some(Color::rgb(119, 255, 255)));
        assert_eq!(
            color_of("rgb(119, 255, 255)", false),
            Some(Color::rgb(119, 255, 255))
        );
        assert_eq!(
            color_of("rgba(119, 255, 255, 001)", false),
            Some(Color::rgb(119, 255, 255))
        );
        assert_eq!(
            color_of("hsl(100, 100%, 100%)", false),
            Some(Color::rgb(255, 255, 255))
        );
        assert_eq!(
            color_of("rgb(calc(100 + 155), 255, 255)", false),
            Some(Color::rgb(255, 255, 255))
        );
    }

    #[test]
    fn parses_quirky_hashless_colors() {
        for (input, expected) in [
            ("123", Color::rgb(0, 1, 35)),
            ("000", Color::rgb(0, 0, 0)),
            ("abc", Color::rgb(170, 187, 204)),
            ("112233", Color::rgb(17, 34, 51)),
            ("012233", Color::rgb(1, 34, 51)),
            ("002233", Color::rgb(0, 34, 51)),
            ("aabbcc", Color::rgb(170, 187, 204)),
            ("12\\33 ", Color::rgb(0, 1, 35)),
            ("+123", Color::rgb(0, 1, 35)),
            ("+1a", Color::rgb(0, 0, 26)),
            ("+12345a", Color::rgb(18, 52, 90)),
        ] {
            assert_eq!(color_of(input, true), Some(expected), "{input}");
        }
        for input in [
            "1234567",
            "12345678",
            "a",
            "aa",
            "aaaa",
            "aaaaa",
            "aaaaaaa",
            "+1234567",
            "-1",
            "1.1",
            "1.0a",
            "+/**/123",
            "-/**/123",
            "abg",
            "@abc",
            "\"abc\"",
            "url(a)",
            "#a",
            "#aa",
            "111111a",
            "1%",
            "calc(123)",
        ] {
            assert_eq!(color_of(input, true), None, "{input}");
        }
        assert_eq!(color_of("123", false), None);
    }
}
