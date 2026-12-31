use apricus_core::{DisplayList, ImageMap, ImageResource};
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationRequest {
    pub url: String,
    pub body: Option<String>,
}

pub trait ResourceLoader: Send + Sync {
    fn load(&self, url: &str) -> Option<Vec<u8>>;

    fn submit(&self, url: &str, _body: Option<&str>) -> Option<Vec<u8>> {
        self.load(url)
    }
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

pub struct NetworkLoader;

impl ResourceLoader for NetworkLoader {
    fn load(&self, url: &str) -> Option<Vec<u8>> {
        self.submit(url, None)
    }

    fn submit(&self, url: &str, body: Option<&str>) -> Option<Vec<u8>> {
        let trimmed = url.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let config = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(20)))
                .max_redirects(10)
                .build();
            let agent = ureq::Agent::new_with_config(config);
            let mut response = match body {
                Some(body) => agent
                    .post(trimmed)
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .send(body)
                    .ok()?,
                None => agent.get(trimmed).call().ok()?,
            };
            return response
                .body_mut()
                .with_config()
                .limit(MAX_RESOURCE_BYTES as u64)
                .read_to_vec()
                .ok();
        }
        FileLoader.load(trimmed)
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

pub struct Page {
    runtime: script::ScriptRuntime,
    viewport: ViewportSize,
    scroll_x: f64,
    scroll_y: f64,
    loader: Arc<dyn ResourceLoader>,
    base_url: Option<String>,
}

impl Page {
    pub fn load(html: &str, options: &RenderOptions<'_>) -> Self {
        let document = apricus_html::parse_document(html, false);
        let mut runtime = script::ScriptRuntime::new(
            document,
            options.base_url,
            Arc::clone(&options.loader),
            options.viewport,
        );
        runtime.run_document_scripts();
        Self {
            runtime,
            viewport: options.viewport,
            scroll_x: options.scroll_x,
            scroll_y: options.scroll_y,
            loader: Arc::clone(&options.loader),
            base_url: options.base_url.map(str::to_owned),
        }
    }

    pub fn navigate(&mut self, url: &str, body: Option<&str>) -> bool {
        let url = resolve_url(self.base_url.as_deref(), url);
        let Some(bytes) = self.loader.submit(&url, body) else {
            return false;
        };
        if bytes.len() > MAX_RESOURCE_BYTES {
            return false;
        }
        let html = String::from_utf8_lossy(&bytes);
        let html = html.strip_prefix('\u{feff}').unwrap_or(&html);
        let document = apricus_html::parse_document(html, false);
        let mut runtime = script::ScriptRuntime::new(
            document,
            Some(&url),
            Arc::clone(&self.loader),
            self.viewport,
        );
        runtime.run_document_scripts();
        self.runtime = runtime;
        self.base_url = Some(url);
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        true
    }

    pub fn pending_navigation(&self) -> Option<NavigationRequest> {
        self.runtime.pending_navigation()
    }

    pub fn follow_navigation(&mut self) -> bool {
        let Some(request) = self.runtime.take_navigation() else {
            return false;
        };
        self.navigate(&request.url, request.body.as_deref())
    }

    pub fn render(&self) -> DisplayList {
        self.runtime.paint(self.scroll_x, self.scroll_y)
    }

    pub fn resize(&mut self, width: f64, height: f64) {
        if width > 0.0 && height > 0.0 {
            self.viewport = ViewportSize { width, height };
            self.runtime.set_viewport(self.viewport);
        }
    }

    pub fn scroll_by(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            self.scroll_x = (self.scroll_x + dx).max(0.0);
            self.scroll_y = (self.scroll_y + dy).max(0.0);
        }
    }

    pub fn click(&mut self, x: f64, y: f64) -> bool {
        let handled = self
            .runtime
            .dispatch_event_at("click", x + self.scroll_x, y + self.scroll_y);
        self.follow_navigation();
        handled
    }

    pub fn key_press(&mut self, key: &str) -> bool {
        self.runtime.key_press(key)
    }

    pub fn eval(&mut self, code: &str) -> String {
        let result = self.runtime.eval_script(code);
        self.follow_navigation();
        result
    }

    pub fn tick(&mut self) {
        self.runtime.tick();
    }

    pub fn poll(&mut self) -> bool {
        self.runtime.tick();
        self.follow_navigation()
    }

    pub fn title(&self) -> Option<String> {
        self.runtime.title()
    }

    pub fn console(&self) -> Vec<String> {
        self.runtime.console()
    }

    pub fn script_errors(&self) -> Vec<String> {
        self.runtime.script_errors().to_vec()
    }

    pub fn with_document<R>(&self, f: impl FnOnce(&Document) -> R) -> R {
        self.runtime.with_document(f)
    }

    pub fn dump_dom(&self) -> String {
        self.runtime.with_document(apricus_dom::dump_tree)
    }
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
    let images = load_images(
        &document,
        &styles,
        options.base_url,
        options.loader.as_ref(),
    );
    let fonts: &FontDatabase = match options.fonts {
        Some(fonts) => fonts,
        None => apricus_layout::system_fonts(),
    };
    let tree = apricus_layout::compute_layout_with_resources(
        &document,
        &styles,
        options.viewport,
        fonts,
        &images,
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

pub fn fetch_bytes(loader: &dyn ResourceLoader, url: &str) -> Option<Vec<u8>> {
    let bytes = if url.trim_start().starts_with("data:") {
        decode_data_url(url)?
    } else {
        loader.load(url)?
    };
    if bytes.len() > MAX_RESOURCE_BYTES {
        return None;
    }
    Some(bytes)
}

pub fn fetch_text(loader: &dyn ResourceLoader, url: &str) -> Option<String> {
    let bytes = fetch_bytes(loader, url)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    Some(text)
}

pub(crate) fn fetch_text_with_body(
    loader: &dyn ResourceLoader,
    url: &str,
    body: Option<&str>,
) -> Option<String> {
    let bytes = if url.trim_start().starts_with("data:") {
        decode_data_url(url)?
    } else {
        loader.submit(url, body)?
    };
    if bytes.len() > MAX_RESOURCE_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    Some(text)
}

const MAX_IMAGE_DIMENSION: u32 = 16_384;
const MAX_IMAGE_PIXELS: u64 = 40_000_000;

pub fn decode_image(bytes: &[u8]) -> Option<ImageResource> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    if width == 0
        || height == 0
        || width > MAX_IMAGE_DIMENSION
        || height > MAX_IMAGE_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return None;
    }
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = decoded.dimensions();
    Some(ImageResource {
        width,
        height,
        pixels: decoded.into_raw(),
    })
}

fn css_url_value(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let start = lower.find("url(")? + 4;
    let rest = &value[start..];
    let end = rest.find(')')?;
    let inner = rest[..end].trim().trim_matches(['\'', '"']).trim();
    if inner.is_empty() {
        None
    } else {
        Some(inner.to_owned())
    }
}

pub(crate) fn load_images(
    document: &Document,
    styles: &ComputedStyleMap,
    base_url: Option<&str>,
    loader: &dyn ResourceLoader,
) -> ImageMap {
    let mut images = ImageMap::new();
    let mut pending: Vec<String> = Vec::new();
    for node in document.descendants_inclusive(document.root()) {
        if document.element(node).is_none() {
            continue;
        }
        if document
            .local_name(node)
            .is_some_and(|name| name.eq_ignore_ascii_case("img"))
        {
            if let Some(src) = document.attribute(node, "src") {
                let src = src.trim();
                if !src.is_empty() {
                    pending.push(src.to_owned());
                }
            }
        }
        let background = styles.property(node, "background-image");
        if let Some(url) = css_url_value(&background) {
            pending.push(url);
        }
    }
    pending.sort();
    pending.dedup();
    for raw in pending {
        if images.contains_key(&raw) {
            continue;
        }
        let resolved = resolve_url(base_url, &raw);
        let Some(bytes) = fetch_bytes(loader, &resolved) else {
            continue;
        };
        let Some(resource) = decode_image(&bytes) else {
            continue;
        };
        images.insert(raw, resource.clone());
        images.insert(resolved, resource);
    }
    images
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
    fn loads_and_paints_img_and_background_images() {
        let mut cursor = std::io::Cursor::new(Vec::new());
        let picture = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([255, 0, 0, 255]),
        ));
        picture
            .write_to(&mut cursor, image::ImageFormat::Png)
            .expect("encode png");
        assert!(crate::decode_image(cursor.get_ref()).is_some(), "decode png");
        let loader = MemoryLoader::new().insert("https://site.test/pic.png", cursor.into_inner());
        let html = "<!doctype html><html><body style=\"margin: 0\"><img src=\"pic.png\"><div style=\"width: 40px; height: 30px; background-image: url('pic.png')\"></div></body></html>";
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
        let images: Vec<_> = page
            .display_list
            .iter()
            .filter_map(|command| match command {
                DisplayCommand::DrawImage(image) => Some(image),
                _ => None,
            })
            .collect();
        let boxes = page.tree.boxes();
        let tree_info: Vec<String> = boxes
            .iter()
            .map(|item| {
                format!(
                    "{:?} children={} image={} bg={} css_bg={:?} rect={:?}",
                    item.display(),
                    item.children().len(),
                    item.box_node().image.is_some(),
                    item.box_node().background_image.is_some(),
                    item.node()
                        .map(|node| page.styles.property(node, "background-image")),
                    item.geometry().border_box
                )
            })
            .collect();
        assert!(
            images.len() >= 2,
            "expected img and background draws, got {} commands, boxes={:?}, dom={}",
            page.display_list.len(),
            tree_info,
            apricus_dom::dump_tree(&page.document),
        );
        let natural = images
            .iter()
            .find(|image| image.rect.width == 2.0 && image.rect.height == 2.0)
            .expect("natural img draw");
        assert_eq!(natural.pixel_width, 2);
        assert_eq!(natural.pixels, vec![255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255]);
        let background = images
            .iter()
            .find(|image| image.rect.width == 40.0 && image.rect.height == 30.0)
            .expect("background image draw");
        assert_eq!(background.rect.y, 18.0);
    }

    #[test]
    fn lays_out_positioned_forms_and_list_markers() {
        let html = "<!doctype html><html><body style=\"margin: 0\"><div style=\"height: 50px\"></div><div id=\"abs\" style=\"position: absolute; left: 10px; top: 20px; width: 30px; height: 15px; background-color: rgb(1, 2, 3)\"></div><div id=\"rel\" style=\"position: relative; left: 7px; top: 5px; width: 20px; height: 10px; background-color: rgb(4, 5, 6)\"></div><input id=\"inp\" value=\"hello\"><button id=\"btn\">Press</button><ul><li id=\"li\">One</li></ul></body></html>";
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
        let find_rect = |color: Color| {
            page.display_list
                .iter()
                .find_map(|command| match command {
                    DisplayCommand::FillRect(fill) if fill.color == color => Some(fill.rect),
                    _ => None,
                })
                .expect("background rect")
        };
        let absolute = find_rect(Color::rgb(1, 2, 3));
        assert_eq!(absolute.x, 10.0);
        assert_eq!(absolute.y, 20.0);
        assert_eq!(absolute.width, 30.0);
        assert_eq!(absolute.height, 15.0);
        let relative = find_rect(Color::rgb(4, 5, 6));
        assert_eq!(relative.x, 7.0);
        assert_eq!(relative.y, 55.0);
        let find_node = |id: &str| {
            page.document
                .descendants_inclusive(page.document.root())
                .find(|node| page.document.attribute(*node, "id") == Some(id))
                .unwrap_or_else(|| panic!("missing node {id}"))
        };
        let input = page.tree.find(find_node("inp")).expect("input box");
        assert!((input.geometry().border_box.width - 159.0).abs() < 0.01);
        assert!((input.geometry().border_box.height - 20.0).abs() < 0.01);
        let item = page.tree.find(find_node("li")).expect("list item box");
        assert_eq!(item.box_node().list_marker.as_deref(), Some("disc"));
        let button = page.tree.find(find_node("btn")).expect("button box");
        assert!(button.geometry().border_box.width > 20.0);
        assert!(button.geometry().border_box.height >= 18.0);
    }

    #[test]
    fn live_page_dispatches_clicks_evaluates_scripts_and_resizes() {
        let html = "<!doctype html><html><head></head><body style=\"margin: 0\"><button id=\"b\" style=\"width: 100px; height: 40px\">Go</button><div id=\"out\"></div><script>document.getElementById('b').addEventListener('click', function () { document.getElementById('out').textContent = 'clicked'; document.title = 'Done'; console.log('clicked'); });</script></body></html>";
        let options = RenderOptions {
            viewport: viewport(),
            base_url: None,
            scroll_x: 0.0,
            scroll_y: 0.0,
            loader: Arc::new(MemoryLoader::new()),
            fonts: None,
        };
        let mut page = Page::load(html, &options);
        assert!(page.click(50.0, 20.0));
        assert_eq!(page.title().as_deref(), Some("Done"));
        assert_eq!(page.console(), vec!["clicked".to_owned()]);
        assert!(page.script_errors().is_empty());
        let output = page.with_document(|document| {
            let node = document
                .descendants_inclusive(document.root())
                .find(|node| document.attribute(*node, "id") == Some("out"))
                .unwrap();
            document
                .descendants(node)
                .filter_map(|child| match document.kind(child) {
                    Some(NodeKind::Text(text)) => Some(text.clone()),
                    _ => None,
                })
                .collect::<String>()
        });
        assert_eq!(output, "clicked");
        assert_eq!(page.eval("document.getElementById('out').textContent"), "clicked");
        assert_eq!(page.eval("2 + 3"), "5");
        page.resize(320.0, 240.0);
        assert!(!page.render().is_empty());
        assert!(page.dump_dom().contains("clicked"));
    }

    #[test]
    fn lays_out_flex_row_and_column() {
        let html = "<!doctype html><html><body style=\"margin: 0\"><div id=\"row\" style=\"display: flex; gap: 10px; align-items: center; justify-content: center; width: 300px; height: 60px\"><div id=\"a\" style=\"width: 50px; height: 20px; background-color: rgb(10, 20, 30)\"></div><div id=\"b\" style=\"width: 70px; height: 40px; background-color: rgb(40, 50, 60)\"></div></div><div id=\"col\" style=\"display: flex; flex-direction: column; row-gap: 5px; width: 100px\"><div id=\"c\" style=\"height: 10px; background-color: rgb(70, 80, 90)\"></div><div id=\"d\" style=\"height: 15px; background-color: rgb(90, 80, 70)\"></div></div></body></html>";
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
        let find_node = |id: &str| {
            page.document
                .descendants_inclusive(page.document.root())
                .find(|node| page.document.attribute(*node, "id") == Some(id))
                .unwrap_or_else(|| panic!("missing node {id}"))
        };
        let a = page.tree.find(find_node("a")).unwrap().box_node();
        let b = page.tree.find(find_node("b")).unwrap().box_node();
        assert_eq!(a.geometry.border_box.x, 85.0);
        assert_eq!(a.geometry.border_box.y, 20.0);
        assert_eq!(b.geometry.border_box.x, 145.0);
        assert_eq!(b.geometry.border_box.y, 10.0);
        let c = page.tree.find(find_node("c")).unwrap().box_node();
        let d = page.tree.find(find_node("d")).unwrap().box_node();
        assert_eq!(c.geometry.border_box.y, 60.0);
        assert_eq!(c.geometry.border_box.width, 100.0);
        assert_eq!(d.geometry.border_box.y, 75.0);
        assert_eq!(d.geometry.border_box.width, 100.0);
    }

    #[test]
    fn browser_apis_cover_class_list_selectors_storage_cookies_and_keys() {
        let html = r#"<!doctype html><html><body>
            <button id="b" class="one two">Go</button>
            <div id="list" class="outer"><span class="item">A</span><div id="inner"><span id="deep">D</span></div></div>
            <script>
                var b = document.getElementById('b');
                b.classList.add('three');
                b.classList.remove('one');
                console.log('toggle', b.classList.toggle('x'), b.classList.contains('x'), b.className);
                var list = document.getElementById('list');
                console.log('selectors', list.matches('.outer'), list.querySelector('.item').closest('.outer') === list, list.contains(document.getElementById('deep')), list.getElementsByClassName('item').length);
                localStorage.setItem('key', 'value');
                sessionStorage.setItem('s', '1');
                console.log('storage', localStorage.getItem('key'), localStorage.length, sessionStorage.getItem('s'), localStorage.getItem('none'));
                document.cookie = 'a=1; path=/';
                document.cookie = 'b=2';
                console.log('cookie', document.cookie);
                console.log('viewport', innerWidth, innerHeight, window.devicePixelRatio);
            </script>
        </body></html>"#;
        let mut page = Page::load(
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
        page.eval("document.body.addEventListener('keydown', function(e) { console.log('key ' + e.key); });");
        page.key_press("Enter");
        let errors = page.script_errors();
        assert!(errors.is_empty(), "{errors:?}");
        let console = page.console();
        assert!(console.iter().any(|line| line == "toggle true true two three x"), "{console:?}");
        assert!(console.iter().any(|line| line == "selectors true true true 1"), "{console:?}");
        assert!(console.iter().any(|line| line == "storage value 1 1 null"), "{console:?}");
        assert!(console.iter().any(|line| line == "cookie a=1; b=2"), "{console:?}");
        assert!(console.iter().any(|line| line.starts_with("viewport 400 300")), "{console:?}");
        assert!(console.iter().any(|line| line == "key Enter"), "{console:?}");
    }

    fn page_options_with(loader: Arc<dyn ResourceLoader>) -> RenderOptions<'static> {
        RenderOptions {
            viewport: viewport(),
            base_url: Some("https://site.test/index.html"),
            scroll_x: 0.0,
            scroll_y: 0.0,
            loader,
            fonts: None,
        }
    }

    #[test]
    fn events_bubble_and_inline_handlers_prevent_default() {
        let html = r#"<!doctype html><html><body style="margin:0">
          <div id="outer" style="width:200px;height:100px"><button id="inner" style="width:100px;height:40px">Go</button></div>
          <a id="link" href="/next.html" onclick="console.log('inline ' + event.type); event.preventDefault();">Next</a>
          <script>
            document.getElementById('inner').addEventListener('click', function(e){ console.log('inner ' + e.target.id + ' ' + e.currentTarget.id + ' ' + e.bubbles); });
            document.getElementById('outer').addEventListener('click', function(e){ console.log('outer ' + e.currentTarget.id); });
          </script>
        </body></html>"#;
        let options = page_options_with(Arc::new(MemoryLoader::new()));
        let mut page = Page::load(html, &options);
        assert!(page.script_errors().is_empty(), "{:?}", page.script_errors());
        assert!(page.click(10.0, 10.0));
        let console = page.console();
        assert!(
            console.iter().any(|line| line == "inner inner inner true"),
            "{console:?}"
        );
        assert!(
            console.iter().any(|line| line == "outer outer"),
            "{console:?}"
        );
        page.eval("document.getElementById('link').click()");
        assert!(
            page.console().iter().any(|line| line == "inline click"),
            "{:?}",
            page.console()
        );
        assert!(page.pending_navigation().is_none());
    }

    #[test]
    fn fetch_and_xhr_read_resources() {
        let loader = MemoryLoader::new().insert("https://site.test/data.json", r#"{"value":42}"#);
        let html = r#"<!doctype html><html><body><script>
          fetch('/data.json').then(function(r){ console.log('status ' + r.ok + ' ' + r.status + ' ' + r.url); return r.json(); }).then(function(d){ console.log('value ' + d.value); });
          var xhr = new XMLHttpRequest(); xhr.open('GET', '/data.json'); xhr.send(); console.log('xhr ' + xhr.status + ' ' + xhr.responseText);
          fetch('/missing.json').then(function(r){ console.log('missing ' + r.ok + ' ' + r.status); });
        </script></body></html>"#;
        let mut page = Page::load(html, &page_options_with(Arc::new(loader)));
        assert!(page.script_errors().is_empty(), "{:?}", page.script_errors());
        let console = page.console();
        assert!(
            console
                .iter()
                .any(|line| line == "status true 200 https://site.test/data.json"),
            "{console:?}"
        );
        assert!(console.iter().any(|line| line == "value 42"), "{console:?}");
        assert!(
            console
                .iter()
                .any(|line| line == "xhr 200 {\"value\":42}"),
            "{console:?}"
        );
        assert!(
            console.iter().any(|line| line == "missing false 0"),
            "{console:?}"
        );
    }

    #[test]
    fn links_and_forms_navigate_pages() {
        let loader: Arc<dyn ResourceLoader> = Arc::new(
            MemoryLoader::new()
                .insert(
                    "https://site.test/next.html",
                    "<!doctype html><title>Next Page</title><body><p>hello next</p></body>",
                )
                .insert(
                    "https://site.test/search?q=hello+world&lang=en",
                    "<!doctype html><title>Results</title><body>results page</body>",
                )
                .insert(
                    "https://site.test/post",
                    "<!doctype html><title>Posted</title><body>posted page</body>",
                ),
        );
        let html = r#"<!doctype html><html><body style="margin:0">
          <a id="go" href="/next.html" style="display:block;width:100px;height:20px">Next</a>
          <form action="/search" method="get"><input name="q" value="hello world"><select name="lang"><option value="en">EN</option><option value="fr">FR</option></select><button id="submit" type="submit">Search</button></form>
          <form action="/post" method="post"><input name="a" value="1"><input type="submit" id="ps"></form>
        </body></html>"#;
        let options = page_options_with(Arc::clone(&loader));
        let mut page = Page::load(html, &options);
        page.eval("document.getElementById('go').click()");
        assert_eq!(page.title().as_deref(), Some("Next Page"));
        assert!(page.dump_dom().contains("hello next"));
        let mut page = Page::load(html, &options);
        page.eval("document.getElementById('submit').click()");

        assert_eq!(page.title().as_deref(), Some("Results"));
        let mut page = Page::load(html, &options);
        page.eval("document.getElementById('ps').click()");
        assert_eq!(page.title().as_deref(), Some("Posted"));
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

