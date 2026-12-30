mod flow;
mod style;

use self::flow::{
    build_chunks, collapse_whitespace, flatten_children, mark_quirk_boxes, AtomicInfo, Chunk,
    ContentChunk, FlatBox, FlattenContext, TextRun, Token,
};
pub(crate) use self::style::font_request;
use self::style::{
    line_box_metrics, resolve_text_style, vertical_shift_up, ResolvedTextStyle, VerticalAlign,
};
use crate::font::{FontDatabase, ShapedGlyph};
use crate::geometry::{BoxGeometry, Edges, Rect};
use crate::layout::{ContainingBlock, LayoutFlags};
use crate::tree::{InlineFragment, LayoutBox, TextFragment};
use apricus_css::computed::ComputedStyle;
use std::collections::HashMap;

const EPSILON: f64 = 1e-9;

pub(crate) struct InlineLayoutResult {
    pub height: f64,
    pub max_line_width: f64,
    pub last_baseline: Option<f64>,
}

struct WrappedLine {
    chunks: Vec<ContentChunk>,
    forced_empty: bool,
}

struct TextPlacement {
    run_id: usize,
    glyph_start: usize,
    glyph_end: usize,
    x: f64,
    width: f64,
    parent: Option<usize>,
    space_count: usize,
    justify_extra: f64,
}

struct AtomicPlacement {
    atomic_id: usize,
    x: f64,
}

struct BoxFragPlacement {
    box_id: usize,
    start: bool,
    end: bool,
    content_left: f64,
    content_right: f64,
}

struct LineLayout {
    text: Vec<TextPlacement>,
    atomics: Vec<AtomicPlacement>,
    frags: Vec<BoxFragPlacement>,
    used_width: f64,
}

struct RunAccumulator {
    run_id: usize,
    x_min: f64,
    x_max: f64,
    baseline: f64,
    glyphs: Vec<ShapedGlyph>,
}

pub(crate) fn layout_inline_context(
    children: &mut [LayoutBox],
    line_width: f64,
    content_x: f64,
    content_y: f64,
    cb: ContainingBlock,
    flags: LayoutFlags,
    fonts: &FontDatabase,
    root_style: &ComputedStyle,
) -> InlineLayoutResult {
    if children.is_empty() {
        return InlineLayoutResult {
            height: 0.0,
            max_line_width: 0.0,
            last_baseline: None,
        };
    }

    let mut ctx = FlattenContext {
        flags,
        cb,
        fonts,
        boxes: Vec::new(),
        events: Vec::new(),
        texts: Vec::new(),
        atomics: Vec::new(),
    };

    let mut base_path = Vec::new();
    flatten_children(children, &mut base_path, None, &mut ctx);
    collapse_whitespace(&ctx.events, &mut ctx.texts);
    mark_quirk_boxes(&ctx.events, &ctx.texts, &mut ctx.boxes, flags);
    let (chunks, runs) = build_chunks(&ctx);
    let lines = wrap_chunks(chunks, line_width);
    let root_text = resolve_text_style(root_style, fonts);

    let mut fragments_by_box: Vec<Vec<InlineFragment>> = vec![Vec::new(); ctx.boxes.len()];
    let mut text_fragments_by_path: HashMap<Vec<usize>, Vec<TextFragment>> = HashMap::new();
    let mut atomic_translations: Vec<(Vec<usize>, f64, f64)> = Vec::new();
    let mut open_boxes: Vec<usize> = Vec::new();

    let mut line_top = 0.0;
    let mut max_line_width: f64 = 0.0;
    let mut last_baseline = None;
    let line_count = lines.len();

    for (line_index, wrapped) in lines.into_iter().enumerate() {
        let line_exists = wrapped.forced_empty || !wrapped.chunks.is_empty();
        if !line_exists {
            continue;
        }
        let open_snapshot = open_boxes.clone();
        let horizontal = layout_line_horizontal(&wrapped.chunks, &ctx, &runs, &mut open_boxes, 0.0);
        let (line_height, baseline_y) =
            measure_line_vertical(&horizontal, &ctx, &runs, root_style, &root_text);

        let (align_offset, justify_extra) = text_align(
            root_style,
            &horizontal,
            line_width,
            line_index + 1 == line_count,
        );
        let horizontal = if justify_extra > 0.0 {
            open_boxes = open_snapshot;
            layout_line_horizontal(&wrapped.chunks, &ctx, &runs, &mut open_boxes, justify_extra)
        } else {
            horizontal
        };
        max_line_width = max_line_width.max(horizontal.used_width);
        last_baseline = Some(line_top + baseline_y);

        let absolute_line_top = content_y + line_top;
        let absolute_line_left = content_x + align_offset;

        commit_text(
            &horizontal,
            &ctx,
            &runs,
            line_index,
            absolute_line_left,
            absolute_line_top,
            &ctx.boxes,
            &root_text,
            root_style,
            baseline_y,
            line_height,
            &mut text_fragments_by_path,
        );

        commit_atomics(
            &horizontal,
            &ctx,
            line_index,
            absolute_line_left,
            absolute_line_top,
            &ctx.boxes,
            &root_text,
            root_style,
            baseline_y,
            line_height,
            &mut atomic_translations,
        );

        commit_box_fragments(
            &horizontal,
            &ctx,
            line_index,
            absolute_line_left,
            absolute_line_top,
            &ctx.boxes,
            &root_text,
            root_style,
            baseline_y,
            line_height,
            &mut fragments_by_box,
        );

        line_top += line_height;
    }

    commit_nodes(
        children,
        &ctx,
        &mut fragments_by_box,
        &mut text_fragments_by_path,
        &atomic_translations,
    );

    InlineLayoutResult {
        height: line_top,
        max_line_width,
        last_baseline,
    }
}

fn wrap_chunks(chunks: Vec<Chunk>, line_width: f64) -> Vec<WrappedLine> {
    let mut lines = Vec::new();
    let mut current: Vec<ContentChunk> = Vec::new();
    let mut current_raw_width = 0.0;

    for chunk in chunks {
        match chunk {
            Chunk::ForcedBreak => {
                lines.push(WrappedLine {
                    chunks: std::mem::take(&mut current),
                    forced_empty: true,
                });
                current_raw_width = 0.0;
            }
            Chunk::Content(content) => {
                if !current.is_empty()
                    && current_raw_width + content.trimmed_width > line_width + EPSILON
                {
                    lines.push(WrappedLine {
                        chunks: std::mem::take(&mut current),
                        forced_empty: false,
                    });
                    current_raw_width = 0.0;
                }
                current_raw_width += content.raw_width;
                current.push(content);
            }
        }
    }

    if !current.is_empty() {
        lines.push(WrappedLine {
            chunks: current,
            forced_empty: false,
        });
    }

    lines
}

fn trailing_text_target(chunks: &[ContentChunk]) -> Option<(usize, usize)> {
    let chunk_index = chunks.len().checked_sub(1)?;
    let chunk = &chunks[chunk_index];
    for (token_index, token) in chunk.tokens.iter().enumerate().rev() {
        match token {
            Token::Text(_) => return Some((chunk_index, token_index)),
            Token::Open(_) | Token::Close(_) => {}
            Token::Atomic(_) => return None,
        }
    }
    None
}

fn layout_line_horizontal(
    chunks: &[ContentChunk],
    ctx: &FlattenContext<'_>,
    runs: &[TextRun],
    open_boxes: &mut Vec<usize>,
    justify_extra: f64,
) -> LineLayout {
    let target = trailing_text_target(chunks);
    let mut text = Vec::new();
    let mut atomics = Vec::new();
    let mut frags: Vec<BoxFragPlacement> = Vec::new();
    let mut frag_index: HashMap<usize, usize> = HashMap::new();

    for &box_id in open_boxes.iter() {
        let index = frags.len();
        frags.push(BoxFragPlacement {
            box_id,
            start: false,
            end: false,
            content_left: 0.0,
            content_right: 0.0,
        });
        frag_index.insert(box_id, index);
    }

    let mut x = 0.0;
    for (chunk_index, chunk) in chunks.iter().enumerate() {
        for (token_index, token) in chunk.tokens.iter().enumerate() {
            match token {
                Token::Open(box_id) => {
                    let info = &ctx.boxes[*box_id];
                    let left = info.margins.left + info.borders.left + info.paddings.left;
                    x += left;
                    let index = frags.len();
                    frags.push(BoxFragPlacement {
                        box_id: *box_id,
                        start: true,
                        end: false,
                        content_left: x,
                        content_right: x,
                    });
                    frag_index.insert(*box_id, index);
                    open_boxes.push(*box_id);
                }
                Token::Close(box_id) => {
                    if let Some(index) = frag_index.remove(box_id) {
                        frags[index].content_right = x;
                        frags[index].end = true;
                    }
                    open_boxes.retain(|open| open != box_id);
                    let info = &ctx.boxes[*box_id];
                    let right = info.paddings.right + info.borders.right + info.margins.right;
                    x += right;
                }
                Token::Atomic(atomic_id) => {
                    atomics.push(AtomicPlacement {
                        atomic_id: *atomic_id,
                        x,
                    });
                    x += ctx.atomics[*atomic_id].width;
                }
                Token::Text(token) => {
                    let is_trailing = target == Some((chunk_index, token_index));
                    let mut width = token.width;
                    let mut glyph_end = token.glyph_end;
                    if is_trailing {
                        width -= token.trim_width;
                        glyph_end = glyph_end.saturating_sub(token.trim_glyphs);
                    }
                    let run = &runs[token.run_id];
                    let space_count = run.glyphs[token.glyph_start..glyph_end]
                        .iter()
                        .filter(|glyph| {
                            run.text.as_bytes().get(glyph.cluster as usize) == Some(&b' ')
                        })
                        .count();
                    width += space_count as f64 * justify_extra;
                    if glyph_end > token.glyph_start {
                        let parent = run.parent;
                        text.push(TextPlacement {
                            run_id: token.run_id,
                            glyph_start: token.glyph_start,
                            glyph_end,
                            x,
                            width,
                            parent,
                            space_count,
                            justify_extra,
                        });
                    }
                    x += width;
                }
            }
        }
    }

    for index in frag_index.values().copied() {
        frags[index].content_right = x;
    }

    LineLayout {
        text,
        atomics,
        frags,
        used_width: x,
    }
}

fn box_line_metrics(info: &FlatBox) -> (f64, f64, f64) {
    if info.quirk_zero {
        return (0.0, 0.0, 0.0);
    }
    let line_height = info.text_style.line_height;
    let (ascent, descent) = line_box_metrics(&info.text_style, line_height);
    (ascent, descent, line_height)
}

fn parent_font_metrics(
    parent: Option<usize>,
    boxes: &[FlatBox],
    root_style: &ComputedStyle,
    root_text: &ResolvedTextStyle,
) -> (f64, f64, f64) {
    match parent {
        Some(box_id) => {
            let info = &boxes[box_id];
            let (ascent, descent) = line_box_metrics(&info.text_style, info.text_style.line_height);
            (info.style.font_size, ascent, descent)
        }
        None => {
            let (ascent, descent) = line_box_metrics(root_text, root_text.line_height);
            (root_style.font_size, ascent, descent)
        }
    }
}

fn box_relative_shift(
    box_id: usize,
    boxes: &[FlatBox],
    root_style: &ComputedStyle,
    root_text: &ResolvedTextStyle,
) -> f64 {
    let info = &boxes[box_id];
    let (ascent, _, height) = box_line_metrics(info);
    let (parent_size, parent_ascent, parent_descent) =
        parent_font_metrics(info.parent, boxes, root_style, root_text);
    vertical_shift_up(
        info.align,
        info.style.font_size,
        info.text_style.line_height,
        height,
        ascent,
        parent_size,
        parent_ascent,
        parent_descent,
    )
}

fn box_shift_up(
    box_id: usize,
    boxes: &[FlatBox],
    root_style: &ComputedStyle,
    root_text: &ResolvedTextStyle,
) -> f64 {
    let relative = box_relative_shift(box_id, boxes, root_style, root_text);
    match boxes[box_id].parent {
        Some(parent) => box_shift_up(parent, boxes, root_style, root_text) + relative,
        None => relative,
    }
}

fn box_edge_aligned(box_id: usize, boxes: &[FlatBox]) -> bool {
    let info = &boxes[box_id];
    info.align.is_edge()
        || info
            .parent
            .map_or(false, |parent| box_edge_aligned(parent, boxes))
}

fn box_baseline_y(
    box_id: usize,
    line_height: f64,
    line_baseline_y: f64,
    boxes: &[FlatBox],
    root_style: &ComputedStyle,
    root_text: &ResolvedTextStyle,
) -> f64 {
    let info = &boxes[box_id];
    if info.align.is_edge() {
        let (ascent, descent, _) = box_line_metrics(info);
        return if matches!(info.align, VerticalAlign::Top) {
            ascent
        } else {
            line_height - descent
        };
    }
    let relative = box_relative_shift(box_id, boxes, root_style, root_text);
    match info.parent {
        Some(parent) => {
            box_baseline_y(
                parent,
                line_height,
                line_baseline_y,
                boxes,
                root_style,
                root_text,
            ) - relative
        }
        None => line_baseline_y - relative,
    }
}

fn atomic_relative_shift(
    atomic: &AtomicInfo,
    boxes: &[FlatBox],
    root_style: &ComputedStyle,
    root_text: &ResolvedTextStyle,
) -> f64 {
    let (parent_size, parent_ascent, parent_descent) =
        parent_font_metrics(atomic.parent, boxes, root_style, root_text);
    vertical_shift_up(
        atomic.align,
        atomic.font_size,
        atomic.line_height,
        atomic.height,
        atomic.baseline_from_top,
        parent_size,
        parent_ascent,
        parent_descent,
    )
}

fn atomic_edge_aligned(atomic: &AtomicInfo, boxes: &[FlatBox]) -> bool {
    atomic.align.is_edge()
        || atomic
            .parent
            .map_or(false, |parent| box_edge_aligned(parent, boxes))
}

fn atomic_baseline_y(
    atomic: &AtomicInfo,
    line_height: f64,
    line_baseline_y: f64,
    boxes: &[FlatBox],
    root_style: &ComputedStyle,
    root_text: &ResolvedTextStyle,
) -> f64 {
    if atomic.align.is_edge() {
        return if matches!(atomic.align, VerticalAlign::Top) {
            atomic.baseline_from_top
        } else {
            line_height - (atomic.height - atomic.baseline_from_top)
        };
    }
    let relative = atomic_relative_shift(atomic, boxes, root_style, root_text);
    match atomic.parent {
        Some(parent) => {
            box_baseline_y(
                parent,
                line_height,
                line_baseline_y,
                boxes,
                root_style,
                root_text,
            ) - relative
        }
        None => line_baseline_y - relative,
    }
}

fn measure_line_vertical(
    horizontal: &LineLayout,
    ctx: &FlattenContext<'_>,
    runs: &[TextRun],
    root_style: &ComputedStyle,
    root_text: &ResolvedTextStyle,
) -> (f64, f64) {
    let mut min_top = f64::INFINITY;
    let mut max_bottom = f64::NEG_INFINITY;

    let mut add = |shift_up: f64, top_above: f64, bottom_below: f64| {
        min_top = min_top.min(-shift_up - top_above);
        max_bottom = max_bottom.max(-shift_up + bottom_below);
    };

    let (root_ascent, root_descent) = line_box_metrics(root_text, root_text.line_height);
    add(0.0, root_ascent, root_descent);

    for frag in &horizontal.frags {
        let box_id = frag.box_id;
        if box_edge_aligned(box_id, &ctx.boxes) || ctx.boxes[box_id].quirk_zero {
            continue;
        }
        let (ascent, descent, _) = box_line_metrics(&ctx.boxes[box_id]);
        let shift = box_shift_up(box_id, &ctx.boxes, root_style, root_text);
        add(shift, ascent, descent);
    }

    for placement in &horizontal.text {
        let parent_edge = placement
            .parent
            .map_or(false, |parent| box_edge_aligned(parent, &ctx.boxes));
        if parent_edge {
            continue;
        }
        let run = &runs[placement.run_id];
        let (ascent, descent) = line_box_metrics(&run.text_style, run.text_style.line_height);
        let shift = placement.parent.map_or(0.0, |parent| {
            box_shift_up(parent, &ctx.boxes, root_style, root_text)
        });
        add(shift, ascent, descent);
    }

    for placement in &horizontal.atomics {
        let atomic = &ctx.atomics[placement.atomic_id];
        if atomic_edge_aligned(atomic, &ctx.boxes) {
            continue;
        }
        let relative = atomic_relative_shift(atomic, &ctx.boxes, root_style, root_text);
        let shift = match atomic.parent {
            Some(parent) => box_shift_up(parent, &ctx.boxes, root_style, root_text) + relative,
            None => relative,
        };
        add(
            shift,
            atomic.baseline_from_top,
            atomic.height - atomic.baseline_from_top,
        );
    }

    if !min_top.is_finite() {
        min_top = -root_ascent;
        max_bottom = root_descent;
    }
    let height = (max_bottom - min_top).max(0.0);
    (height, -min_top)
}

fn text_align(
    root_style: &ComputedStyle,
    horizontal: &LineLayout,
    line_width: f64,
    is_last_line: bool,
) -> (f64, f64) {
    let align = root_style
        .get_property("text-align")
        .trim()
        .to_ascii_lowercase();
    let rtl = root_style
        .get_property("direction")
        .trim()
        .eq_ignore_ascii_case("rtl");
    let remaining = line_width - horizontal.used_width;
    match align.as_str() {
        "center" => (remaining / 2.0, 0.0),
        "right" => (remaining, 0.0),
        "left" => (0.0, 0.0),
        "end" => (if rtl { 0.0 } else { remaining }, 0.0),
        "start" => (if rtl { remaining } else { 0.0 }, 0.0),
        "justify" if !is_last_line => {
            let spaces: usize = horizontal
                .text
                .iter()
                .map(|placement| placement.space_count)
                .sum();
            if spaces > 0 && remaining > 0.0 {
                (0.0, remaining / spaces as f64)
            } else {
                (0.0, 0.0)
            }
        }
        _ => (0.0, 0.0),
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_text(
    horizontal: &LineLayout,
    _ctx: &FlattenContext<'_>,
    runs: &[TextRun],
    line_index: usize,
    absolute_line_left: f64,
    absolute_line_top: f64,
    boxes: &[FlatBox],
    root_text: &ResolvedTextStyle,
    root_style: &ComputedStyle,
    line_baseline_y: f64,
    line_height: f64,
    output: &mut HashMap<Vec<usize>, Vec<TextFragment>>,
) {
    let mut accumulators: Vec<RunAccumulator> = Vec::new();
    for placement in &horizontal.text {
        let run = &runs[placement.run_id];
        let baseline_rel = match placement.parent {
            Some(parent) => box_baseline_y(
                parent,
                line_height,
                line_baseline_y,
                boxes,
                root_style,
                root_text,
            ),
            None => line_baseline_y,
        };
        let abs_x = absolute_line_left + placement.x;
        let abs_baseline = absolute_line_top + baseline_rel;
        if placement.glyph_start >= placement.glyph_end {
            continue;
        }
        let base_glyph_x = run.glyphs[placement.glyph_start].x;
        let mut glyphs = Vec::with_capacity(placement.glyph_end - placement.glyph_start);
        let mut spaces_before = 0usize;
        for glyph in &run.glyphs[placement.glyph_start..placement.glyph_end] {
            let is_space = run.text.as_bytes().get(glyph.cluster as usize) == Some(&b' ');
            let mut placed = glyph.clone();
            placed.x =
                abs_x + (glyph.x - base_glyph_x) + spaces_before as f64 * placement.justify_extra;
            placed.y = abs_baseline;
            if is_space {
                placed.advance += placement.justify_extra;
                spaces_before += 1;
            }
            glyphs.push(placed);
        }
        if let Some(acc) = accumulators
            .iter_mut()
            .find(|acc| acc.run_id == placement.run_id && acc.baseline == abs_baseline)
        {
            acc.x_min = acc.x_min.min(abs_x);
            acc.x_max = acc.x_max.max(abs_x + placement.width);
            acc.glyphs.extend(glyphs);
        } else {
            accumulators.push(RunAccumulator {
                run_id: placement.run_id,
                x_min: abs_x,
                x_max: abs_x + placement.width,
                baseline: abs_baseline,
                glyphs,
            });
        }
    }

    for acc in accumulators {
        let run = &runs[acc.run_id];
        let metrics = run.text_style.metrics;
        let fragment = TextFragment {
            line: line_index,
            rect: Rect::new(
                acc.x_min,
                acc.baseline - metrics.ascent,
                (acc.x_max - acc.x_min).max(0.0),
                metrics.ascent + metrics.descent,
            ),
            baseline: acc.baseline,
            ascent: metrics.ascent,
            descent: metrics.descent,
            glyphs: acc.glyphs,
        };
        output.entry(run.path.clone()).or_default().push(fragment);
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_atomics(
    horizontal: &LineLayout,
    ctx: &FlattenContext<'_>,
    _line_index: usize,
    absolute_line_left: f64,
    absolute_line_top: f64,
    boxes: &[FlatBox],
    root_text: &ResolvedTextStyle,
    root_style: &ComputedStyle,
    line_baseline_y: f64,
    line_height: f64,
    output: &mut Vec<(Vec<usize>, f64, f64)>,
) {
    for placement in &horizontal.atomics {
        let atomic = &ctx.atomics[placement.atomic_id];
        let baseline_rel = atomic_baseline_y(
            atomic,
            line_height,
            line_baseline_y,
            boxes,
            root_style,
            root_text,
        );
        let margin_box_left = absolute_line_left + placement.x;
        let margin_box_top = absolute_line_top + baseline_rel - atomic.baseline_from_top;
        let dx = margin_box_left + atomic.margin_left;
        let dy = margin_box_top + atomic.margin_top;
        output.push((atomic.path.clone(), dx, dy));
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_box_fragments(
    horizontal: &LineLayout,
    ctx: &FlattenContext<'_>,
    line_index: usize,
    absolute_line_left: f64,
    absolute_line_top: f64,
    boxes: &[FlatBox],
    root_text: &ResolvedTextStyle,
    root_style: &ComputedStyle,
    line_baseline_y: f64,
    line_height: f64,
    output: &mut Vec<Vec<InlineFragment>>,
) {
    for frag in &horizontal.frags {
        let info = &ctx.boxes[frag.box_id];
        let (ascent, _, content_height) = box_line_metrics(info);
        let baseline_rel = box_baseline_y(
            frag.box_id,
            line_height,
            line_baseline_y,
            boxes,
            root_style,
            root_text,
        );
        let content_left = absolute_line_left + frag.content_left;
        let content_right = absolute_line_left + frag.content_right;
        let width = (content_right - content_left).max(0.0);
        let content_top = absolute_line_top + baseline_rel - ascent;
        let geometry = build_fragment_geometry(
            content_left,
            content_top,
            width,
            content_height,
            &info.paddings,
            &info.borders,
            &info.margins,
            frag.start,
            frag.end,
        );
        output[frag.box_id].push(InlineFragment {
            line: line_index,
            geometry,
            start: frag.start,
            end: frag.end,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn build_fragment_geometry(
    content_x: f64,
    content_y: f64,
    width: f64,
    height: f64,
    paddings: &Edges,
    borders: &Edges,
    margins: &Edges,
    start: bool,
    end: bool,
) -> BoxGeometry {
    let left_padding = if start { paddings.left } else { 0.0 };
    let right_padding = if end { paddings.right } else { 0.0 };
    let content_box = Rect::new(content_x, content_y, width, height);
    let padding_box = Rect::new(
        content_x - left_padding,
        content_y - paddings.top,
        width + left_padding + right_padding,
        height + paddings.top + paddings.bottom,
    );
    let left_border = if start { borders.left } else { 0.0 };
    let right_border = if end { borders.right } else { 0.0 };
    let border_box = Rect::new(
        padding_box.x - left_border,
        padding_box.y - borders.top,
        padding_box.width + left_border + right_border,
        padding_box.height + borders.top + borders.bottom,
    );
    let left_margin = if start { margins.left } else { 0.0 };
    let right_margin = if end { margins.right } else { 0.0 };
    let margin_box = Rect::new(
        border_box.x - left_margin,
        border_box.y - margins.top,
        border_box.width + left_margin + right_margin,
        border_box.height + margins.top + margins.bottom,
    );
    BoxGeometry {
        content_box,
        padding_box,
        border_box,
        margin_box,
    }
}

fn commit_nodes(
    children: &mut [LayoutBox],
    ctx: &FlattenContext<'_>,
    fragments_by_box: &mut [Vec<InlineFragment>],
    text_fragments_by_path: &mut HashMap<Vec<usize>, Vec<TextFragment>>,
    atomic_translations: &[(Vec<usize>, f64, f64)],
) {
    for (box_id, info) in ctx.boxes.iter().enumerate() {
        let Some(node) = resolve_path_mut(children, &info.path) else {
            continue;
        };
        let fragments = std::mem::take(&mut fragments_by_box[box_id]);
        let geometry = union_fragment_geometry(&fragments);
        let box_node = node.box_node_mut();
        box_node.fragments = fragments;
        box_node.geometry = geometry;
        box_node.used_margins = info.margins;
        box_node.used_borders = info.borders;
        box_node.used_paddings = info.paddings;
    }

    for (path, fragments) in text_fragments_by_path.drain() {
        let Some(node) = resolve_path_mut(children, &path) else {
            continue;
        };
        let geometry = union_text_geometry(&fragments);
        let box_node = node.box_node_mut();
        box_node.text_fragments = fragments;
        box_node.geometry = geometry;
    }

    for (path, dx, dy) in atomic_translations {
        if let Some(node) = resolve_path_mut(children, path) {
            node.translate(*dx, *dy);
        }
    }
}

fn union_rects(rects: impl Iterator<Item = Rect>) -> Rect {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    for rect in rects {
        any = true;
        min_x = min_x.min(rect.x);
        min_y = min_y.min(rect.y);
        max_x = max_x.max(rect.right());
        max_y = max_y.max(rect.bottom());
    }
    if !any {
        return Rect::zero();
    }
    Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    )
}

fn union_fragment_geometry(fragments: &[InlineFragment]) -> BoxGeometry {
    BoxGeometry {
        content_box: union_rects(fragments.iter().map(|frag| frag.geometry.content_box)),
        padding_box: union_rects(fragments.iter().map(|frag| frag.geometry.padding_box)),
        border_box: union_rects(fragments.iter().map(|frag| frag.geometry.border_box)),
        margin_box: union_rects(fragments.iter().map(|frag| frag.geometry.margin_box)),
    }
}

fn union_text_geometry(fragments: &[TextFragment]) -> BoxGeometry {
    let rect = union_rects(fragments.iter().map(|fragment| fragment.rect));
    BoxGeometry {
        content_box: rect,
        padding_box: rect,
        border_box: rect,
        margin_box: rect,
    }
}

fn resolve_path_mut<'a>(
    children: &'a mut [LayoutBox],
    path: &[usize],
) -> Option<&'a mut LayoutBox> {
    let (first, rest) = path.split_first()?;
    let child = children.get_mut(*first)?;
    if rest.is_empty() {
        Some(child)
    } else {
        resolve_path_mut(child.children_mut(), rest)
    }
}
