use crate::bloom::AncestorBloomFilter;
use crate::color::{Color, ColorSpec};
use crate::computed::{
    format_spec_value, is_inherited_property, initial_values, ComputedStyle,
};
use crate::expand::expand_declaration;
use crate::parser::{
    media_query_matches, parse_inline_style, serialize_tokens, supports_condition_matches,
    Declaration, MediaContext, Rule, Stylesheet,
};
use crate::properties::SpecValue;
use crate::selector::{MatchContext, SelectorList, Specificity};
use crate::tokenizer::{preprocess, Token, TokenKind, Tokenizer};
use crate::value::{format_px, single_token, trim_tokens, Distance, ViewportSize};
use apricus_dom::{Document, Namespace, NodeId, NodeKind, QuirksMode};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

const UA_CSS: &str = "head, style, script, title, meta, link { display: none; } html, body, div, p, main, section, article, header, footer, nav, ul, ol, h1, h2, h3, h4, h5, h6, table, form, fieldset, blockquote, pre, figure, figcaption, dl, dt, dd, address { display: block; } li { display: list-item; } button, input, select, textarea { display: inline-block; } table { display: table; } thead { display: table-header-group; } tbody { display: table-row-group; } tfoot { display: table-footer-group; } tr { display: table-row; } td, th { display: table-cell; } caption { display: table-caption; } col { display: table-column; } colgroup { display: table-column-group; } input[type=\"hidden\" i] { display: none; } input[type=\"radio\" i], input[type=\"checkbox\" i], input[type=\"reset\" i], input[type=\"button\" i], input[type=\"submit\" i], input[type=\"color\" i], input[type=\"search\" i], select, button { box-sizing: border-box; }";

const UA_QUIRKS_CSS: &str = "input:not([type=\"image\" i]), textarea { box-sizing: border-box; }";

const UA_REPLACED_CSS: &str = "img, canvas, video, iframe, object, embed { display: inline-block; } ul { list-style-type: disc; } ol { list-style-type: decimal; } a:any-link { color: rgb(0, 0, 238); text-decoration: underline; }";

const UA_FORM_CSS: &str = "input, button, select, textarea { font-family: sans-serif; font-size: 13.3333px; line-height: normal; color: rgb(0, 0, 0); background-color: rgb(255, 255, 255); border: 1px solid rgb(118, 118, 118); padding: 1px 2px; } button, input[type=\"submit\" i], input[type=\"reset\" i], input[type=\"button\" i] { background-color: rgb(239, 239, 239); padding: 1px 6px; } textarea { padding: 2px; } select { padding: 0 2px; } input[type=\"checkbox\" i], input[type=\"radio\" i] { width: 13px; height: 13px; padding: 0; } input[type=\"hidden\" i] { display: none; }";

const UA_TYPOGRAPHY_CSS: &str = "body { margin: 8px; } b, strong { font-weight: bold; } i, em, cite, var { font-style: italic; } h1, h2, h3, h4, h5, h6 { font-weight: bold; margin-top: 0.67em; margin-bottom: 0.67em; } h1 { font-size: 2em; } h2 { font-size: 1.5em; } h3 { font-size: 1.17em; } h4 { font-size: 1em; } h5 { font-size: 0.83em; } h6 { font-size: 0.67em; } p, dl, blockquote, figure, pre { margin-top: 1em; margin-bottom: 1em; } ul, ol { margin-top: 1em; margin-bottom: 1em; padding-left: 40px; } pre { white-space: pre; font-family: monospace; } code, kbd, samp { font-family: monospace; } hr { display: block; margin-top: 0.5em; margin-bottom: 0.5em; border-top: 1px solid rgb(128, 128, 128); }";

fn ua_stylesheet() -> &'static Stylesheet {
    static UA: OnceLock<Stylesheet> = OnceLock::new();
    UA.get_or_init(|| Stylesheet::parse(UA_CSS))
}

fn ua_quirks_stylesheet() -> &'static Stylesheet {
    static UA_QUIRKS: OnceLock<Stylesheet> = OnceLock::new();
    UA_QUIRKS.get_or_init(|| Stylesheet::parse(UA_QUIRKS_CSS))
}

fn ua_typography_stylesheet() -> &'static Stylesheet {
    static UA_TYPOGRAPHY: OnceLock<Stylesheet> = OnceLock::new();
    UA_TYPOGRAPHY.get_or_init(|| Stylesheet::parse(UA_TYPOGRAPHY_CSS))
}

fn ua_replaced_stylesheet() -> &'static Stylesheet {
    static UA_REPLACED: OnceLock<Stylesheet> = OnceLock::new();
    UA_REPLACED.get_or_init(|| Stylesheet::parse(UA_REPLACED_CSS))
}

fn ua_form_stylesheet() -> &'static Stylesheet {
    static UA_FORM: OnceLock<Stylesheet> = OnceLock::new();
    UA_FORM.get_or_init(|| Stylesheet::parse(UA_FORM_CSS))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    UserAgent,
    User,
    Author,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CascadeKey {
    rank: u8,
    inline: u8,
    ids: u32,
    classes: u32,
    types: u32,
    order: usize,
}

impl CascadeKey {
    fn new(
        origin: Origin,
        important: bool,
        inline: bool,
        specificity: Specificity,
        order: usize,
    ) -> Self {
        Self {
            rank: origin_rank(origin, important),
            inline: u8::from(inline),
            ids: specificity.ids,
            classes: specificity.classes,
            types: specificity.types,
            order,
        }
    }
}

fn origin_rank(origin: Origin, important: bool) -> u8 {
    match (origin, important) {
        (Origin::UserAgent, false) => 0,
        (Origin::User, false) => 1,
        (Origin::Author, false) => 2,
        (Origin::Author, true) => 3,
        (Origin::User, true) => 4,
        (Origin::UserAgent, true) => 5,
    }
}

struct OrderedDeclaration {
    declaration: Declaration,
    order: usize,
}

struct FlatRule {
    origin: Origin,
    selectors: SelectorList,
    declarations: Vec<OrderedDeclaration>,
}

struct MatchedDeclaration {
    key: CascadeKey,
    declaration: Declaration,
}

pub struct LoadedStylesheet {
    pub sheet: Stylesheet,
    pub base_url: Option<String>,
}

pub struct StyleResolver {
    pub media: MediaContext,
    pub viewport: ViewportSize,
    pub user_sheets: Vec<Stylesheet>,
    pub author_sheets: Vec<Stylesheet>,
    pub document_sheets: Vec<LoadedStylesheet>,
    pub collect_document_styles: bool,
    pub stylesheet_loader: Option<Box<dyn Fn(&str) -> Option<String> + Send + Sync>>,
    pub base_url: Option<String>,
    pub include_user_agent: bool,
}

struct SheetSource<'a> {
    media: &'a MediaContext,
    loader: Option<&'a (dyn Fn(&str) -> Option<String> + Send + Sync)>,
    visited: HashSet<String>,
}

impl Default for StyleResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl StyleResolver {
    pub fn new() -> Self {
        Self {
            media: MediaContext::default(),
            viewport: ViewportSize::default(),
            user_sheets: Vec::new(),
            author_sheets: Vec::new(),
            document_sheets: Vec::new(),
            collect_document_styles: true,
            stylesheet_loader: None,
            base_url: None,
            include_user_agent: true,
        }
    }

    pub fn resolve(&self, document: &Document) -> ComputedStyleMap {
        let mut rules = Vec::new();
        let mut order = 0usize;
        let loader = self.stylesheet_loader.as_deref();
        let mut source = SheetSource {
            media: &self.media,
            loader,
            visited: HashSet::new(),
        };
        if self.include_user_agent {
            collect_sheet_rules(
                ua_stylesheet(),
                Origin::UserAgent,
                &mut source,
                &mut order,
                &mut rules,
                self.base_url.as_deref(),
            );
            if document.quirks_mode == QuirksMode::Quirks {
                collect_sheet_rules(
                    ua_quirks_stylesheet(),
                    Origin::UserAgent,
                    &mut source,
                    &mut order,
                    &mut rules,
                    self.base_url.as_deref(),
                );
            }
            collect_sheet_rules(
                ua_typography_stylesheet(),
                Origin::UserAgent,
                &mut source,
                &mut order,
                &mut rules,
                self.base_url.as_deref(),
            );
            collect_sheet_rules(
                ua_replaced_stylesheet(),
                Origin::UserAgent,
                &mut source,
                &mut order,
                &mut rules,
                self.base_url.as_deref(),
            );
            collect_sheet_rules(
                ua_form_stylesheet(),
                Origin::UserAgent,
                &mut source,
                &mut order,
                &mut rules,
                self.base_url.as_deref(),
            );
        }
        for sheet in &self.user_sheets {
            collect_sheet_rules(
                sheet,
                Origin::User,
                &mut source,
                &mut order,
                &mut rules,
                self.base_url.as_deref(),
            );
        }
        if self.collect_document_styles {
            for element in document.descendants_inclusive(document.root()) {
                if !is_style_element(document, element) {
                    continue;
                }
                if let Some(media_attr) = document.attribute(element, "media") {
                    if !media_query_matches(media_attr, &self.media) {
                        continue;
                    }
                }
                if let Some(kind) = document.attribute(element, "type") {
                    if !kind.trim().is_empty() && !kind.trim().eq_ignore_ascii_case("text/css") {
                        continue;
                    }
                }
                let mut css = String::new();
                for node in document.descendants(element) {
                    if let Some(NodeKind::Text(text)) = document.kind(node) {
                        css.push_str(text);
                    }
                }
                let sheet = Stylesheet::parse(&css);
                collect_sheet_rules(
                    &sheet,
                    Origin::Author,
                    &mut source,
                    &mut order,
                    &mut rules,
                    self.base_url.as_deref(),
                );
            }
        }
        for loaded in &self.document_sheets {
            collect_sheet_rules(
                &loaded.sheet,
                Origin::Author,
                &mut source,
                &mut order,
                &mut rules,
                loaded.base_url.as_deref().or(self.base_url.as_deref()),
            );
        }
        for sheet in &self.author_sheets {
            collect_sheet_rules(
                sheet,
                Origin::Author,
                &mut source,
                &mut order,
                &mut rules,
                self.base_url.as_deref(),
            );
        }
        let inline_base = order;
        let elements: Vec<(NodeId, usize)> = document
            .descendants_inclusive(document.root())
            .filter(|node| matches!(document.kind(*node), Some(NodeKind::Element(_))))
            .map(|node| {
                let depth = document
                    .ancestors(node)
                    .filter(|ancestor| matches!(document.kind(*ancestor), Some(NodeKind::Element(_))))
                    .count();
                (node, depth)
            })
            .collect();
        let match_one = |element: NodeId| {
            let filter = AncestorBloomFilter::for_element(document, element);
            let context = MatchContext::new(document).with_ancestor_filter(&filter);
            let mut found = Vec::new();
            for rule in &rules {
                let mut best: Option<Specificity> = None;
                for selector in &rule.selectors.selectors {
                    if selector.matches_with_context(&context, element) {
                        let specificity = selector.specificity();
                        if best.map_or(true, |current| specificity > current) {
                            best = Some(specificity);
                        }
                    }
                }
                let Some(specificity) = best else {
                    continue;
                };
                for ordered in &rule.declarations {
                    found.push(MatchedDeclaration {
                        key: CascadeKey::new(
                            rule.origin,
                            ordered.declaration.important,
                            false,
                            specificity,
                            ordered.order,
                        ),
                        declaration: ordered.declaration.clone(),
                    });
                }
            }
            if let Some(style_text) = document.attribute(element, "style") {
                for (index, declaration) in parse_inline_style(style_text).into_iter().enumerate() {
                    found.push(MatchedDeclaration {
                        key: CascadeKey::new(
                            Origin::Author,
                            declaration.important,
                            true,
                            Specificity::default(),
                            inline_base + index,
                        ),
                        declaration,
                    });
                }
            }
            found.sort_by_key(|entry| entry.key);
            found
        };
        let matched: Vec<(NodeId, usize, Vec<MatchedDeclaration>)> = if elements.len() >= 64 {
            elements
                .par_iter()
                .map(|&(element, depth)| (element, depth, match_one(element)))
                .collect()
        } else {
            elements
                .iter()
                .map(|&(element, depth)| (element, depth, match_one(element)))
                .collect()
        };
        let max_depth = matched.iter().map(|entry| entry.1).max().unwrap_or(0);
        let quirks = document.quirks_mode == QuirksMode::Quirks;
        let mut styles: HashMap<NodeId, ComputedStyle> = HashMap::new();
        for level in 0..=max_depth {
            let indices: Vec<usize> = matched
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.1 == level)
                .map(|(index, _)| index)
                .collect();
            let resolve_one = |index: usize| {
                let (element, _, declarations) = &matched[index];
                let parent_style = document.parent(*element).and_then(|parent| styles.get(&parent));
                let style = resolve_element(
                    declarations,
                    parent_style,
                    quirks,
                    self.viewport,
                );
                (*element, style)
            };
            let resolved: Vec<(NodeId, ComputedStyle)> = if indices.len() >= 32 {
                indices.into_par_iter().map(resolve_one).collect()
            } else {
                indices.into_iter().map(resolve_one).collect()
            };
            for (element, style) in resolved {
                styles.insert(element, style);
            }
        }
        ComputedStyleMap { styles }
    }
}

pub struct ComputedStyleMap {
    styles: HashMap<NodeId, ComputedStyle>,
}

impl ComputedStyleMap {
    pub fn get(&self, element: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(&element)
    }

    pub fn property(&self, element: NodeId, name: &str) -> String {
        self.styles
            .get(&element)
            .map(|style| style.get_property(name))
            .unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.styles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.styles.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &ComputedStyle)> {
        self.styles.iter().map(|(node, style)| (*node, style))
    }
}

pub fn compute_document_styles(document: &Document) -> ComputedStyleMap {
    StyleResolver::new().resolve(document)
}

pub fn compute_styles(document: &Document) -> ComputedStyleMap {
    compute_document_styles(document)
}

fn is_style_element(document: &Document, element: NodeId) -> bool {
    document.element(element).is_some_and(|data| {
        data.namespace == Namespace::Html
            && document.resolve(data.name).eq_ignore_ascii_case("style")
    })
}

fn collect_sheet_rules(
    sheet: &Stylesheet,
    origin: Origin,
    source: &mut SheetSource<'_>,
    order: &mut usize,
    output: &mut Vec<FlatRule>,
    base_url: Option<&str>,
) {
    collect_rules(&sheet.rules, origin, source, order, output, base_url);
}

fn collect_rules(
    rules: &[Rule],
    origin: Origin,
    source: &mut SheetSource<'_>,
    order: &mut usize,
    output: &mut Vec<FlatRule>,
    base_url: Option<&str>,
) {
    for rule in rules {
        match rule {
            Rule::Style(style) => {
                if style.declarations.is_empty() {
                    continue;
                }
                let mut declarations = Vec::new();
                for declaration in &style.declarations {
                    declarations.push(OrderedDeclaration {
                        declaration: declaration.clone(),
                        order: *order,
                    });
                    *order += 1;
                }
                output.push(FlatRule {
                    origin,
                    selectors: style.selectors.clone(),
                    declarations,
                });
            }
            Rule::Media(nested) => {
                if media_query_matches(&nested.query, source.media) {
                    collect_rules(&nested.rules, origin, source, order, output, base_url);
                }
            }
            Rule::Supports(nested) => {
                if supports_condition_matches(&nested.condition) {
                    collect_rules(&nested.rules, origin, source, order, output, base_url);
                }
            }
            Rule::Import(import) => {
                if !import.media.trim().is_empty()
                    && !media_query_matches(&import.media, source.media)
                {
                    continue;
                }
                let Some(loader) = source.loader else {
                    continue;
                };
                if source.visited.len() >= 64 {
                    continue;
                }
                let target = join_url(base_url, &import.href);
                if !source.visited.insert(target.clone()) {
                    continue;
                }
                let Some(css) = loader(&target) else {
                    continue;
                };
                let sheet = Stylesheet::parse(&css);
                collect_rules(
                    &sheet.rules,
                    origin,
                    source,
                    order,
                    output,
                    Some(&target),
                );
            }
            Rule::At(_) => {}
        }
    }
}

fn join_url(base: Option<&str>, reference: &str) -> String {
    let reference = reference.trim();
    if reference.contains("://") || reference.starts_with("data:") {
        return reference.to_owned();
    }
    let Some(base) = base else {
        return reference.to_owned();
    };
    match url::Url::parse(base) {
        Ok(base_url) => base_url
            .join(reference)
            .map(|joined| joined.to_string())
            .unwrap_or_else(|_| reference.to_owned()),
        Err(_) => {
            let base_path = std::path::Path::new(base);
            let parent = if base_path.is_dir() {
                base_path
            } else {
                base_path.parent().unwrap_or(base_path)
            };
            parent
                .join(reference)
                .to_string_lossy()
                .replace('\\', "/")
        }
    }
}

fn resolve_element(
    declarations: &[MatchedDeclaration],
    parent: Option<&ComputedStyle>,
    quirks: bool,
    viewport: ViewportSize,
) -> ComputedStyle {
    let mut custom = parent
        .map(|style| style.custom_properties.clone())
        .unwrap_or_default();
    let mut raw_custom: BTreeMap<String, Vec<Token>> = BTreeMap::new();
    for matched in declarations {
        if matched.declaration.custom {
            raw_custom.insert(
                matched.declaration.name.clone(),
                trim_tokens(&matched.declaration.tokens).to_vec(),
            );
        }
    }
    let mut pending: BTreeMap<String, Vec<Token>> = BTreeMap::new();
    for (name, tokens) in raw_custom {
        if let Some(keyword) = crate::properties::css_wide_keyword(&tokens) {
            match keyword {
                crate::properties::CssWide::Initial => {
                    custom.remove(&name);
                }
                crate::properties::CssWide::Inherit
                | crate::properties::CssWide::Unset
                | crate::properties::CssWide::Revert => {}
            }
            continue;
        }
        custom.remove(&name);
        pending.insert(name, tokens);
    }
    loop {
        let mut progressed = false;
        let names: Vec<String> = pending.keys().cloned().collect();
        for name in names {
            let Some(tokens) = pending.get(&name) else {
                continue;
            };
            if let Some(substituted) = substitute_tokens(tokens, &custom, 0) {
                custom.insert(name.clone(), serialize_tokens(&substituted));
                pending.remove(&name);
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    for name in pending.keys() {
        custom.remove(name);
    }
    let mut specified: BTreeMap<String, SpecValue> = BTreeMap::new();
    for matched in declarations {
        if matched.declaration.custom {
            continue;
        }
        let Some(tokens) = substitute_tokens(&matched.declaration.tokens, &custom, 0) else {
            continue;
        };
        let value = serialize_tokens(&tokens);
        let declaration = Declaration {
            name: matched.declaration.name.clone(),
            tokens,
            value,
            important: matched.declaration.important,
            custom: false,
        };
        for (property, spec) in expand_declaration(&declaration, quirks, viewport) {
            specified.insert(property, spec);
        }
    }
    compute_style(specified, custom, parent, viewport)
}

fn split_var_arguments(inner: &[Token]) -> Option<(&[Token], Option<&[Token]>)> {
    let mut paren = 0usize;
    let mut square = 0usize;
    let mut curly = 0usize;
    for (index, token) in inner.iter().enumerate() {
        match &token.kind {
            TokenKind::Function(_) | TokenKind::LeftParen => paren += 1,
            TokenKind::RightParen => paren = paren.saturating_sub(1),
            TokenKind::LeftSquare => square += 1,
            TokenKind::RightSquare => square = square.saturating_sub(1),
            TokenKind::LeftCurly => curly += 1,
            TokenKind::RightCurly => curly = curly.saturating_sub(1),
            TokenKind::Comma if paren == 0 && square == 0 && curly == 0 => {
                let first = trim_tokens(&inner[..index]);
                let fallback = trim_tokens(&inner[index + 1..]);
                return Some((first, Some(fallback)));
            }
            _ => {}
        }
    }
    Some((trim_tokens(inner), None))
}

fn substitute_tokens(
    tokens: &[Token],
    custom: &BTreeMap<String, String>,
    depth: usize,
) -> Option<Vec<Token>> {
    if depth > 32 {
        return None;
    }
    let mut output = Vec::new();
    let mut index = 0usize;
    while index < tokens.len() {
        let token = &tokens[index];
        if token.is_eof() {
            break;
        }
        if let TokenKind::Function(name) = &token.kind {
            if name.eq_ignore_ascii_case("var") {
                let mut level = 1usize;
                let mut close = None;
                let mut cursor = index + 1;
                while cursor < tokens.len() {
                    match &tokens[cursor].kind {
                        TokenKind::Function(_) | TokenKind::LeftParen => level += 1,
                        TokenKind::RightParen => {
                            level -= 1;
                            if level == 0 {
                                close = Some(cursor);
                                break;
                            }
                        }
                        TokenKind::Eof => break,
                        _ => {}
                    }
                    cursor += 1;
                }
                let close = close?;
                let inner = &tokens[index + 1..close];
                let (first, fallback) = split_var_arguments(inner)?;
                let name = single_token(first)?;
                let TokenKind::Ident(custom_name) = &name.kind else {
                    return None;
                };
                if !custom_name.starts_with("--") {
                    return None;
                }
                if let Some(value) = custom.get(custom_name) {
                    let replacement = tokenize_value(value);
                    let substituted = substitute_tokens(&replacement, custom, depth + 1)?;
                    output.extend(substituted);
                } else if let Some(fallback) = fallback {
                    let substituted = substitute_tokens(fallback, custom, depth + 1)?;
                    output.extend(substituted);
                } else {
                    return None;
                }
                index = close + 1;
                continue;
            }
        }
        output.push(token.clone());
        index += 1;
    }
    Some(output)
}

fn tokenize_value(value: &str) -> Vec<Token> {
    let source = preprocess(value);
    Tokenizer::from_preprocessed(source)
        .tokenize()
        .into_iter()
        .filter(|token| !token.is_eof())
        .collect()
}

fn compute_own_color(
    specified: &BTreeMap<String, SpecValue>,
    parent: Option<&ComputedStyle>,
) -> Color {
    let parent_color = parent.map(|style| style.color).unwrap_or(Color::BLACK);
    match specified.get("color") {
        Some(SpecValue::Color(ColorSpec::Color(color))) => *color,
        Some(SpecValue::Color(ColorSpec::CurrentColor)) => parent_color,
        Some(SpecValue::CssWide(crate::properties::CssWide::Initial)) => Color::BLACK,
        Some(SpecValue::CssWide(_)) => parent_color,
        _ => parent_color,
    }
}

fn font_size_from_spec(
    specified: &BTreeMap<String, SpecValue>,
    parent_font_size: f64,
    viewport: ViewportSize,
) -> f64 {
    let Some(value) = specified.get("font-size") else {
        return parent_font_size;
    };
    match value {
        SpecValue::CssWide(crate::properties::CssWide::Initial) => 16.0,
        SpecValue::CssWide(_) => parent_font_size,
        SpecValue::Keyword(keyword) => match keyword.as_str() {
            "xx-small" => 9.0,
            "x-small" => 10.0,
            "small" => 13.0,
            "medium" => 16.0,
            "large" => 18.0,
            "x-large" => 24.0,
            "xx-large" => 32.0,
            "xxx-large" => 48.0,
            "smaller" => parent_font_size / 1.2,
            "larger" => parent_font_size * 1.2,
            _ => parent_font_size,
        },
        SpecValue::Distance(Distance::Length(length)) => {
            length.to_px(parent_font_size, viewport)
        }
        SpecValue::Distance(Distance::Percent(percent)) => {
            parent_font_size * percent / 100.0
        }
        _ => parent_font_size,
    }
}

fn border_color_property(name: &str) -> Option<usize> {
    match name {
        "border-top-color" => Some(0),
        "border-right-color" => Some(1),
        "border-bottom-color" => Some(2),
        "border-left-color" => Some(3),
        _ => None,
    }
}

fn compute_style(
    specified: BTreeMap<String, SpecValue>,
    custom: BTreeMap<String, String>,
    parent: Option<&ComputedStyle>,
    viewport: ViewportSize,
) -> ComputedStyle {
    let parent_color = parent.map(|style| style.color).unwrap_or(Color::BLACK);
    let color = compute_own_color(&specified, parent);
    let parent_font_size = parent.map(|style| style.font_size).unwrap_or(16.0);
    let font_size = font_size_from_spec(&specified, parent_font_size, viewport);
    let initial = initial_values();
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    let mut background_color = Color::TRANSPARENT;
    let mut border_colors = [color; 4];
    let mut outline_color = color;
    let mut resolved_color = color;
    for (name, initial_value) in &initial {
        if name == "font-size" {
            values.insert(name.clone(), format_px(font_size));
            continue;
        }
        let initial_property = || {
            if name == "color" {
                Color::BLACK.to_css_string()
            } else if border_color_property(name).is_some() || name == "outline-color" {
                color.to_css_string()
            } else if name == "font-size" {
                format_px(16.0)
            } else {
                initial_value.clone()
            }
        };
        let parent_value = || parent.and_then(|style| style.values.get(name)).cloned();
        let inherited_value = || parent_value().unwrap_or_else(&initial_property);
        let text = match specified.get(name) {
            None => {
                if is_inherited_property(name) {
                    inherited_value()
                } else {
                    initial_property()
                }
            }
            Some(SpecValue::CssWide(crate::properties::CssWide::Initial)) => initial_property(),
            Some(SpecValue::CssWide(crate::properties::CssWide::Inherit)) => {
                if let Some(index) = border_color_property(name) {
                    border_colors[index] = parent
                        .map(|style| style.border_colors[index])
                        .unwrap_or(color);
                } else if name == "outline-color" {
                    outline_color = parent.map(|style| style.outline_color).unwrap_or(color);
                } else if name == "background-color" {
                    background_color = parent
                        .map(|style| style.background_color)
                        .unwrap_or(Color::TRANSPARENT);
                }
                inherited_value()
            }
            Some(SpecValue::CssWide(
                crate::properties::CssWide::Unset | crate::properties::CssWide::Revert,
            )) => {
                if is_inherited_property(name) {
                    inherited_value()
                } else {
                    initial_property()
                }
            }
            Some(value) => {
                if let SpecValue::Color(spec) = value {
                    let resolved = match spec {
                        ColorSpec::Color(found) => *found,
                        ColorSpec::CurrentColor => {
                            if name == "color" {
                                parent_color
                            } else {
                                color
                            }
                        }
                    };
                    match name.as_str() {
                        "color" => resolved_color = resolved,
                        "background-color" => background_color = resolved,
                        "outline-color" => outline_color = resolved,
                        _ => {
                            if let Some(index) = border_color_property(name) {
                                border_colors[index] = resolved;
                            }
                        }
                    }
                    resolved.to_css_string()
                } else {
                    format_spec_value(value, font_size, viewport)
                        .unwrap_or_else(&initial_property)
                }
            }
        };
        values.insert(name.clone(), text);
    }
    for (name, value) in &specified {
        if values.contains_key(name) {
            continue;
        }
        if let Some(text) = format_spec_value(value, font_size, viewport) {
            values.insert(name.clone(), text);
        }
    }
    values.insert("color".to_owned(), resolved_color.to_css_string());
    values.insert("background-color".to_owned(), background_color.to_css_string());
    let display = values
        .get("display")
        .cloned()
        .unwrap_or_else(|| "inline".to_owned());
    let position = values
        .get("position")
        .cloned()
        .unwrap_or_else(|| "static".to_owned());
    let font_style = values
        .get("font-style")
        .cloned()
        .unwrap_or_else(|| "normal".to_owned());
    let font_weight = values
        .get("font-weight")
        .cloned()
        .unwrap_or_else(|| "normal".to_owned());
    let font_family = values
        .get("font-family")
        .cloned()
        .unwrap_or_else(|| "serif".to_owned());
    ComputedStyle {
        values,
        custom_properties: custom,
        color: resolved_color,
        background_color,
        border_colors,
        outline_color,
        display,
        position,
        font_size,
        font_style,
        font_weight,
        font_family,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apricus_dom::Document;

    fn document_with_style(css: &str) -> (Document, NodeId, NodeId) {
        let mut document = Document::new();
        let root = document.root();
        let html = document.create_html_element("html");
        let head = document.create_html_element("head");
        let style = document.create_html_element("style");
        let body = document.create_html_element("body");
        let target = document.create_html_element("div");
        document.append_child(root, html);
        document.append_child(html, head);
        document.append_child(head, style);
        document.append_text(style, css);
        document.append_child(html, body);
        document.append_child(body, target);
        (document, target, html)
    }

    #[test]
    fn cascade_honors_origin_importance_specificity_and_order() {
        let css = "div { color: blue; } .a { color: green; } div.a { color: red; } #x { color: purple; } div { color: orange !important; }";
        let (mut document, target, _) = document_with_style(css);
        document.set_attribute(target, "class", "a");
        document.set_attribute(target, "id", "x");
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(255, 165, 0)");
    }

    #[test]
    fn inheritance_and_parallel_resolution_work() {
        let (mut document, target, _) = document_with_style("body { color: red; font-size: 20px; } div { font-size: 2em; }");
        let body = document.parent(target).unwrap();
        document.set_attribute(body, "id", "b");
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(255, 0, 0)");
        assert_eq!(map.property(target, "font-size"), "40px");
    }

    #[test]
    fn inline_styles_and_media_queries_apply() {
        let css = "@media print { div { color: blue; } } @media screen { div { color: green; } }";
        let (mut document, target, _) = document_with_style(css);
        document.set_attribute(target, "style", "color: red; width: 10px; width: 20px");
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(255, 0, 0)");
        assert_eq!(map.property(target, "width"), "20px");
    }

    #[test]
    fn quirks_mode_allows_hashless_colors_and_unitless_lengths() {
        let (mut document, target, _) = document_with_style("div { color: 123; width: 10; }");
        document.set_quirks_mode(QuirksMode::Quirks);
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(0, 1, 35)");
        assert_eq!(map.property(target, "width"), "10px");
        document.set_quirks_mode(QuirksMode::NoQuirks);
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(0, 0, 0)");
        assert_eq!(map.property(target, "width"), "auto");
    }

    #[test]
    fn custom_properties_substitute_with_var_and_inherit() {
        let (document, target, _) = document_with_style(":root { --main: rgb(1, 2, 3); } div { color: var(--main); background-color: var(--missing, red); }");
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(1, 2, 3)");
        assert_eq!(map.property(target, "background-color"), "rgb(255, 0, 0)");
    }

    #[test]
    fn origin_order_user_sheets_and_inline_importance_follow_cascade() {
        let (mut document, target, _) = document_with_style(
            "div { color: red; } div { color: yellow !important; }",
        );
        let mut resolver = StyleResolver::new();
        resolver.include_user_agent = false;
        resolver
            .user_sheets
            .push(Stylesheet::parse("div { color: green; }"));
        let map = resolver.resolve(&document);
        assert_eq!(map.property(target, "color"), "rgb(255, 255, 0)");

        resolver
            .user_sheets
            .push(Stylesheet::parse("div { color: blue !important; }"));
        let map = resolver.resolve(&document);
        assert_eq!(map.property(target, "color"), "rgb(0, 0, 255)");

        document.set_attribute(target, "style", "color: purple !important");
        let map = resolver.resolve(&document);
        assert_eq!(map.property(target, "color"), "rgb(0, 0, 255)");

        let (mut document, target, _) = document_with_style("div { color: red !important; }");
        document.set_attribute(target, "style", "color: purple !important");
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(128, 0, 128)");
        document.set_attribute(target, "style", "color: purple");
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(255, 0, 0)");
    }

    #[test]
    fn source_order_and_css_wide_keywords_resolve_correctly() {
        let (document, target, _) = document_with_style(
            "body { color: red; width: 100px; border-top-color: rgb(0, 0, 255); } div { color: blue; color: green; color: inherit; border-top-color: inherit; display: initial; width: inherit; border-bottom-color: unset; }",
        );
        let body = document.parent(target).unwrap();
        assert!(document.is_html_element_named(body, "body"));
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(255, 0, 0)");
        assert_eq!(map.property(target, "border-top-color"), "rgb(0, 0, 255)");
        assert_eq!(map.property(target, "border-bottom-color"), "rgb(255, 0, 0)");
        assert_eq!(map.property(target, "display"), "inline");
        assert_eq!(map.property(target, "width"), "100px");
        let style = map.get(target).unwrap();
        assert_eq!(style.border_colors[0], Color::rgb(0, 0, 255));
        assert_eq!(style.border_colors[2], Color::rgb(255, 0, 0));
    }

    #[test]
    fn custom_properties_resolve_chains_overrides_cycles_and_fallbacks() {
        let (document, target, _) = document_with_style(
            ":root { --base: 10px; --color: rgb(1, 2, 3); --chain: var(--color); --overridden: red; } div { --chain: var(--color); --late: var(--target); --target: rgb(4, 5, 6); --broken: var(--missing); --overridden: var(--missing); --fallback: var(--absent, 5px); --reset: initial; width: var(--base); height: var(--fallback); color: var(--late); background-color: var(--broken, blue); border-top-color: var(--overridden, rgb(0, 128, 0)); }",
        );
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "width"), "10px");
        assert_eq!(map.property(target, "height"), "5px");
        assert_eq!(map.property(target, "color"), "rgb(4, 5, 6)");
        assert_eq!(map.property(target, "background-color"), "rgb(0, 0, 255)");
        assert_eq!(map.property(target, "border-top-color"), "rgb(0, 128, 0)");
        assert_eq!(map.property(target, "--chain"), "rgb(1, 2, 3)");
        assert_eq!(map.property(target, "--late"), "rgb(4, 5, 6)");
        assert_eq!(map.property(target, "--broken"), "");
        assert_eq!(map.property(target, "--overridden"), "");
    }

    #[test]
    fn media_queries_use_resolver_context() {
        let (document, target, _) = document_with_style(
            "@media (min-width: 800px) { div { color: red; } } @media (max-width: 500px) { div { color: blue; } } @media print { div { color: green; } }",
        );
        let mut resolver = StyleResolver::new();
        resolver.media.width = 600.0;
        let map = resolver.resolve(&document);
        assert_eq!(map.property(target, "color"), "rgb(0, 0, 0)");
        resolver.media.width = 400.0;
        let map = resolver.resolve(&document);
        assert_eq!(map.property(target, "color"), "rgb(0, 0, 255)");
        resolver.media.width = 1024.0;
        resolver.media.media_type = "print".to_owned();
        let map = resolver.resolve(&document);
        assert_eq!(map.property(target, "color"), "rgb(0, 128, 0)");
    }

    #[test]
    fn supports_vendor_prefixes_and_legacy_properties_work() {
        let css = "@supports (display: flex) { div { color: green; } } @supports not (made-up-prop: 1) { div { background-color: red; } } @supports (made-up-prop: 1) { div { color: blue; } } div { -webkit-opacity: 0.5; -webkit-border-radius: 4px 8px; display: -webkit-box; word-wrap: break-word; text-decoration: underline; list-style: square; }";
        let (document, target, _) = document_with_style(css);
        let map = compute_document_styles(&document);
        assert_eq!(map.property(target, "color"), "rgb(0, 128, 0)");
        assert_eq!(map.property(target, "background-color"), "rgb(255, 0, 0)");
        assert_eq!(map.property(target, "opacity"), "0.5");
        assert_eq!(map.property(target, "border-top-left-radius"), "4px");
        assert_eq!(map.property(target, "border-top-right-radius"), "8px");
        assert_eq!(map.property(target, "display"), "-webkit-box");
        assert_eq!(map.property(target, "overflow-wrap"), "break-word");
        assert_eq!(map.property(target, "text-decoration"), "underline");
        assert_eq!(map.property(target, "list-style-type"), "square");
    }

    #[test]
    fn import_rules_load_relative_sheets_and_break_cycles() {
        let loader = |url: &str| -> Option<String> {
            match url {
                "https://example.test/css/theme.css" => Some("div { color: rgb(1, 2, 3); }".to_owned()),
                "https://example.test/css/loop.css" => {
                    Some("@import \"loop.css\"; div { width: 9px; }".to_owned())
                }
                _ => None,
            }
        };
        let (document, target, _) = document_with_style("@import \"theme.css\"; @import url(\"loop.css\"); div { color: red; }");
        let mut resolver = StyleResolver::new();
        resolver.base_url = Some("https://example.test/css/main.css".to_owned());
        resolver.stylesheet_loader = Some(Box::new(loader));
        let map = resolver.resolve(&document);
        assert_eq!(map.property(target, "color"), "rgb(255, 0, 0)");
        assert_eq!(map.property(target, "width"), "9px");
    }
}
