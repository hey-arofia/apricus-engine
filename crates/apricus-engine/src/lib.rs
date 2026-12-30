use apricus_core::DisplayList;
use apricus_css::parser::{media_query_matches, MediaContext, Stylesheet};
use apricus_css::style::{ComputedStyleMap, LoadedStylesheet, StyleResolver};
use apricus_css::value::ViewportSize;
use apricus_dom::{Document, Namespace, NodeKind};
use apricus_layout::{FontDatabase, LayoutTree};
mod script;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_RESOURCE_BYTES: usize = 16 * 1024 * 1024;

pub trait ResourceLoader: Send + Sync {
    fn load(&self, url: &str) -> Option<Vec<u8>>;
}

impl<F> ResourceLoader for F
where
    F: Fn(&str) -> Option<Vec<u8>> + Send + Sync,
{
    fn load(&self, url: &str) -> Option<Vec<u8>> {
        self(url)
    }
}

pub struct FileLoader;

impl ResourceLoader for FileLoader {
    fn load(&self, url: &str) -> Option<Vec<u8>> {
        let path = url_to_path(url)?;
        let metadata = std::fs::metadata(&path).ok()?;
        if metadata.len() > MAX_RESOURCE_BYTES as u64 {
            return None;
        }
        std::fs::read(path).ok()
    }
}

#[derive(Default)]
pub struct MemoryLoader {
    resources: HashMap<String, Vec<u8>>,
}

impl MemoryLoader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(mut self, url: &str, data: impl Into<Vec<u8>>) -> Self {
        self.resources.insert(url.to_owned(), data.into());
        self
    }
}

impl ResourceLoader for MemoryLoader {
    fn load(&self, url: &str) -> Option<Vec<u8>> {
        self.resources.get(url).cloned()
    }
}

pub struct RenderOptions<'a> {
    pub viewport: ViewportSize,
    pub base_url: Option<&'a str>,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub loader: Arc<dyn ResourceLoader>,
    pub fonts: Option<&'a FontDatabase>,
}

pub struct LoadedPage {
    pub document: Document,
    pub styles: ComputedStyleMap,
    pub tree: LayoutTree,
    pub display_list: DisplayList,
    pub console: Vec<String>,
    pub script_errors: Vec<String>,
}

pub fn load_page(html: &str, options: &RenderOptions<'_>) -> LoadedPage {
    let document = apricus_html::parse_document(html, false);
    let (document, script_outcome) = script::execute_scripts(
        document,
        options.base_url,
        Arc::clone(&options.loader),
        options.viewport,
    );
    let mut resolver = StyleResolver::new();
    resolver.viewport = options.viewport;
    resolver.media.width = options.viewport.width;
    resolver.media.height = options.viewport.height;
    resolver.collect_document_styles = false;
    resolver.base_url = options.base_url.map(str::to_owned);
    resolver.document_sheets = load_stylesheets(
        &document,
        options.base_url,
        options.loader.as_ref(),
        &resolver.media,
    );
    let loader = Arc::clone(&options.loader);
    resolver.stylesheet_loader = Some(Box::new(move |url: &str| {
        fetch_text(loader.as_ref(), url)
    }));
    let styles = resolver.resolve(&document);
    let fonts: &FontDatabase = match options.fonts {
        Some(fonts) => fonts,
        None => apricus_layout::system_fonts(),
    };
    let tree = apricus_layout::compute_layout_with_fonts(
        &document,
        &styles,
        options.viewport,
        fonts,
    );
    let display_list =
        apricus_layout::paint_tree_with_scroll(&tree, fonts, options.scroll_x, options.scroll_y);
    LoadedPage {
        document,
        styles,
        tree,
        display_list,
        console: script_outcome.console,
        script_errors: script_outcome.errors,
    }
}

pub fn render_page(html: &str, options: &RenderOptions<'_>) -> DisplayList {
    load_page(html, options).display_list
}

pub fn document_title(document: &Document) -> Option<String> {
    for node in document.descendants_inclusive(document.root()) {
        let is_title = document
            .element(node)
            .is_some_and(|element| {
                element.namespace == Namespace::Html
                    && document.resolve(element.name).eq_ignore_ascii_case("title")
            });
        if !is_title {
            continue;
        }
        let mut title = String::new();
        for child in document.descendants(node) {
            if let Some(NodeKind::Text(text)) = document.kind(child) {
                title.push_str(text);
            }
        }
        let title = title.trim().to_owned();
        if !title.is_empty() {
            return Some(title);
        }
    }
    None
}

pub fn load_stylesheets(
    document: &Document,
    base_url: Option<&str>,
    loader: &dyn ResourceLoader,
    media: &MediaContext,
) -> Vec<LoadedStylesheet> {
    let mut sheets = Vec::new();
    for node in document.descendants_inclusive(document.root()) {
        let Some(element) = document.element(node) else {
            continue;
        };
        if element.namespace != Namespace::Html {
            continue;
        }
        let name = document.resolve(element.name);
        if name.eq_ignore_ascii_case("link") {
            if !is_stylesheet_link(document, node) {
                continue;
            }
            let Some(href) = document.attribute(node, "href") else {
                continue;
            };
            if href.trim().is_empty() {
                continue;
            }
            let url = resolve_url(base_url, href);
            let Some(css) = fetch_text(loader, &url) else {
                continue;
            };
            sheets.push(LoadedStylesheet {
                sheet: Stylesheet::parse(&css),
                base_url: Some(url),
            });
        } else if name.eq_ignore_ascii_case("style") {
            if let Some(media_attr) = document.attribute(node, "media") {
                if !media_query_matches(media_attr, media) {
                    continue;
                }
            }
            if let Some(kind) = document.attribute(node, "type") {
                if !kind.trim().is_empty() && !kind.trim().eq_ignore_ascii_case("text/css") {
                    continue;
                }
            }
            let mut css = String::new();
            for child in document.descendants(node) {
                if let Some(NodeKind::Text(text)) = document.kind(child) {
                    css.push_str(text);
                }
            }
            sheets.push(LoadedStylesheet {
                sheet: Stylesheet::parse(&css),
                base_url: base_url.map(str::to_owned),
            });
        }
    }
    sheets
}

fn is_stylesheet_link(document: &Document, node: apricus_dom::NodeId) -> bool {
    let rel = document.attribute(node, "rel").unwrap_or("");
    if !rel
        .split_ascii_whitespace()
        .any(|part| part.eq_ignore_ascii_case("stylesheet"))
    {
        return false;
    }
    if document.attribute(node, "disabled").is_some() {
        return false;
    }
    if let Some(kind) = document.attribute(node, "type") {
        let trimmed = kind.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("text/css") {
            return false;
        }
    }
    true
}

pub fn fetch_text(loader: &dyn ResourceLoader, url: &str) -> Option<String> {
    let bytes = if url.trim_start().starts_with("data:") {
        decode_data_url(url)?
    } else {
        loader.load(url)?
    };
    if bytes.len() > MAX_RESOURCE_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    Some(text)
}

pub fn resolve_url(base: Option<&str>, reference: &str) -> String {
    let reference = reference.trim();
    if reference.is_empty() {
        return base.unwrap_or("").to_owned();
    }
    let lower = reference.to_ascii_lowercase();
    if lower.starts_with("data:") || lower.starts_with("javascript:") {
        return reference.to_owned();
    }
    let Some(base) = base.filter(|value| !value.trim().is_empty()) else {
        return reference.to_owned();
    };
    if has_url_scheme(base) {
        if let Ok(base_url) = url::Url::parse(base) {
            if let Ok(joined) = base_url.join(reference) {
                return joined.to_string();
            }
        }
        return reference.to_owned();
    }
    let base_path = Path::new(base);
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

fn has_url_scheme(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
    {
        return false;
    }
    if value.starts_with("//") {
        return false;
    }
    if let Some(colon) = value.find(':') {
        let scheme = &value[..colon];
        if !scheme.is_empty()
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        {
            return colon + 1 < value.len();
        }
    }
    false
}

fn url_to_path(url: &str) -> Option<PathBuf> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("data:") {
        return None;
    }
    if let Some(scheme_end) = trimmed.find("://") {
        let scheme = &trimmed[..scheme_end];
        if !scheme.eq_ignore_ascii_case("file") {
            return None;
        }
        return url::Url::parse(trimmed).ok()?.to_file_path().ok();
    }
    if let Some(rest) = trimmed.strip_prefix("file:") {
        return url::Url::parse("file://").ok()?.join(rest).ok()?.to_file_path().ok();
    }
    Some(PathBuf::from(trimmed))
}

pub fn decode_data_url(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let is_base64 = meta
        .split(';')
        .any(|part| part.trim().eq_ignore_ascii_case("base64"));
    let decoded_percent = percent_decode(data);
    if is_base64 {
        let cleaned: Vec<u8> = decoded_percent
            .into_iter()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        base64_decode(&cleaned)
    } else {
        Some(decoded_percent)
    }
}

fn percent_decode(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_value(bytes[index + 1]), hex_value(bytes[index + 2])) {
                output.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    output
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(input.len() / 4 * 3);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for &byte in input {
        if byte == b'=' {
            break;
        }
        let Some(value) = base64_value(byte) else {
            return None;
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use apricus_core::{Color, DisplayCommand};

    fn viewport() -> ViewportSize {
        ViewportSize {
            width: 400.0,
            height: 300.0,
        }
    }

    #[test]
    fn loads_linked_and_imported_stylesheets_relative_to_base_url() {
        let loader = MemoryLoader::new()
            .insert(
                "https://site.test/css/site.css",
                "@import \"theme.css\"; div { border: 2px solid rgb(20, 30, 40); }",
            )
            .insert(
                "https://site.test/css/theme.css",
                "div { background-color: rgb(200, 10, 20); }",
            );
        let html = "<!doctype html><html><head><link rel=\"stylesheet\" href=\"css/site.css\"></head><body style=\"margin: 0\"><div style=\"width: 40px; height: 30px\"></div></body></html>";
        let display_list = render_page(
            html,
            &RenderOptions {
                viewport: viewport(),
                base_url: Some("https://site.test/index.html"),
                scroll_x: 0.0,
                scroll_y: 0.0,
                loader: Arc::new(loader),
                fonts: None,
            },
        );
        let background = display_list
            .iter()
            .find_map(|command| match command {
                DisplayCommand::FillRect(fill) if fill.color == Color::rgb(200, 10, 20) => {
                    Some(fill.rect)
                }
                _ => None,
            })
            .expect("imported theme background");
        assert_eq!(background.width, 44.0);
        assert_eq!(background.height, 34.0);
        let border = display_list
            .iter()
            .find_map(|command| match command {
                DisplayCommand::FillRect(fill) if fill.color == Color::rgb(20, 30, 40) => {
                    Some(fill.rect)
                }
                _ => None,
            })
            .expect("linked stylesheet border");
        assert_eq!(border.height, 2.0);
    }

    #[test]
    fn loads_data_url_and_ignores_broken_links_and_loops() {
        let loader = MemoryLoader::new()
            .insert("https://site.test/loop.css", "@import \"loop.css\"; p { width: 9px; }");
        let html = "<!doctype html><html><head><link rel=\"stylesheet\" href=\"missing.css\"><link rel=\"stylesheet\" href=\"data:text/css,div%20%7B%20background-color%3A%20rgb(1%2C%202%2C%203)%3B%20%7D\"><link rel=\"stylesheet\" href=\"loop.css\"><title> Example </title></head><body style=\"margin: 0\"><div style=\"width: 10px; height: 10px\"></div><p>x</p></body></html>";
        let page = load_page(
            html,
            &RenderOptions {
                viewport: viewport(),
                base_url: Some("https://site.test/"),
                scroll_x: 0.0,
                scroll_y: 0.0,
                loader: Arc::new(loader),
                fonts: None,
            },
        );
        assert_eq!(document_title(&page.document).as_deref(), Some("Example"));
        assert_eq!(page.styles.property(
            page.document
                .descendants_inclusive(page.document.root())
                .find(|node| page.document.local_name(*node) == Some("div"))
                .unwrap(),
            "background-color",
        ), "rgb(1, 2, 3)");
        assert!(page
            .display_list
            .iter()
            .any(|command| matches!(command, DisplayCommand::FillRect(fill) if fill.color == Color::rgb(1, 2, 3))));
    }

    #[test]
    fn executes_inline_and_external_scripts_before_style_and_layout() {
        let loader = MemoryLoader::new().insert(
            "https://site.test/app.js",
            "document.getElementById('status').textContent = 'from external';\n            document.getElementById('status').style.color = 'rgb(255, 0, 0)';\n            document.getElementById('status').dataset = null;",
        );
        let html = "<!doctype html><html><head><script>window.addEventListener('DOMContentLoaded', function () { console.log('ready', 1 + 1); });</script></head><body><div id=\"status\" class=\"one two\">loading</div><script src=\"/app.js\"></script><script>var added = document.createElement('p'); added.id = 'added'; added.innerHTML = '<b>bold</b>'; document.body.appendChild(added); setTimeout(function () { document.getElementById('status').setAttribute('data-done', 'yes'); }, 0);</script></body></html>";
        let page = load_page(
            html,
            &RenderOptions {
                viewport: viewport(),
                base_url: Some("https://site.test/index.html"),
                scroll_x: 0.0,
                scroll_y: 0.0,
                loader: Arc::new(loader),
                fonts: None,
            },
        );
        assert!(page.script_errors.is_empty(), "{:?}", page.script_errors);
        assert!(page.console.iter().any(|line| line == "ready 2"));
        let status = page
            .document
            .descendants_inclusive(page.document.root())
            .find(|node| page.document.attribute(*node, "id") == Some("status"))
            .expect("status element");
        assert_eq!(
            page.document.attribute(status, "data-done"),
            Some("yes")
        );
        let text: String = page
            .document
            .descendants(status)
            .filter_map(|node| match page.document.kind(node) {
                Some(apricus_dom::NodeKind::Text(text)) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "from external");
        assert_eq!(page.styles.property(status, "color"), "rgb(255, 0, 0)");
        let added = page
            .document
            .descendants_inclusive(page.document.root())
            .find(|node| page.document.attribute(*node, "id") == Some("added"))
            .expect("created paragraph");
        assert!(page
            .document
            .descendants(added)
            .any(|node| page.document.local_name(node) == Some("b")));
    }

    #[test]
    fn scripts_read_layout_metrics_after_synchronous_flush() {
        let html = "<!doctype html><html><body style=\"margin: 0\"><div id=\"box\" style=\"width: 120px; height: 40px; padding: 10px; border: 5px solid black\"></div><script>var box = document.getElementById('box'); console.log('offset', box.offsetWidth, box.offsetHeight); var computed = getComputedStyle(box); console.log('computed', computed.width, computed.paddingLeft); var rect = box.getBoundingClientRect(); console.log('rect', Math.round(rect.width), Math.round(rect.height)); box.style.width = '200px'; console.log('after', box.offsetWidth, getComputedStyle(box).width); box.setAttribute('style', 'display: none'); console.log('hidden', box.offsetWidth);</script></body></html>";
        let page = load_page(
            html,
            &RenderOptions {
                viewport: viewport(),
                base_url: None,
                scroll_x: 0.0,
                scroll_y: 0.0,
                loader: Arc::new(MemoryLoader::new()),
                fonts: None,
            },
        );
        assert!(page.script_errors.is_empty(), "{:?}", page.script_errors);
        assert!(page.console.iter().any(|line| line == "offset 150 70"), "{:?}", page.console);
        assert!(page.console.iter().any(|line| line == "rect 150 70"), "{:?}", page.console);
        assert!(
            page.console.iter().any(|line| line.starts_with("computed 120px 10px")),
            "{:?}",
            page.console
        );
        assert!(page.console.iter().any(|line| line == "after 230 200px"), "{:?}", page.console);
        assert!(page.console.iter().any(|line| line == "hidden 0"), "{:?}", page.console);
    }

    #[test]
    fn reports_script_errors_and_keeps_running() {
        let html = "<body><script>throw new Error('boom');</script><script>document.body.id = 'ok';</script></body>";
        let page = load_page(
            html,
            &RenderOptions {
                viewport: viewport(),
                base_url: None,
                scroll_x: 0.0,
                scroll_y: 0.0,
                loader: Arc::new(MemoryLoader::new()),
                fonts: None,
            },
        );
        assert_eq!(page.script_errors.len(), 1);
        assert!(page.script_errors[0].contains("boom"));
        let body = page
            .document
            .descendants_inclusive(page.document.root())
            .find(|node| page.document.local_name(*node) == Some("body"))
            .expect("body element");
        assert_eq!(page.document.attribute(body, "id"), Some("ok"));
    }

    #[test]
    fn resolves_relative_paths_and_data_urls() {
        assert_eq!(
            resolve_url(Some("https://site.test/a/b.html"), "../c.css"),
            "https://site.test/c.css"
        );
        assert_eq!(
            resolve_url(Some("/tmp/site/index.html"), "css/site.css"),
            "/tmp/site/css/site.css"
        );
        assert_eq!(
            decode_data_url("data:text/css;base64,YXtjb2xvcjpyZWR9").unwrap(),
            b"a{color:red}"
        );
        assert_eq!(
            String::from_utf8(decode_data_url("data:,a%20b").unwrap()).unwrap(),
            "a b"
        );
    }
}

