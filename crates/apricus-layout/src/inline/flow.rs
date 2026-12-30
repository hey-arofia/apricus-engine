use super::style::{font_request, resolve_text_style, VerticalAlign, WhiteSpace};
use crate::font::FontDatabase;
use crate::geometry::Edges;
use crate::layout::{
    layout_atomic_inline, resolve_margin, used_borders, used_paddings, ContainingBlock, LayoutFlags,
};
use crate::tree::{Display, LayoutBox};
use apricus_css::computed::ComputedStyle;

const EPSILON: f64 = 1e-9;

pub(super) struct FlatBox {
    pub path: Vec<usize>,
    pub style: ComputedStyle,
    pub text_style: super::style::ResolvedTextStyle,
    pub align: VerticalAlign,
    pub borders: Edges,
    pub paddings: Edges,
    pub margins: Edges,
    pub parent: Option<usize>,
    pub has_content: bool,
    pub quirk_zero: bool,
}

pub(super) struct AtomicInfo {
    pub path: Vec<usize>,
    pub width: f64,
    pub height: f64,
    pub margin_left: f64,
    pub margin_top: f64,
    pub baseline_from_top: f64,
    pub align: VerticalAlign,
    pub font_size: f64,
    pub line_height: f64,
    pub parent: Option<usize>,
}

pub(super) struct PendingText {
    pub path: Vec<usize>,
    pub style: ComputedStyle,
    pub white_space: WhiteSpace,
    pub raw: String,
    pub collapsed: String,
    pub parent: Option<usize>,
}

pub(super) enum Event {
    Open { box_id: usize },
    Close { box_id: usize },
    Text { run_id: usize },
    Atomic { atomic_id: usize },
    Break,
}

pub(super) struct FlattenContext<'a> {
    pub flags: LayoutFlags,
    pub cb: ContainingBlock,
    pub fonts: &'a FontDatabase,
    pub boxes: Vec<FlatBox>,
    pub events: Vec<Event>,
    pub texts: Vec<PendingText>,
    pub atomics: Vec<AtomicInfo>,
}

fn is_atomic_display(display: &Display) -> bool {
    matches!(
        display,
        Display::InlineBlock | Display::InlineFlex | Display::InlineGrid | Display::InlineTable
    )
}

pub(super) fn flatten_children(
    children: &mut [LayoutBox],
    base_path: &mut Vec<usize>,
    parent_box: Option<usize>,
    ctx: &mut FlattenContext<'_>,
) {
    for index in 0..children.len() {
        base_path.push(index);
        let display = children[index].display().clone();
        let is_break = children[index].is_line_break();
        if is_break {
            ctx.events.push(Event::Break);
            base_path.pop();
            continue;
        }
        let inline_container = matches!(children[index], LayoutBox::InlineNode(_))
            && children[index].text().is_none()
            && !is_atomic_display(&display)
            && !matches!(children[index], LayoutBox::TableWrapper(_));
        if inline_container {
            let path = base_path.clone();
            let style = children[index].style().clone();
            let borders = used_borders(&style);
            let paddings = used_paddings(&style, ctx.cb.width);
            let margins = resolved_margins(&style, ctx.cb.width);
            let text_style = resolve_text_style(&style, ctx.fonts);
            let align = VerticalAlign::parse(&style);
            let box_id = ctx.boxes.len();
            ctx.boxes.push(FlatBox {
                path,
                style,
                text_style,
                align,
                borders,
                paddings,
                margins,
                parent: parent_box,
                has_content: false,
                quirk_zero: false,
            });
            ctx.events.push(Event::Open { box_id });
            let child_slice = children[index].children_mut();
            flatten_children(child_slice, base_path, Some(box_id), ctx);
            ctx.events.push(Event::Close { box_id });
            base_path.pop();
            continue;
        }
        if let Some(text) = children[index].text().map(str::to_owned) {
            if !text.is_empty() {
                let path = base_path.clone();
                let style = children[index].style().clone();
                let white_space = WhiteSpace::parse(&style.get_property("white-space"));
                let run_id = ctx.texts.len();
                ctx.texts.push(PendingText {
                    path,
                    style,
                    white_space,
                    raw: text,
                    collapsed: String::new(),
                    parent: parent_box,
                });
                ctx.events.push(Event::Text { run_id });
            }
            base_path.pop();
            continue;
        }
        let path = base_path.clone();
        let _ = layout_atomic_inline(&mut children[index], ctx.cb, ctx.flags, ctx.fonts);
        let node = children[index].box_node();
        let geometry = node.geometry;
        let margins = node.used_margins;
        let style = node.style.clone();
        let align = VerticalAlign::parse(&style);
        let text_style = resolve_text_style(&style, ctx.fonts);
        let baseline_from_top = match node.baseline {
            Some(baseline) => margins.top + baseline,
            None => geometry.margin_box.height.max(0.0),
        };
        let atomic_id = ctx.atomics.len();
        ctx.atomics.push(AtomicInfo {
            path,
            width: geometry.margin_box.width.max(0.0),
            height: geometry.margin_box.height.max(0.0),
            margin_left: margins.left,
            margin_top: margins.top,
            baseline_from_top,
            align,
            font_size: style.font_size,
            line_height: text_style.line_height,
            parent: parent_box,
        });
        ctx.events.push(Event::Atomic { atomic_id });
        base_path.pop();
    }
}

fn resolved_margins(style: &ComputedStyle, cb_width: f64) -> Edges {
    let resolve = |side: &str| {
        let (auto, value) = resolve_margin(&style.get_property(side), cb_width);
        if auto {
            0.0
        } else {
            value
        }
    };
    Edges::new(
        resolve("margin-top"),
        resolve("margin-right"),
        resolve("margin-bottom"),
        resolve("margin-left"),
    )
}

fn is_collapsible_whitespace(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r' | '\u{000C}')
}

fn flush_pending_space(
    texts: &mut [PendingText],
    pending_space: &mut bool,
    pending_item: &mut Option<usize>,
    at_line_start: bool,
) {
    if *pending_space && !at_line_start {
        if let Some(item) = pending_item.take() {
            texts[item].collapsed.push(' ');
        }
    }
    *pending_space = false;
    *pending_item = None;
}

pub(super) fn collapse_whitespace(events: &[Event], texts: &mut [PendingText]) {
    let mut pending_space = false;
    let mut pending_item: Option<usize> = None;
    let mut at_line_start = true;
    for event in events {
        match event {
            Event::Text { run_id } => {
                let run_id = *run_id;
                let white_space = texts[run_id].white_space;
                let raw = std::mem::take(&mut texts[run_id].raw);
                let mut chars = raw.chars().peekable();
                while let Some(character) = chars.next() {
                    let normalized = if character == '\r' {
                        if chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                        '\n'
                    } else {
                        character
                    };
                    if white_space.preserves_spaces() {
                        flush_pending_space(
                            texts,
                            &mut pending_space,
                            &mut pending_item,
                            at_line_start,
                        );
                        texts[run_id].collapsed.push(normalized);
                        at_line_start = normalized == '\n';
                    } else if white_space.preserves_newlines() {
                        if normalized == '\n' {
                            pending_space = false;
                            pending_item = None;
                            texts[run_id].collapsed.push('\n');
                            at_line_start = true;
                        } else if is_collapsible_whitespace(normalized) {
                            if !at_line_start {
                                pending_space = true;
                                if pending_item.is_none() {
                                    pending_item = Some(run_id);
                                }
                            }
                        } else {
                            flush_pending_space(
                                texts,
                                &mut pending_space,
                                &mut pending_item,
                                at_line_start,
                            );
                            texts[run_id].collapsed.push(normalized);
                            at_line_start = false;
                        }
                    } else if is_collapsible_whitespace(normalized) {
                        if !at_line_start {
                            pending_space = true;
                            if pending_item.is_none() {
                                pending_item = Some(run_id);
                            }
                        }
                    } else {
                        flush_pending_space(
                            texts,
                            &mut pending_space,
                            &mut pending_item,
                            at_line_start,
                        );
                        texts[run_id].collapsed.push(normalized);
                        at_line_start = false;
                    }
                }
            }
            Event::Open { .. } | Event::Close { .. } => {}
            Event::Atomic { .. } => {
                flush_pending_space(texts, &mut pending_space, &mut pending_item, at_line_start);
                at_line_start = false;
            }
            Event::Break => {
                pending_space = false;
                pending_item = None;
                at_line_start = true;
            }
        }
    }
}

pub(super) fn mark_quirk_boxes(
    events: &[Event],
    texts: &[PendingText],
    boxes: &mut [FlatBox],
    flags: LayoutFlags,
) {
    if !flags.line_height_quirk {
        return;
    }
    let mut stack: Vec<usize> = Vec::new();
    for event in events {
        match event {
            Event::Open { box_id } => stack.push(*box_id),
            Event::Close { box_id } => {
                if let Some(id) = stack.pop() {
                    if id == *box_id {
                        let has_content = boxes[id].has_content;
                        if has_content {
                            if let Some(parent) = boxes[id].parent {
                                boxes[parent].has_content = true;
                            }
                        }
                        let info = &mut boxes[id];
                        let horizontal_edges_zero = info.margins.left == 0.0
                            && info.margins.right == 0.0
                            && info.borders.left == 0.0
                            && info.borders.right == 0.0
                            && info.paddings.left == 0.0
                            && info.paddings.right == 0.0;
                        info.quirk_zero = !has_content && horizontal_edges_zero;
                    }
                }
            }
            Event::Text { run_id } => {
                let pending = &texts[*run_id];
                let collapsed = &pending.collapsed;
                let has_content = collapsed
                    .chars()
                    .any(|character| !character.is_whitespace())
                    || (pending.white_space.preserves_spaces() && !collapsed.is_empty())
                    || (pending.white_space.preserves_newlines() && collapsed.contains('\n'));
                if has_content {
                    if let Some(id) = stack.last() {
                        boxes[*id].has_content = true;
                    }
                }
            }
            Event::Atomic { .. } | Event::Break => {
                if let Some(id) = stack.last() {
                    boxes[*id].has_content = true;
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct TextToken {
    pub run_id: usize,
    pub glyph_start: usize,
    pub glyph_end: usize,
    pub width: f64,
    pub trim_glyphs: usize,
    pub trim_width: f64,
    pub whitespace_only: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Token {
    Open(usize),
    Close(usize),
    Atomic(usize),
    Text(TextToken),
}

pub(super) struct TextRun {
    pub path: Vec<usize>,
    pub text_style: super::style::ResolvedTextStyle,
    pub text: String,
    pub glyphs: Vec<crate::font::ShapedGlyph>,
    pub parent: Option<usize>,
}

#[derive(Clone)]
pub(super) struct ContentChunk {
    pub tokens: Vec<Token>,
    pub raw_width: f64,
    pub trimmed_width: f64,
    pub whitespace_only: bool,
}

#[derive(Clone)]
pub(super) enum Chunk {
    Content(ContentChunk),
    ForcedBreak,
}

fn trailing_trim(tokens: &[Token]) -> f64 {
    for token in tokens.iter().rev() {
        match token {
            Token::Text(text) => return text.trim_width,
            Token::Atomic(_) => return 0.0,
            Token::Open(_) | Token::Close(_) => {}
        }
    }
    0.0
}

fn token_width(token: &Token, ctx: &FlattenContext<'_>) -> f64 {
    match token {
        Token::Open(box_id) => {
            let info = &ctx.boxes[*box_id];
            info.margins.left + info.borders.left + info.paddings.left
        }
        Token::Close(box_id) => {
            let info = &ctx.boxes[*box_id];
            info.paddings.right + info.borders.right + info.margins.right
        }
        Token::Atomic(atomic_id) => ctx.atomics[*atomic_id].width,
        Token::Text(text) => text.width,
    }
}

fn make_chunk(tokens: Vec<Token>, ctx: &FlattenContext<'_>) -> ContentChunk {
    let raw_width: f64 = tokens.iter().map(|token| token_width(token, ctx)).sum();
    let trimmed_width = raw_width - trailing_trim(&tokens);
    let has_atomic = tokens.iter().any(|token| matches!(token, Token::Atomic(_)));
    let has_text = tokens.iter().any(|token| matches!(token, Token::Text(_)));
    let whitespace_only = has_text
        && !has_atomic
        && tokens.iter().all(|token| match token {
            Token::Text(text) => text.whitespace_only,
            Token::Open(_) | Token::Close(_) => true,
            Token::Atomic(_) => false,
        });
    ContentChunk {
        tokens,
        raw_width,
        trimmed_width,
        whitespace_only,
    }
}

fn recompute_chunk(chunk: &mut ContentChunk, ctx: &FlattenContext<'_>) {
    chunk.raw_width = chunk
        .tokens
        .iter()
        .map(|token| token_width(token, ctx))
        .sum();
    chunk.trimmed_width = chunk.raw_width - trailing_trim(&chunk.tokens);
}

struct ChunkBuilder {
    chunks: Vec<Chunk>,
    current: Vec<Token>,
    pending_break: bool,
}

impl ChunkBuilder {
    fn new() -> Self {
        Self {
            chunks: Vec::new(),
            current: Vec::new(),
            pending_break: false,
        }
    }

    fn flush(&mut self, ctx: &FlattenContext<'_>) {
        if self.current.is_empty() {
            self.pending_break = false;
            return;
        }
        let tokens = std::mem::take(&mut self.current);
        self.chunks.push(Chunk::Content(make_chunk(tokens, ctx)));
        self.pending_break = false;
    }

    fn before_non_close(&mut self, ctx: &FlattenContext<'_>) {
        if self.pending_break {
            self.flush(ctx);
        }
    }

    fn open(&mut self, box_id: usize, ctx: &FlattenContext<'_>) {
        self.before_non_close(ctx);
        self.current.push(Token::Open(box_id));
    }

    fn close(&mut self, box_id: usize) {
        self.current.push(Token::Close(box_id));
    }

    fn atomic(&mut self, atomic_id: usize, ctx: &FlattenContext<'_>) {
        self.before_non_close(ctx);
        self.current.push(Token::Atomic(atomic_id));
        self.pending_break = true;
    }

    fn text(&mut self, token: TextToken, break_after: bool, ctx: &FlattenContext<'_>) {
        self.before_non_close(ctx);
        self.current.push(Token::Text(token));
        if break_after {
            self.pending_break = true;
        }
    }

    fn forced_break(&mut self, ctx: &FlattenContext<'_>) {
        if !self.current.is_empty() {
            self.flush(ctx);
        }
        self.pending_break = false;
        self.chunks.push(Chunk::ForcedBreak);
    }

    fn finish(&mut self, ctx: &FlattenContext<'_>) {
        if !self.current.is_empty() {
            self.flush(ctx);
        }
        self.pending_break = false;
    }
}

fn emit_segment(
    segment: &str,
    seg_start: usize,
    run_id: usize,
    run: &TextRun,
    builder: &mut ChunkBuilder,
    ctx: &FlattenContext<'_>,
) {
    if segment.is_empty() {
        return;
    }
    let white_space = run.text_style.white_space;
    let mut boundaries: Vec<(usize, bool)> = Vec::new();
    if white_space.wraps() {
        for (byte, opportunity) in unicode_linebreak::linebreaks(segment) {
            if byte == 0 || byte >= segment.len() {
                continue;
            }
            if matches!(
                opportunity,
                unicode_linebreak::BreakOpportunity::Allowed
                    | unicode_linebreak::BreakOpportunity::Mandatory
            ) {
                boundaries.push((byte, true));
            }
        }
    }
    let end_break = white_space.wraps()
        && (segment.ends_with(' ') || segment.ends_with('-') || segment.ends_with('\u{2010}'));
    boundaries.push((segment.len(), end_break));

    let mut glyph_cursor = run
        .glyphs
        .iter()
        .position(|glyph| glyph.cluster as usize >= seg_start)
        .unwrap_or(run.glyphs.len());
    let mut previous_byte = 0usize;
    for (end_byte, break_after) in boundaries {
        if end_byte <= previous_byte {
            continue;
        }
        let piece = &segment[previous_byte..end_byte];
        let abs_end = seg_start + end_byte;
        let glyph_start = glyph_cursor;
        while glyph_cursor < run.glyphs.len()
            && (run.glyphs[glyph_cursor].cluster as usize) < abs_end
        {
            glyph_cursor += 1;
        }
        let glyph_end = glyph_cursor;
        let width: f64 = run.glyphs[glyph_start..glyph_end]
            .iter()
            .map(|glyph| glyph.advance)
            .sum();
        let whitespace_only = piece.chars().all(|character| character == ' ');
        let mut trim_glyphs = 0usize;
        let mut trim_width = 0.0;
        if white_space.trims_trailing_space() {
            let trimmed_len = piece.trim_end_matches(' ').len();
            if trimmed_len < piece.len() {
                let trim_start = seg_start + previous_byte + trimmed_len;
                let mut glyph = glyph_end;
                while glyph > glyph_start && (run.glyphs[glyph - 1].cluster as usize) >= trim_start
                {
                    glyph -= 1;
                }
                trim_glyphs = glyph_end - glyph;
                trim_width = run.glyphs[glyph..glyph_end]
                    .iter()
                    .map(|glyph| glyph.advance)
                    .sum();
            }
        }
        builder.text(
            TextToken {
                run_id,
                glyph_start,
                glyph_end,
                width,
                trim_glyphs,
                trim_width,
                whitespace_only,
            },
            break_after,
            ctx,
        );
        previous_byte = end_byte;
    }
}

pub(super) fn build_chunks(ctx: &FlattenContext<'_>) -> (Vec<Chunk>, Vec<TextRun>) {
    let mut builder = ChunkBuilder::new();
    let mut runs: Vec<TextRun> = Vec::new();
    for event in &ctx.events {
        match event {
            Event::Open { box_id } => builder.open(*box_id, ctx),
            Event::Close { box_id } => builder.close(*box_id),
            Event::Atomic { atomic_id } => builder.atomic(*atomic_id, ctx),
            Event::Break => builder.forced_break(ctx),
            Event::Text { run_id } => {
                let pending = &ctx.texts[*run_id];
                if pending.collapsed.is_empty() {
                    continue;
                }
                let request = font_request(&pending.style);
                let shaped = ctx.fonts.shape(&pending.collapsed, &request);
                let text_style = resolve_text_style(&pending.style, ctx.fonts);
                let run_id = runs.len();
                runs.push(TextRun {
                    path: pending.path.clone(),
                    text_style,
                    text: pending.collapsed.clone(),
                    glyphs: shaped.glyphs,
                    parent: pending.parent,
                });
                let text = &runs[run_id].text;
                let white_space = runs[run_id].text_style.white_space;
                let mut segment_start = 0usize;
                for (index, character) in text.char_indices() {
                    if character == '\n' && white_space.preserves_newlines() {
                        let run = &runs[run_id];
                        emit_segment(
                            &text[segment_start..index],
                            segment_start,
                            run_id,
                            run,
                            &mut builder,
                            ctx,
                        );
                        builder.forced_break(ctx);
                        segment_start = index + 1;
                    }
                }
                let run = &runs[run_id];
                emit_segment(
                    &text[segment_start..],
                    segment_start,
                    run_id,
                    run,
                    &mut builder,
                    ctx,
                );
            }
        }
    }
    builder.finish(ctx);

    let mut processed: Vec<Chunk> = Vec::with_capacity(builder.chunks.len());
    for chunk in builder.chunks {
        match chunk {
            Chunk::Content(content) if content.whitespace_only => {
                if let Some(Chunk::Content(previous)) = processed.last_mut() {
                    previous.tokens.extend(content.tokens);
                    recompute_chunk(previous, ctx);
                } else if content
                    .tokens
                    .iter()
                    .any(|token| matches!(token, Token::Open(_) | Token::Close(_)))
                    || content.trimmed_width > EPSILON
                {
                    processed.push(Chunk::Content(content));
                }
            }
            other => processed.push(other),
        }
    }
    (processed, runs)
}
