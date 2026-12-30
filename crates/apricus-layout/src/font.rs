use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontStyle {
    Normal,
    Italic,
    Oblique,
}

impl FontStyle {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "italic" => Self::Italic,
            "oblique" => Self::Oblique,
            _ => Self::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    pub ascent: f64,
    pub descent: f64,
    pub leading: f64,
}

impl FontMetrics {
    pub fn line_height(&self) -> f64 {
        self.ascent + self.descent + self.leading
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapedGlyph {
    pub glyph_id: u32,
    pub cluster: u32,
    pub advance: f64,
    pub x: f64,
    pub y: f64,
    pub x_offset: f64,
    pub y_offset: f64,
    pub face: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    pub width: f64,
    pub metrics: FontMetrics,
    pub face: usize,
}

#[derive(Clone, Debug)]
pub struct FontRequest<'a> {
    pub family: &'a str,
    pub weight: u16,
    pub style: FontStyle,
    pub font_size: f64,
    pub letter_spacing: f64,
    pub word_spacing: f64,
}

enum FontSource {
    Bytes(Arc<Vec<u8>>),
    File {
        path: PathBuf,
        cache: OnceLock<Option<Arc<Vec<u8>>>>,
    },
}

impl FontSource {
    fn data(&self) -> Option<Arc<Vec<u8>>> {
        match self {
            Self::Bytes(data) => Some(data.clone()),
            Self::File { path, cache } => cache
                .get_or_init(|| std::fs::read(path).ok().map(Arc::new))
                .clone(),
        }
    }
}

pub struct FontFace {
    source: FontSource,
    index: u32,
    pub family: String,
    pub weight: u16,
    pub style: FontStyle,
    units_per_em: f64,
    ascender: f64,
    descender: f64,
    line_gap: f64,
}

impl FontFace {
    fn from_bytes(
        data: Arc<Vec<u8>>,
        index: u32,
        family: Option<String>,
        weight: Option<u16>,
        style: Option<FontStyle>,
    ) -> Option<Self> {
        let parsed = ttf_parser::Face::parse(&data, index).ok()?;
        let family = family.unwrap_or_else(|| face_family(&parsed));
        let weight = weight.unwrap_or_else(|| u16::from(parsed.weight().to_number()));
        let style = style.unwrap_or_else(|| {
            if parsed.is_italic() {
                FontStyle::Italic
            } else if parsed.is_oblique() {
                FontStyle::Oblique
            } else {
                FontStyle::Normal
            }
        });
        let units_per_em = f64::from(parsed.units_per_em().max(1));
        Some(Self {
            source: FontSource::Bytes(data.clone()),
            index,
            family,
            weight,
            style,
            units_per_em,
            ascender: f64::from(parsed.ascender()),
            descender: f64::from(parsed.descender()),
            line_gap: f64::from(parsed.line_gap()),
        })
    }

    fn from_file(path: &Path) -> Option<Self> {
        let data = Arc::new(std::fs::read(path).ok()?);
        let parsed = ttf_parser::Face::parse(&data, 0).ok()?;
        let family = face_family(&parsed);
        let weight = u16::from(parsed.weight().to_number());
        let style = if parsed.is_italic() {
            FontStyle::Italic
        } else if parsed.is_oblique() {
            FontStyle::Oblique
        } else {
            FontStyle::Normal
        };
        let units_per_em = f64::from(parsed.units_per_em().max(1));
        Some(Self {
            source: FontSource::File {
                path: path.to_path_buf(),
                cache: OnceLock::new(),
            },
            index: 0,
            family,
            weight,
            style,
            units_per_em,
            ascender: f64::from(parsed.ascender()),
            descender: f64::from(parsed.descender()),
            line_gap: f64::from(parsed.line_gap()),
        })
    }

    pub fn metrics(&self, font_size: f64) -> FontMetrics {
        let scale = font_size / self.units_per_em;
        FontMetrics {
            ascent: self.ascender.max(0.0) * scale,
            descent: (-self.descender).max(0.0) * scale,
            leading: self.line_gap.max(0.0) * scale,
        }
    }

    fn supports(&self, data: &[u8], character: char) -> bool {
        ttf_parser::Face::parse(data, self.index)
            .ok()
            .and_then(|face| face.glyph_index(character))
            .is_some()
    }
}

fn face_family(face: &ttf_parser::Face<'_>) -> String {
    let mut fallback = None;
    for name in face.names() {
        if name.name_id == ttf_parser::name_id::TYPOGRAPHIC_FAMILY && name.is_unicode() {
            if let Some(value) = name.to_string() {
                return value;
            }
        }
        if name.name_id == ttf_parser::name_id::FAMILY && fallback.is_none() {
            if let Some(value) = name.to_string() {
                fallback = Some(value);
            }
        }
    }
    fallback.unwrap_or_else(|| "Unknown".to_owned())
}

#[derive(Clone)]
pub struct FontDatabase {
    faces: Vec<Arc<FontFace>>,
}

impl Default for FontDatabase {
    fn default() -> Self {
        Self::empty()
    }
}

impl FontDatabase {
    pub fn empty() -> Self {
        Self { faces: Vec::new() }
    }

    pub fn system() -> Self {
        let mut database = Self::empty();
        let mut paths = Vec::new();
        for directory in system_font_directories() {
            collect_font_files(&directory, &mut paths, 0);
        }
        paths.sort();
        paths.dedup();
        for path in paths {
            if let Some(face) = FontFace::from_file(&path) {
                database.faces.push(Arc::new(face));
            }
        }
        database
    }

    pub fn add_face_bytes(&mut self, data: &[u8]) -> Option<usize> {
        let face = FontFace::from_bytes(Arc::new(data.to_vec()), 0, None, None, None)?;
        let index = self.faces.len();
        self.faces.push(Arc::new(face));
        Some(index)
    }

    pub fn add_face_with_metadata(
        &mut self,
        data: &[u8],
        family: &str,
        weight: u16,
        style: FontStyle,
    ) -> Option<usize> {
        let face = FontFace::from_bytes(
            Arc::new(data.to_vec()),
            0,
            Some(family.to_owned()),
            Some(weight),
            Some(style),
        )?;
        let index = self.faces.len();
        self.faces.push(Arc::new(face));
        Some(index)
    }

    pub fn len(&self) -> usize {
        self.faces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    pub fn faces(&self) -> impl Iterator<Item = &FontFace> {
        self.faces.iter().map(Arc::as_ref)
    }

    pub fn select_face(&self, request: &FontRequest<'_>) -> Option<usize> {
        if self.faces.is_empty() {
            return None;
        }
        let families = parse_families(request.family);
        for requested in &families {
            let requested_lower = requested.to_ascii_lowercase();
            if let Some(index) = self.best_in_family(&requested_lower, request) {
                return Some(index);
            }
        }
        for generic in &families {
            if let Some(index) = self.generic_candidate(generic, request) {
                return Some(index);
            }
        }
        self.best_face(0..self.faces.len(), request)
    }

    fn best_in_family(&self, family: &str, request: &FontRequest<'_>) -> Option<usize> {
        let matches: Vec<usize> = self
            .faces
            .iter()
            .enumerate()
            .filter(|(_, face)| face.family.to_ascii_lowercase() == family)
            .map(|(index, _)| index)
            .collect();
        self.best_face(matches, request)
    }

    fn generic_candidate(&self, generic: &str, request: &FontRequest<'_>) -> Option<usize> {
        let generic = generic.to_ascii_lowercase();
        let keywords: &[&str] = match generic.as_str() {
            "monospace" => &["mono", "courier", "consolas", "menlo"],
            "serif" => &["times", "georgia", "serif", "garamond", "simsun"],
            "sans-serif" | "system-ui" => &["arial", "segoe", "helvetica", "sans", "dejavu"],
            "cursive" => &["comic", "script", "cursive"],
            "fantasy" => &["impact", "fantasy"],
            _ => return None,
        };
        let matches: Vec<usize> = self
            .faces
            .iter()
            .enumerate()
            .filter(|(_, face)| {
                let family = face.family.to_ascii_lowercase();
                keywords.iter().any(|keyword| family.contains(keyword))
                    && (generic != "serif" || !family.contains("sans"))
            })
            .map(|(index, _)| index)
            .collect();
        if matches.is_empty() {
            return None;
        }
        self.best_face(matches, request)
    }

    fn best_face(
        &self,
        candidates: impl IntoIterator<Item = usize>,
        request: &FontRequest<'_>,
    ) -> Option<usize> {
        let mut best: Option<(usize, i32)> = None;
        for index in candidates {
            let face = &self.faces[index];
            let style_penalty = if face.style == request.style {
                0
            } else {
                10000
            };
            let weight_penalty = (i32::from(face.weight) - i32::from(request.weight)).abs();
            let penalty = style_penalty + weight_penalty;
            let replace = match best {
                None => true,
                Some((best_index, best_penalty)) => {
                    penalty < best_penalty || (penalty == best_penalty && index < best_index)
                }
            };
            if replace {
                best = Some((index, penalty));
            }
        }
        best.map(|(index, _)| index)
    }

    fn face_order(&self, primary: usize, families: &[String]) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.faces.len());
        order.push(primary);
        for requested in families {
            let lower = requested.to_ascii_lowercase();
            for (index, face) in self.faces.iter().enumerate() {
                if index != primary
                    && face.family.to_ascii_lowercase() == lower
                    && !order.contains(&index)
                {
                    order.push(index);
                }
            }
        }
        for index in 0..self.faces.len() {
            if !order.contains(&index) {
                order.push(index);
            }
        }
        order
    }

    pub fn metrics_for(&self, request: &FontRequest<'_>) -> Option<FontMetrics> {
        let index = self.select_face(request)?;
        Some(self.faces[index].metrics(request.font_size))
    }

    pub fn shape(&self, text: &str, request: &FontRequest<'_>) -> ShapedRun {
        let Some(primary) = self.select_face(request) else {
            let mut glyphs = Vec::new();
            let mut width = 0.0;
            for (index, character) in text.char_indices() {
                let advance = if character.is_whitespace() {
                    request.font_size * 0.33
                } else if character.is_ascii() {
                    request.font_size * 0.6
                } else {
                    request.font_size
                } + request.letter_spacing
                    + if character == ' ' {
                        request.word_spacing
                    } else {
                        0.0
                    };
                glyphs.push(ShapedGlyph {
                    glyph_id: character as u32,
                    cluster: index as u32,
                    advance,
                    x: width,
                    y: 0.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    face: 0,
                });
                width += advance;
            }
            return ShapedRun {
                glyphs,
                width,
                metrics: FontMetrics {
                    ascent: request.font_size * 0.8,
                    descent: request.font_size * 0.2,
                    leading: 0.0,
                },
                face: 0,
            };
        };
        let families = parse_families(request.family);
        let order = self.face_order(primary, &families);
        let primary_metrics = self.faces[primary].metrics(request.font_size);
        let mut glyphs = Vec::new();
        let mut width = 0.0;
        let mut segment_start = 0usize;
        let mut segment_face: Option<usize> = None;
        for (byte_index, character) in text.char_indices() {
            let face_index = self.face_for_char(character, &order, primary);
            match segment_face {
                Some(current) if current != face_index => {
                    self.shape_segment(
                        &text[segment_start..byte_index],
                        segment_start,
                        current,
                        request,
                        &mut glyphs,
                        &mut width,
                    );
                    segment_start = byte_index;
                    segment_face = Some(face_index);
                }
                None => {
                    segment_start = byte_index;
                    segment_face = Some(face_index);
                }
                _ => {}
            }
        }
        if let Some(current) = segment_face {
            if segment_start < text.len() {
                self.shape_segment(
                    &text[segment_start..],
                    segment_start,
                    current,
                    request,
                    &mut glyphs,
                    &mut width,
                );
            }
        }
        ShapedRun {
            glyphs,
            width,
            metrics: primary_metrics,
            face: primary,
        }
    }

    fn face_for_char(&self, character: char, order: &[usize], primary: usize) -> usize {
        for &index in order {
            if let Some(data) = self.faces[index].source.data() {
                if self.faces[index].supports(&data, character) {
                    return index;
                }
            }
        }
        primary
    }

    fn shape_segment(
        &self,
        segment: &str,
        byte_offset: usize,
        face_index: usize,
        request: &FontRequest<'_>,
        glyphs: &mut Vec<ShapedGlyph>,
        width: &mut f64,
    ) {
        let face = &self.faces[face_index];
        let Some(data) = face.source.data() else {
            return;
        };
        let Some(mut rb_face) = rustybuzz::Face::from_slice(&data, face.index) else {
            return;
        };
        rb_face.set_points_per_em(Some(face.units_per_em as f32));
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(segment);
        buffer.set_direction(rustybuzz::Direction::LeftToRight);
        let output = rustybuzz::shape(&rb_face, &[], buffer);
        let scale = request.font_size / face.units_per_em;
        let infos = output.glyph_infos();
        let positions = output.glyph_positions();
        for (info, position) in infos.iter().zip(positions.iter()) {
            let cluster = byte_offset + info.cluster as usize;
            let character = segment
                .get(info.cluster as usize..)
                .and_then(|rest| rest.chars().next());
            let mut advance = f64::from(position.x_advance) * scale;
            advance += request.letter_spacing;
            if character == Some(' ') {
                advance += request.word_spacing;
            }
            let glyph = ShapedGlyph {
                glyph_id: info.glyph_id,
                cluster: cluster as u32,
                advance,
                x: *width,
                y: 0.0,
                x_offset: f64::from(position.x_offset) * scale,
                y_offset: f64::from(position.y_offset) * scale,
                face: face_index,
            };
            *width += advance;
            glyphs.push(glyph);
        }
    }

    pub(crate) fn face_source(&self, index: usize) -> Option<(Arc<Vec<u8>>, u32)> {
        let face = self.faces.get(index)?;
        let data = face.source.data()?;
        Some((data, face.index))
    }

    pub fn fallback_metrics(&self, font_size: f64) -> FontMetrics {
        FontMetrics {
            ascent: font_size * 0.8,
            descent: font_size * 0.2,
            leading: 0.0,
        }
    }
}

pub fn parse_families(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|part| {
            part.trim()
                .trim_matches('"')
                .trim_matches('\'')
                .trim()
                .to_owned()
        })
        .filter(|part| !part.is_empty())
        .collect()
}

pub fn parse_weight(value: &str) -> u16 {
    match value.trim().to_ascii_lowercase().as_str() {
        "bold" | "bolder" => 700,
        "lighter" => 300,
        other => other.parse::<u16>().unwrap_or(400),
    }
}

fn system_font_directories() -> Vec<PathBuf> {
    let mut directories = Vec::new();
    if cfg!(target_os = "windows") {
        if let Ok(root) = std::env::var("WINDIR") {
            directories.push(PathBuf::from(root).join("Fonts"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            directories.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        directories.push(PathBuf::from("/System/Library/Fonts"));
        directories.push(PathBuf::from("/Library/Fonts"));
        if let Ok(home) = std::env::var("HOME") {
            directories.push(PathBuf::from(home).join("Library/Fonts"));
        }
    } else {
        directories.push(PathBuf::from("/usr/share/fonts"));
        directories.push(PathBuf::from("/usr/local/share/fonts"));
        if let Ok(home) = std::env::var("HOME") {
            directories.push(PathBuf::from(home.clone()).join(".fonts"));
            directories.push(PathBuf::from(home).join(".local/share/fonts"));
        }
    }
    directories
}

fn collect_font_files(directory: &Path, output: &mut Vec<PathBuf>, depth: u32) {
    if depth > 4 || output.len() >= 512 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_font_files(&path, output, depth + 1);
        } else if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
            if extension.eq_ignore_ascii_case("ttf") || extension.eq_ignore_ascii_case("otf") {
                output.push(path);
            }
        }
    }
}
