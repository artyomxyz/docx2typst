//! Idiomatic Typst block writer: headings, native lists, paragraphs, callout borders, and tables.

use std::collections::BTreeMap;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{
    Alignment, Block, Inline, ListInfo, NumberFormat, Paragraph, ParagraphRole, TextStyle,
};
use crate::options::Options;
use crate::writer::{RenderState, WriterState};
use crate::writer::escape::{
    fmt_alignment, fmt_border_set_stroke, fmt_number_format, fmt_pt, indent_lines, wrap_content,
};
use crate::writer::inlines::render_inlines_in;
use crate::writer::tables::render_table_in;

/// The containing flow determines which layout breaks Typst can realize.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FlowContext {
    Body,
    Columns,
    Nested,
}

#[derive(Clone, Copy)]
pub(super) enum LayoutBreak {
    Page,
    Column,
}

impl LayoutBreak {
    fn from_inline(inline: &Inline) -> Option<Self> {
        match inline {
            Inline::PageBreak => Some(Self::Page),
            Inline::ColumnBreak => Some(Self::Column),
            _ => None,
        }
    }

    pub(super) fn render(
        self,
        context: FlowContext,
        state: &mut RenderState<'_>,
        notes: &mut Vec<Diagnostic>,
    ) -> &'static str {
        let (markup, code) = match (context, self) {
            (FlowContext::Body, _) => ("#pagebreak()", None),
            (FlowContext::Columns, Self::Column) => ("#colbreak()", None),
            (FlowContext::Columns, Self::Page) => (
                "#colbreak()",
                Some(DiagnosticCode::PageBreakInColumnsAsColumnBreak),
            ),
            (FlowContext::Nested, _) => (
                "#linebreak()",
                Some(DiagnosticCode::LayoutBreakInContainerAsLineBreak),
            ),
        };
        if let Some(code) = code {
            let note = Diagnostic::new(code, None);
            state.diagnostics.record(&note);
            notes.push(note);
        }
        markup
    }
}

pub fn render_blocks(
    blocks: &[Block],
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut WriterState,
    in_container: bool,
) -> String {
    let context = if in_container {
        FlowContext::Nested
    } else {
        FlowContext::Body
    };
    render_blocks_in(blocks, doc_defaults, options, &mut state.render_state(), context)
}

pub(super) fn render_blocks_in(
    blocks: &[Block],
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
) -> String {
    render_blocks_opts(blocks, doc_defaults, options, state, context, false)
}

pub(super) fn render_blocks_lifted_align(
    blocks: &[Block],
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
) -> String {
    render_blocks_opts(blocks, doc_defaults, options, state, context, true)
}

fn render_blocks_opts(
    blocks: &[Block],
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
    suppress_horiz_align: bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut prev_visible_block: Option<&Block> = None;
    let mut i = 0;

    while i < blocks.len() {
        match &blocks[i] {
            Block::Paragraph(p) if is_visually_empty(p) => {
                // Collapse consecutive blank spacer paragraphs cleanly while preserving
                // any targeted bookmark anchors at that document position.
                let mut blank_count = 0usize;
                let mut notes = Vec::new();
                let mut anchor_tags = Vec::new();
                while i < blocks.len() {
                    if let Block::Paragraph(cand) = &blocks[i] {
                        if is_visually_empty(cand) {
                            notes.extend(cand.notes.iter().cloned());
                            if let Some(tag) = state.bookmarks.tag(cand) {
                                anchor_tags.push(tag.to_string());
                            }
                            blank_count += 1;
                            i += 1;
                            continue;
                        }
                    }
                    break;
                }
                state.diagnostics.record_all(&notes);
                let note_str = state.diagnostics.format_inline_notes(&notes, options.comments);
                if !note_str.is_empty() {
                    parts.push(note_str);
                }
                for tag in anchor_tags {
                    parts.push(format!("#metadata(none) <{tag}>"));
                }
                let suppress_spacer = prev_visible_block.is_none()
                    || i >= blocks.len()
                    || matches!(&blocks[i], Block::Paragraph(next) if next.heading_level.is_some())
                    || prev_visible_block.is_some_and(ends_with_layout_break)
                    || starts_with_layout_break(&blocks[i])
                    || (blank_count == 1
                        && prev_visible_block
                            .is_some_and(|prev| is_normal_prose(prev, state.page_is_white))
                        && is_normal_prose(&blocks[i], state.page_is_white));
                if context == FlowContext::Body && !suppress_spacer {
                    let gap = spacer_height(blank_count);
                    parts.push(format!("#v({})", fmt_pt(gap)));
                }
            }
            Block::Paragraph(Paragraph { list: Some(info), .. }) => {
                let adjacent = blocks[i..].iter().take_while(|b| list_info(b).is_some()).count();
                let (count, gap) = if adjacent == 1 && context == FlowContext::Body {
                    spaced_list_run(&blocks[i..], info)
                } else {
                    (adjacent, 0)
                };
                let list_str = render_list_run(
                    &blocks[i..i + count], doc_defaults, options, state, context, gap,
                );
                if !list_str.is_empty() {
                    parts.push(list_str);
                    prev_visible_block = Some(&blocks[i + count - 1]);
                }
                i += count;
            }
            Block::Paragraph(img_p)
                if is_image_only_paragraph(img_p, state.page_is_white)
                    && matches!(blocks.get(i + 1), Some(Block::Paragraph(cap_p)) if is_figure_caption_for_image(cap_p)) =>
            {
                let Some(Block::Paragraph(cap_p)) = blocks.get(i + 1) else { unreachable!() };
                let rendered = render_image_figure(img_p, cap_p, doc_defaults, options, state, context);
                if !rendered.is_empty() {
                    parts.push(rendered);
                    prev_visible_block = Some(&blocks[i + 1]);
                }
                i += 2;
            }
            Block::Paragraph(cap_p)
                if is_figure_caption_for_table(cap_p)
                    && matches!(blocks.get(i + 1), Some(Block::Table(t)) if !t.rows.is_empty()) =>
            {
                let Some(Block::Table(table)) = blocks.get(i + 1) else { unreachable!() };
                let rendered = render_table_figure(table, cap_p, doc_defaults, options, state, context);
                if !rendered.is_empty() {
                    parts.push(rendered);
                    prev_visible_block = Some(&blocks[i + 1]);
                }
                i += 2;
            }
            Block::Table(table) => {
                let trailing_caption = (!table.rows.is_empty())
                    .then(|| blocks.get(i + 1))
                    .flatten()
                    .and_then(|b| match b {
                        Block::Paragraph(cap_p)
                            if is_figure_caption_for_table(cap_p)
                                && !(starts_with_table_label(cap_p)
                                    && matches!(blocks.get(i + 2), Some(Block::Table(_)))) =>
                        {
                            Some(cap_p)
                        }
                        _ => None,
                    });
                if let Some(cap_p) = trailing_caption {
                    let rendered = render_table_figure(table, cap_p, doc_defaults, options, state, context);
                    if !rendered.is_empty() {
                        parts.push(rendered);
                        prev_visible_block = Some(&blocks[i + 1]);
                    }
                    i += 2;
                } else {
                    let rendered = render_table_in(table, doc_defaults, options, state);
                    if !rendered.is_empty() {
                        parts.push(rendered);
                        prev_visible_block = Some(&blocks[i]);
                    }
                    i += 1;
                }
            }
            Block::Paragraph(p) if is_quote_para(p) => {
                let run_len = 1 + blocks[i + 1..]
                    .iter()
                    .take_while(|b| {
                        matches!(b, Block::Paragraph(cand) if is_quote_para(cand) && !cand.style.page_break_before)
                    })
                    .count();
                let rendered = render_quote_group(
                    &blocks[i..i + run_len],
                    doc_defaults,
                    options,
                    state,
                    context,
                );
                if !rendered.is_empty() {
                    parts.push(rendered);
                    prev_visible_block = Some(&blocks[i + run_len - 1]);
                }
                i += run_len;
            }
            Block::Paragraph(p) if is_code_para(p) => {
                let mut raw_len = 1 + blocks[i + 1..]
                    .iter()
                    .take_while(|b| {
                        matches!(b, Block::Paragraph(cand) if is_code_para(cand) && !cand.style.page_break_before)
                    })
                    .count();
                while raw_len > 1 {
                    if matches!(&blocks[i + raw_len - 1], Block::Paragraph(cand) if is_visually_empty(cand)) {
                        raw_len -= 1;
                    } else {
                        break;
                    }
                }
                let rendered = render_code_group(&blocks[i..i + raw_len], options, state, context);
                if !rendered.is_empty() {
                    parts.push(rendered);
                    prev_visible_block = Some(&blocks[i + raw_len - 1]);
                }
                i += raw_len;
            }
            Block::Paragraph(p) => {
                if p.role == ParagraphRole::Title && p.heading_level.is_none() {
                    let rendered = render_title_paragraph(
                        p,
                        doc_defaults,
                        options,
                        state,
                        context,
                        suppress_horiz_align,
                    );
                    if !rendered.is_empty() {
                        parts.push(rendered);
                        prev_visible_block = Some(&blocks[i]);
                    }
                    i += 1;
                    continue;
                }
                if let Some(key) = callout_key(p, state.page_is_white) {
                    let run_len = blocks[i..]
                        .iter()
                        .take_while(|b| {
                            matches!(b, Block::Paragraph(cand) if callout_key(cand, state.page_is_white).as_ref() == Some(&key))
                        })
                        .count();
                    if run_len >= 2 {
                        let rendered = render_callout_group(
                            &blocks[i..i + run_len],
                            &key,
                            doc_defaults,
                            options,
                            state,
                        );
                        if !rendered.is_empty() {
                            parts.push(rendered);
                            prev_visible_block = Some(&blocks[i + run_len - 1]);
                        }
                        i += run_len;
                        continue;
                    }
                }
                let rendered = render_paragraph(
                    p,
                    doc_defaults,
                    options,
                    state,
                    context,
                    suppress_horiz_align,
                );
                if !rendered.is_empty() {
                    parts.push(rendered);
                    prev_visible_block = Some(&blocks[i]);
                }
                i += 1;
            }
        }
    }

    parts.join("\n\n")
}

#[derive(PartialEq, Eq)]
struct CalloutKey {
    stroke: Option<String>,
    fill: Option<String>,
    left_indent_10: i64,
    right_indent_10: i64,
    rtl: bool,
}

fn callout_key(p: &Paragraph, page_is_white: bool) -> Option<CalloutKey> {
    if p.heading_level.is_some()
        || p.list.is_some()
        || p.style.page_break_before
        || is_visually_empty(p)
        || p.inlines.iter().any(|i| LayoutBreak::from_inline(i).is_some())
    {
        return None;
    }
    let stroke = p.style.borders.as_ref().and_then(fmt_border_set_stroke);
    let fill = effective_paragraph_shading(p, page_is_white).map(str::to_string);
    if stroke.is_none() && fill.is_none() {
        return None;
    }
    Some(CalloutKey {
        stroke,
        fill,
        left_indent_10: (p.style.left_indent.unwrap_or(0.0).max(0.0) * 10.0).round() as i64,
        right_indent_10: (p.style.right_indent.unwrap_or(0.0).max(0.0) * 10.0).round() as i64,
        rtl: p.style.rtl,
    })
}

fn render_callout_group(
    blocks: &[Block],
    key: &CalloutKey,
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
) -> String {
    let mut notes = Vec::new();
    let mut inner_parts = Vec::new();
    let prev_bg = state.bg_is_white;
    if key.fill.is_some() {
        state.bg_is_white = false;
    }
    for block in blocks {
        let Block::Paragraph(p) = block else { continue };
        state.diagnostics.record_all(&p.notes);
        notes.extend(p.notes.iter().cloned());
        let text = render_inlines_in(
            &p.inlines,
            doc_defaults,
            &p.style,
            options,
            state,
            &mut notes,
            FlowContext::Nested,
        );
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            let marked = state.outlines.mark_item(p, trimmed);
            let mut inner = apply_paragraph_alignment(marked, p, state, false);
            if let Some(bm_tag) = state.bookmarks.tag(p) {
                inner.push_str(&format!(" <{bm_tag}>"));
            }
            inner_parts.push(inner);
        }
    }
    state.bg_is_white = prev_bg;

    let mut out_parts = Vec::new();
    let comments = state.diagnostics.format_inline_notes(&notes, options.comments);
    if !comments.is_empty() {
        out_parts.push(comments);
    }
    if !inner_parts.is_empty() {
        let mut bargs = vec!["width: 100%".to_string(), "inset: 6pt".to_string()];
        if let Some(st) = &key.stroke {
            bargs.push(format!("stroke: {st}"));
        }
        if let Some(fill) = &key.fill {
            bargs.push(format!("fill: rgb(\"#{fill}\")"));
        }
        let mut body = format!(
            "#block({})[\n{}\n]",
            bargs.join(", "),
            indent_lines(&inner_parts.join("\n\n"), 2)
        );
        let left = (key.left_indent_10 as f64) / 10.0;
        let right = (key.right_indent_10 as f64) / 10.0;
        if left > 1.0 || right > 1.0 {
            let mut pargs = Vec::new();
            if left > 1.0 {
                pargs.push(format!("left: {}", fmt_pt(left)));
            }
            if right > 1.0 {
                pargs.push(format!("right: {}", fmt_pt(right)));
            }
            body = format!("#pad({}){}", pargs.join(", "), wrap_content(&body));
        }
        if key.rtl {
            body = format!("#text(dir: rtl){}", wrap_content(&body));
        }
        out_parts.push(body);
    }
    out_parts.join("\n\n")
}

pub(super) fn effective_paragraph_shading<'a>(p: &'a Paragraph, page_is_white: bool) -> Option<&'a str> {
    p.style
        .shading
        .as_deref()
        .filter(|c| !(page_is_white && c.eq_ignore_ascii_case("FFFFFF")))
}

fn spacer_height(count: usize) -> f64 {
    (count as f64 * 10.0).min(48.0)
}

fn list_info(block: &Block) -> Option<&ListInfo> {
    match block {
        Block::Paragraph(p) => p.list.as_ref(),
        Block::Table(_) => None,
    }
}

fn is_bullet(info: &ListInfo) -> bool {
    matches!(info.format, NumberFormat::Bullet | NumberFormat::None)
}

/// Fold uniform blank paragraphs between consecutive top-level siblings into list spacing.
/// Tight/nested groups, authored breaks and paragraphs that carry notes keep their boundaries.
fn spaced_list_run(blocks: &[Block], first: &ListInfo) -> (usize, usize) {
    let simple_item = |p: &Paragraph| {
        !p.style.page_break_before && !p.inlines.is_empty()
            && !p.inlines.iter().any(|i| LayoutBreak::from_inline(i).is_some())
    };
    if first.level != 0 || !matches!(&blocks[0], Block::Paragraph(p) if simple_item(p)) {
        return (1, 0);
    }
    let mut end = 1;
    let mut gap = 0;
    let mut previous = first.counter;
    loop {
        let blanks = blocks[end..].iter().take_while(|block| {
            matches!(block, Block::Paragraph(p) if is_visually_empty(p) && p.notes.is_empty()
                && p.bookmarks.is_empty()
                && p.inlines.iter().all(|i| matches!(i, Inline::Text { .. })))
        }).count();
        if blanks == 0 || (gap != 0 && blanks != gap) {
            break;
        }
        let next = end + blanks;
        let Some(Block::Paragraph(p)) = blocks.get(next) else { break };
        let Some(item) = &p.list else { break };
        if !simple_item(p) || item.level != 0 || item.num_id != first.num_id
            || item.format != first.format || item.pattern != first.pattern
            || previous.checked_add(1) != Some(item.counter)
            || blocks.get(next + 1).and_then(list_info).is_some()
        {
            break;
        }
        previous = item.counter;
        gap = blanks;
        end = next + 1;
    }
    (end, gap)
}

pub(super) fn is_visually_empty(p: &Paragraph) -> bool {
    if p.list.is_some() || p.heading_level.is_some() || p.style.page_break_before {
        return false;
    }
    p.inlines.iter().all(|inl| match inl {
        Inline::Text { text, .. } => text.trim().is_empty(),
        Inline::LineBreak | Inline::Tab => true,
        _ => false,
    })
}

fn render_paragraph(
    p: &Paragraph,
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
    suppress_horiz_align: bool,
) -> String {
    let mut notes = p.notes.clone();
    state.diagnostics.record_all(&notes);
    let mut parts = Vec::new();
    let prev_bg = state.bg_is_white;
    if effective_paragraph_shading(p, state.page_is_white).is_some() {
        state.bg_is_white = false;
    }
    if p.style.page_break_before {
        parts.push(LayoutBreak::Page.render(context, state, &mut notes).to_string());
    }
    if let Some(level) = p.heading_level {
        // An internal break cannot split a native heading without changing its outline entry.
        let (leading, content, trailing) = boundary_breaks(&p.inlines);
        let base = state.heading_base(p);
        append_breaks(&mut parts, leading, context, state, &mut notes);
        let text = render_inlines_in(
            content, &base, &p.style, options, state, &mut notes, FlowContext::Nested,
        );
        if !text.trim().is_empty() {
            let level = level.clamp(1, 9);
            let mut heading = if p.is_toc_title {
                format!("#heading(level: {level}, outlined: false, bookmarked: true){}", wrap_content(text.trim()))
            } else {
                format!("{} {}", "=".repeat(usize::from(level)), text.trim())
            };
            let toc_tag = state.outlines.heading_tag(p);
            if let Some(tag) = toc_tag {
                heading.push_str(&format!(" <{tag}>"));
            }
            let bm_tag = state.bookmarks.tag(p);
            if bm_tag.is_some() && toc_tag.is_some() {
                // Typst overwrites an earlier label if two trailing `<label>`s are attached,
                // so emit a zero-width metadata anchor before headings that already carry a TOC tag.
                if let Some(bm) = bm_tag {
                    parts.push(format!("#metadata(none) <{bm}>"));
                }
            }
            let mut rendered_heading = match p.style.align {
                Some(align @ (Alignment::Center | Alignment::Right)) => {
                    format!("#align({}){}", fmt_alignment(align), wrap_content(&heading))
                }
                _ => heading,
            };
            if toc_tag.is_none() {
                if let Some(bm) = bm_tag {
                    rendered_heading.push_str(&format!(" <{bm}>"));
                }
            }
            parts.push(rendered_heading);
        } else if let Some(bm) = state.bookmarks.tag(p) {
            parts.push(format!("#metadata(none) <{bm}>"));
        }
        append_breaks(&mut parts, trailing, context, state, &mut notes);
    } else {
        // Split before wrapping paragraphs: layout breaks must belong to the outer flow.
        let boundary = |inline: &Inline| {
            LayoutBreak::from_inline(inline).filter(|_| context != FlowContext::Nested)
        };
        let mut first_chunk = true;
        let mut bm_tag = state.bookmarks.tag(p).map(str::to_string);
        for chunk in p.inlines.split_inclusive(|inline| boundary(inline).is_some()) {
            let after = chunk.last().and_then(boundary);
            let content = if after.is_some() { &chunk[..chunk.len() - 1] } else { chunk };
            let text = render_inlines_in(
                content, doc_defaults, &p.style, options, state, &mut notes, FlowContext::Nested,
            );
            if !text.trim().is_empty() {
                let text = if first_chunk {
                    first_chunk = false;
                    state.outlines.mark_item(p, text.trim())
                } else {
                    text.trim().to_string()
                };
                let mut wrapped = wrap_paragraph_body(text, p, state, context, suppress_horiz_align);
                if let Some(bm) = bm_tag.take() {
                    wrapped.push_str(&format!(" <{bm}>"));
                }
                parts.push(wrapped);
            }
            if let Some(layout_break) = after {
                parts.push(layout_break.render(context, state, &mut notes).to_string());
            }
        }
        if let Some(bm) = bm_tag {
            parts.push(format!("#metadata(none) <{bm}>"));
        }
    }
    state.bg_is_white = prev_bg;
    let comments = state.diagnostics.format_inline_notes(&notes, options.comments);
    if !comments.is_empty() {
        parts.insert(0, comments);
    }
    parts.join("\n\n")
}

/// Leading/trailing breaks can be moved outside a heading or list without splitting it.
fn boundary_breaks(inlines: &[Inline]) -> (&[Inline], &[Inline], &[Inline]) {
    let leading = inlines.iter()
        .take_while(|i| LayoutBreak::from_inline(i).is_some())
        .count();
    let (before, rest) = inlines.split_at(leading);
    let trailing = rest.iter().rev()
        .take_while(|i| LayoutBreak::from_inline(i).is_some())
        .count();
    let (content, after) = rest.split_at(rest.len() - trailing);
    (before, content, after)
}

fn append_breaks(
    output: &mut Vec<String>,
    breaks: &[Inline],
    context: FlowContext,
    state: &mut RenderState<'_>,
    notes: &mut Vec<Diagnostic>,
) {
    for layout_break in breaks.iter().filter_map(LayoutBreak::from_inline) {
        output.push(layout_break.render(context, state, notes).to_string());
    }
}

fn wrap_paragraph_body(
    mut body: String,
    p: &Paragraph,
    state: &RenderState<'_>,
    context: FlowContext,
    suppress_horiz_align: bool,
) -> String {
    // 1. Innermost: native `#par(...)` MUST wrap raw inline prose BEFORE `#block` or `#pad`,
    //    because in Typst 0.15 wrapping a block element (`#pad`/`#block`) inside `#par(...)`
    //    silently drops its text!
    let hanging = p.style.hanging_indent.unwrap_or(0.0);
    let first_line = p.style.first_line_indent.unwrap_or(0.0);
    let mut left = p.style.left_indent.unwrap_or(0.0);
    let mut right = p.style.right_indent.unwrap_or(0.0);
    if hanging > 1.0 {
        // Word `left` includes `hanging`; Typst `hanging-indent` indents wrapped lines relative
        // to the first line, so the outer pad is only `left - hanging`.
        left = (left - hanging).max(0.0);
    }

    let has_nested_block = body.contains("#block(");
    if !has_nested_block {
        let mut par_args = Vec::new();
        let default_align = state.default_align;
        if let Some(align) = p.style.align {
            if align != default_align {
                match align {
                    Alignment::Justify if default_align != Alignment::Justify => {
                        par_args.push("justify: true".to_string());
                    }
                    Alignment::Left if default_align == Alignment::Justify => {
                        par_args.push("justify: false".to_string());
                    }
                    _ => {}
                }
            }
        }
        if hanging > 1.0 && context != FlowContext::Nested {
            par_args.push(format!("hanging-indent: {}", fmt_pt(hanging)));
        } else if first_line > 1.0 && context != FlowContext::Nested {
            par_args.push(format!(
                "first-line-indent: (amount: {}, all: true)",
                fmt_pt(first_line)
            ));
        }
        if !par_args.is_empty() {
            body = format!("#par({}){}", par_args.join(", "), wrap_content(&body));
        }
    }

    // 2. Paragraph borders or non-trivial background shading -> clean `#block(...)` callout
    let stroke = p.style.borders.as_ref().and_then(fmt_border_set_stroke);
    let shading = effective_paragraph_shading(p, state.page_is_white);
    if stroke.is_some() || shading.is_some() {
        let mut bargs = vec!["width: 100%".to_string(), "inset: 6pt".to_string()];
        if let Some(st) = stroke {
            bargs.push(format!("stroke: {st}"));
        }
        if let Some(fill) = shading {
            bargs.push(format!("fill: rgb(\"#{fill}\")"));
        }
        body = format!("#block({})[\n{}\n]", bargs.join(", "), indent_lines(&body, 2));
    }

    // 3. Non-default indentation -> clean `#pad(...)`, stripping micro-indent noise inside
    // nested containers (e.g. table cells) and symmetric left/right padding on centered lines.
    if context == FlowContext::Nested && left <= 6.0 {
        left = 0.0;
    }
    if p.style.align == Some(Alignment::Center)
        && left > 1.0
        && right > 1.0
        && (left - right).abs() <= 1.0
    {
        left = 0.0;
        right = 0.0;
    }
    if left > 1.0 || right > 1.0 {
        let mut pargs = Vec::new();
        if left > 1.0 {
            pargs.push(format!("left: {}", fmt_pt(left)));
        }
        if right > 1.0 {
            pargs.push(format!("right: {}", fmt_pt(right)));
        }
        body = format!("#pad({}){}", pargs.join(", "), wrap_content(&body));
    }

    // 4. Outermost horizontal alignment (`#align(center | right)`) — also detect Word
    // space-padded centering (`>= 10` leading spaces before short single-line text).
    let space_centered = p.style.align.is_none()
        && !suppress_horiz_align
        && is_space_padded_center(&p.inlines);
    if space_centered {
        body = format!("#align(center){}", wrap_content(&body));
    } else if let Some(align @ (Alignment::Center | Alignment::Right)) = p.style.align {
        if align != state.default_align && !suppress_horiz_align {
            body = format!("#align({}){}", fmt_alignment(align), wrap_content(&body));
        }
    }

    // RTL direction
    if p.style.rtl {
        body = format!("#text(dir: rtl){}", wrap_content(&body));
    }

    body
}

fn is_space_padded_center(inlines: &[Inline]) -> bool {
    let mut full = String::new();
    for inl in inlines {
        match inl {
            Inline::Text { text, .. } => full.push_str(text),
            Inline::LineBreak | Inline::PageBreak | Inline::ColumnBreak | Inline::Tab => {
                return false;
            }
            _ => {}
        }
    }
    let lead_spaces = full.chars().take_while(|&c| c == ' ').count();
    let trimmed = full.trim();
    lead_spaces >= 10 && !trimmed.is_empty() && trimmed.chars().count() <= 60
}

fn apply_paragraph_alignment(
    mut body: String,
    p: &Paragraph,
    state: &RenderState<'_>,
    suppress_horiz_align: bool,
) -> String {
    let default_align = state.default_align;
    if let Some(align) = p.style.align {
        if align != default_align {
            match align {
                Alignment::Center | Alignment::Right if !suppress_horiz_align => {
                    body = format!("#align({}){}", fmt_alignment(align), wrap_content(&body));
                }
                _ => {}
            }
        }
    }
    body
}

fn render_list_run(
    items: &[Block],
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
    spacer_count: usize,
) -> String {
    let mut parts = Vec::new();
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    let mut enum_formats: BTreeMap<u8, NumberFormat> = BTreeMap::new();
    let mut custom_marker: Option<&'static str> = None;

    // Normalize indentation relative to the shallowest level in this list run so orphan
    // deep-level Word lists don't emit 8+ spaces of hanging indentation.
    let min_level = items
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => p.list.as_ref().map(|l| l.level),
            _ => None,
        })
        .min()
        .unwrap_or(0);

    for block in items {
        let Block::Paragraph(p) = block else { continue };
        let Some(info) = &p.list else { continue };
        state.diagnostics.record_all(&p.notes);
        notes.extend(p.notes.iter().cloned());

        let (leading, content, trailing) = boundary_breaks(&p.inlines);
        if p.style.page_break_before || !leading.is_empty() {
            finish_list(&mut parts, &mut lines, &mut enum_formats, &mut custom_marker);
            if p.style.page_break_before {
                parts.push(LayoutBreak::Page.render(context, state, &mut notes).to_string());
            }
            append_breaks(&mut parts, leading, context, state, &mut notes);
        }
        let text = render_inlines_in(
            content, doc_defaults, &p.style, options, state, &mut notes, FlowContext::Nested,
        );
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            let trimmed = state.outlines.mark_item(p, trimmed);
            let rel_level = info.level.saturating_sub(min_level).min(6);
            let indent = "  ".repeat(usize::from(rel_level));
            let suffix = state
                .bookmarks
                .tag(p)
                .map(|bm| format!(" <{bm}>"))
                .unwrap_or_default();
            if is_bullet(info) {
                if custom_marker.is_none() {
                    custom_marker = info.bullet_char.as_deref().and_then(semantic_list_marker);
                }
                lines.push(format!("{indent}- {trimmed}{suffix}"));
            } else {
                enum_formats.entry(rel_level).or_insert(info.format);
                // Typst continues the following items; an explicit number seeds a resumed run.
                if lines.is_empty() && (info.counter > 1 || (spacer_count != 0 && info.counter == 0)) {
                    lines.push(format!("{indent}{}. {trimmed}{suffix}", info.counter));
                } else {
                    lines.push(format!("{indent}+ {trimmed}{suffix}"));
                }
            }
        }
        if !trailing.is_empty() {
            finish_list(&mut parts, &mut lines, &mut enum_formats, &mut custom_marker);
            append_breaks(&mut parts, trailing, context, state, &mut notes);
        }
    }
    if spacer_count != 0 && !lines.is_empty() {
        let first = list_info(&items[0]).expect("a list run starts with a list item");
        let func = if is_bullet(first) { "list" } else { "enum" };
        let gap = spacer_height(spacer_count);
        let (scope, spacing) = match state.par_spacing {
            Some(par) => ("#[", fmt_pt(par + gap)),
            None => ("#context [", format!("par.spacing + {}", fmt_pt(gap))),
        };
        let mut extra = String::new();
        if func == "enum" {
            if let Some(pat) = enum_numbering_pattern(&enum_formats) {
                extra = format!("numbering: \"{pat}\", ");
            }
        } else if let Some(marker) = custom_marker {
            extra = format!("marker: [{marker}], ");
        }
        let body = indent_lines(&lines.join("\n"), 2);
        parts.push(format!("{scope}\n  #set {func}({extra}spacing: {spacing})\n{body}\n]"));
    } else {
        finish_list(&mut parts, &mut lines, &mut enum_formats, &mut custom_marker);
    }
    let comments = state.diagnostics.format_inline_notes(&notes, options.comments);
    if !comments.is_empty() {
        parts.insert(0, comments);
    }
    parts.join("\n\n")
}

fn enum_numbering_pattern(formats: &BTreeMap<u8, NumberFormat>) -> Option<String> {
    if !formats.values().any(|&f| f != NumberFormat::Decimal) {
        return None;
    }
    let max_lvl = *formats.keys().max()?;
    if max_lvl == 0 {
        let code = fmt_number_format(*formats.get(&0)?);
        return Some(format!("{code}."));
    }
    let mut pat = String::new();
    for lvl in 0..=max_lvl {
        let fmt = formats.get(&lvl).copied().unwrap_or(NumberFormat::Decimal);
        pat.push_str(fmt_number_format(fmt));
        pat.push('.');
    }
    Some(pat)
}

fn semantic_list_marker(ch: &str) -> Option<&'static str> {
    match ch {
        "☐" | "□" | "❑" | "❏" | "▢" => Some("☐"),
        "☑" | "✓" | "✔" => Some("☑"),
        _ => None,
    }
}

fn finish_list(
    parts: &mut Vec<String>,
    lines: &mut Vec<String>,
    formats: &mut BTreeMap<u8, NumberFormat>,
    custom_marker: &mut Option<&'static str>,
) {
    if lines.is_empty() {
        return;
    }
    let body = lines.join("\n");
    lines.clear();
    let pattern = enum_numbering_pattern(formats);
    formats.clear();
    let marker = custom_marker.take();
    parts.push(if let Some(pat) = pattern {
        format!("#[\n  #set enum(numbering: \"{pat}\")\n{}\n]", indent_lines(&body, 2))
    } else if let Some(m) = marker {
        format!("#[\n  #set list(marker: [{m}])\n{}\n]", indent_lines(&body, 2))
    } else {
        body
    });
}

fn is_ignorable_ws(inl: &Inline) -> bool {
    match inl {
        Inline::Text { text, .. } => text.trim().is_empty(),
        Inline::LineBreak | Inline::Tab => true,
        _ => false,
    }
}

fn starts_with_layout_break(block: &Block) -> bool {
    let Block::Paragraph(p) = block else {
        return false;
    };
    if p.style.page_break_before {
        return true;
    }
    p.inlines
        .iter()
        .find(|i| !is_ignorable_ws(i))
        .is_some_and(|i| LayoutBreak::from_inline(i).is_some())
}

fn ends_with_layout_break(block: &Block) -> bool {
    let Block::Paragraph(p) = block else {
        return false;
    };
    p.inlines
        .iter()
        .rev()
        .find(|i| !is_ignorable_ws(i))
        .is_some_and(|i| LayoutBreak::from_inline(i).is_some())
}

fn is_normal_prose(block: &Block, page_is_white: bool) -> bool {
    let Block::Paragraph(p) = block else {
        return false;
    };
    p.heading_level.is_none()
        && p.list.is_none()
        && p.role == ParagraphRole::Normal
        && !is_visually_empty(p)
        && !is_image_only_paragraph(p, page_is_white)
        && callout_key(p, page_is_white).is_none()
}

fn is_image_only_paragraph(p: &Paragraph, page_is_white: bool) -> bool {
    p.heading_level.is_none()
        && p.list.is_none()
        && p.role == ParagraphRole::Normal
        && !p.style.page_break_before
        && callout_key(p, page_is_white).is_none()
        && p.inlines
            .iter()
            .filter(|i| matches!(i, Inline::Image { .. }))
            .count()
            == 1
        && p.inlines
            .iter()
            .all(|i| matches!(i, Inline::Image { .. }) || is_ignorable_ws(i))
}

fn collect_plain_text(inlines: &[Inline], out: &mut String) {
    for inl in inlines {
        match inl {
            Inline::Text { text, .. } => out.push_str(text),
            Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
                collect_plain_text(children, out);
            }
            Inline::LineBreak | Inline::Tab => out.push(' '),
            _ => {}
        }
    }
}

fn caption_plain_text(p: &Paragraph) -> String {
    let mut out = String::new();
    collect_plain_text(&p.inlines, &mut out);
    out
}

fn is_caption_eligible_para(p: &Paragraph) -> bool {
    p.heading_level.is_none()
        && p.list.is_none()
        && !p.style.page_break_before
        && !p.inlines.iter().any(|i| LayoutBreak::from_inline(i).is_some())
        && !caption_plain_text(p).trim().is_empty()
}

fn match_caption_prefix(text: &str, expect_table: bool) -> Option<usize> {
    let lead_ws = text.len() - text.trim_start().len();
    let rest = &text[lead_ws..];
    let lower = rest.to_ascii_lowercase();
    let keywords: &[&str] = if expect_table {
        &["table"]
    } else {
        &["figure", "fig.", "fig"]
    };
    let kw_len = keywords.iter().find_map(|kw| {
        if lower.starts_with(kw) {
            let after = &rest[kw.len()..];
            if after.chars().next().is_some_and(char::is_whitespace) {
                return Some(kw.len());
            }
        }
        None
    })?;
    let mut pos = lead_ws + kw_len;
    let bytes = text.as_bytes();
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let num_start = pos;
    if pos >= bytes.len() || !bytes[pos].is_ascii_digit() {
        return None;
    }
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    while pos + 1 < bytes.len() && bytes[pos] == b'.' && bytes[pos + 1].is_ascii_digit() {
        pos += 1;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
    }
    if pos == num_start {
        return None;
    }
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if pos >= bytes.len() || !matches!(bytes[pos], b':' | b'.') {
        return None;
    }
    pos += 1;
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if text[pos..].trim().is_empty() {
        return None;
    }
    Some(pos)
}

fn is_figure_caption_for_image(p: &Paragraph) -> bool {
    if !is_caption_eligible_para(p) {
        return false;
    }
    let txt = caption_plain_text(p);
    if p.role == ParagraphRole::Caption {
        return match_caption_prefix(&txt, true).is_none();
    }
    txt.trim().len() <= 240 && match_caption_prefix(&txt, false).is_some()
}

fn is_figure_caption_for_table(p: &Paragraph) -> bool {
    if !is_caption_eligible_para(p) {
        return false;
    }
    let txt = caption_plain_text(p);
    if p.role == ParagraphRole::Caption {
        return match_caption_prefix(&txt, false).is_none();
    }
    txt.trim().len() <= 240 && match_caption_prefix(&txt, true).is_some()
}

fn starts_with_table_label(p: &Paragraph) -> bool {
    let txt = caption_plain_text(p);
    match_caption_prefix(&txt, true).is_some()
}

fn strip_caption_prefix_inlines(inlines: &[Inline], expect_table: bool) -> Vec<Inline> {
    let mut leading = String::new();
    for inl in inlines {
        if let Inline::Text { text, .. } = inl {
            leading.push_str(text);
        } else {
            break;
        }
    }
    let Some(mut to_strip) = match_caption_prefix(&leading, expect_table) else {
        return inlines.to_vec();
    };
    let mut out = Vec::with_capacity(inlines.len());
    for inl in inlines {
        if to_strip > 0 {
            if let Inline::Text { text, style } = inl {
                if text.len() <= to_strip {
                    to_strip -= text.len();
                    continue;
                } else {
                    out.push(Inline::Text {
                        text: text[to_strip..].to_string(),
                        style: style.clone(),
                    });
                    to_strip = 0;
                    continue;
                }
            }
        }
        out.push(inl.clone());
    }
    out
}

fn split_leading_comment_lines(rendered: &str) -> (Vec<&str>, &str) {
    let mut comments = Vec::new();
    let mut rest = rendered;
    while rest.starts_with("//") {
        if let Some((line, tail)) = rest.split_once('\n') {
            comments.push(line);
            rest = tail.trim_start_matches('\n');
        } else {
            comments.push(rest);
            rest = "";
            break;
        }
    }
    (comments, rest.trim())
}

fn render_image_figure(
    img_p: &Paragraph,
    cap_p: &Paragraph,
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
) -> String {
    let mut notes = img_p.notes.clone();
    notes.extend(cap_p.notes.iter().cloned());
    state.diagnostics.record_all(&notes);

    let mut parts = Vec::new();
    if img_p.style.page_break_before {
        parts.push(LayoutBreak::Page.render(context, state, &mut notes).to_string());
    }

    let img_inlines: Vec<Inline> = img_p
        .inlines
        .iter()
        .filter(|i| matches!(i, Inline::Image { .. }))
        .cloned()
        .collect();
    let img_rendered = render_inlines_in(
        &img_inlines,
        doc_defaults,
        &img_p.style,
        options,
        state,
        &mut notes,
        FlowContext::Nested,
    );
    let cap_inlines = strip_caption_prefix_inlines(&cap_p.inlines, false);
    let cap_rendered = render_inlines_in(
        &cap_inlines,
        doc_defaults,
        &cap_p.style,
        options,
        state,
        &mut notes,
        FlowContext::Nested,
    );

    let comments = state.diagnostics.format_inline_notes(&notes, options.comments);
    if !comments.is_empty() {
        parts.push(comments);
    }

    let img_expr = img_rendered.trim().strip_prefix('#').unwrap_or(img_rendered.trim());
    let cap_trimmed = cap_rendered.trim();
    let mut fig = if cap_trimmed.is_empty() {
        format!("#figure(\n{}\n)", indent_lines(img_expr, 2))
    } else {
        format!(
            "#figure(\n{},\n  caption: {},\n)",
            indent_lines(img_expr, 2),
            wrap_content(cap_trimmed)
        )
    };

    let img_bm = state.bookmarks.tag(img_p).map(str::to_string);
    let cap_bm = state.bookmarks.tag(cap_p).map(str::to_string);
    match (img_bm, cap_bm) {
        (Some(a), Some(b)) if a != b => {
            parts.push(format!("#metadata(none) <{a}>"));
            fig.push_str(&format!(" <{b}>"));
        }
        (Some(tag), _) | (None, Some(tag)) => {
            fig.push_str(&format!(" <{tag}>"));
        }
        (None, None) => {}
    }

    parts.push(fig);
    parts.join("\n\n")
}

fn render_table_figure(
    table: &crate::model::Table,
    cap_p: &Paragraph,
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
) -> String {
    let mut cap_notes = cap_p.notes.clone();
    state.diagnostics.record_all(&cap_notes);

    let mut parts = Vec::new();
    if cap_p.style.page_break_before {
        parts.push(LayoutBreak::Page.render(context, state, &mut cap_notes).to_string());
    }

    let table_rendered = render_table_in(table, doc_defaults, options, state);
    let (table_comments, table_body) = split_leading_comment_lines(&table_rendered);
    let cap_inlines = strip_caption_prefix_inlines(&cap_p.inlines, true);
    let cap_rendered = render_inlines_in(
        &cap_inlines,
        doc_defaults,
        &cap_p.style,
        options,
        state,
        &mut cap_notes,
        FlowContext::Nested,
    );

    let cap_comments = state.diagnostics.format_inline_notes(&cap_notes, options.comments);
    if !cap_comments.is_empty() {
        parts.push(cap_comments);
    }
    if !table_comments.is_empty() {
        parts.push(table_comments.join("\n"));
    }

    if table_body.is_empty() {
        return parts.join("\n\n");
    }

    let needs_explicit_kind = !table_body.starts_with("#table(");
    let body_expr = table_body.strip_prefix('#').unwrap_or(table_body);
    let cap_trimmed = cap_rendered.trim();
    let mut fig_args = Vec::new();
    if needs_explicit_kind {
        fig_args.push("  kind: table".to_string());
    }
    fig_args.push(indent_lines(body_expr, 2));
    if !cap_trimmed.is_empty() {
        fig_args.push(format!("  caption: {}", wrap_content(cap_trimmed)));
    }
    let mut fig = format!("#figure(\n{},\n)", fig_args.join(",\n"));
    if let Some(bm) = state.bookmarks.tag(cap_p) {
        fig.push_str(&format!(" <{bm}>"));
    }
    parts.push(fig);
    parts.join("\n\n")
}

fn is_quote_para(p: &Paragraph) -> bool {
    p.role == ParagraphRole::Quote
        && p.heading_level.is_none()
        && p.list.is_none()
        && !is_visually_empty(p)
        && !p.inlines.iter().any(|i| LayoutBreak::from_inline(i).is_some())
}

fn render_quote_group(
    blocks: &[Block],
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
) -> String {
    let mut notes = Vec::new();
    let mut parts = Vec::new();
    if let Some(Block::Paragraph(first)) = blocks.first() {
        if first.style.page_break_before {
            parts.push(LayoutBreak::Page.render(context, state, &mut notes).to_string());
        }
    }

    let mut inner_paras = Vec::new();
    let mut single_bm = None;
    for (idx, block) in blocks.iter().enumerate() {
        let Block::Paragraph(p) = block else { continue };
        state.diagnostics.record_all(&p.notes);
        notes.extend(p.notes.iter().cloned());
        let text = render_inlines_in(
            &p.inlines,
            doc_defaults,
            &p.style,
            options,
            state,
            &mut notes,
            FlowContext::Nested,
        );
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            let marked = state.outlines.mark_item(p, trimmed);
            if blocks.len() == 1 && idx == 0 {
                single_bm = state.bookmarks.tag(p).map(str::to_string);
                inner_paras.push(marked);
            } else if let Some(bm) = state.bookmarks.tag(p) {
                inner_paras.push(format!("#metadata(none) <{bm}>\n{marked}"));
            } else {
                inner_paras.push(marked);
            }
        }
    }

    let comments = state.diagnostics.format_inline_notes(&notes, options.comments);
    if !comments.is_empty() {
        parts.push(comments);
    }
    if !inner_paras.is_empty() {
        let mut q = format!(
            "#quote(block: true)[\n{}\n]",
            indent_lines(&inner_paras.join("\n\n"), 2)
        );
        if let Some(bm) = single_bm {
            q.push_str(&format!(" <{bm}>"));
        }
        parts.push(q);
    }
    parts.join("\n\n")
}

fn is_code_inline(inl: &Inline) -> bool {
    match inl {
        Inline::Text { .. } | Inline::LineBreak | Inline::Tab | Inline::Math { .. } => true,
        Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
            children.iter().all(is_code_inline)
        }
        _ => false,
    }
}

fn is_code_para(p: &Paragraph) -> bool {
    p.role == ParagraphRole::Code
        && p.heading_level.is_none()
        && p.list.is_none()
        && !p.inlines.iter().any(|i| LayoutBreak::from_inline(i).is_some())
        && p.inlines.iter().all(is_code_inline)
}

fn collect_code_inlines(inlines: &[Inline], out: &mut String) {
    for inl in inlines {
        match inl {
            Inline::Text { text, .. } => out.push_str(text),
            Inline::LineBreak => out.push('\n'),
            Inline::Tab => out.push_str("    "),
            Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
                collect_code_inlines(children, out);
            }
            Inline::Math { body, .. } => out.push_str(body),
            _ => {}
        }
    }
}

fn max_consecutive_backticks(s: &str) -> usize {
    let mut best = 0usize;
    let mut cur = 0usize;
    for ch in s.chars() {
        if ch == '`' {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

fn render_code_group(
    blocks: &[Block],
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
) -> String {
    let mut notes = Vec::new();
    let mut parts = Vec::new();
    if let Some(Block::Paragraph(first)) = blocks.first() {
        if first.style.page_break_before {
            parts.push(LayoutBreak::Page.render(context, state, &mut notes).to_string());
        }
    }

    let mut lines = Vec::new();
    let mut bm_tags = Vec::new();
    for block in blocks {
        let Block::Paragraph(p) = block else { continue };
        state.diagnostics.record_all(&p.notes);
        notes.extend(p.notes.iter().cloned());
        if let Some(bm) = state.bookmarks.tag(p) {
            bm_tags.push(bm.to_string());
        }
        let mut line = String::new();
        collect_code_inlines(&p.inlines, &mut line);
        lines.push(line);
    }

    let comments = state.diagnostics.format_inline_notes(&notes, options.comments);
    if !comments.is_empty() {
        parts.push(comments);
    }
    for bm in bm_tags {
        parts.push(format!("#metadata(none) <{bm}>"));
    }

    let code = lines.join("\n");
    if !code.trim().is_empty() {
        let fence = "`".repeat((max_consecutive_backticks(&code) + 1).max(3));
        let trimmed_end = code.trim_end_matches('\n');
        parts.push(format!("{fence}\n{trimmed_end}\n{fence}"));
    }
    parts.join("\n\n")
}

fn render_title_paragraph(
    p: &Paragraph,
    doc_defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    context: FlowContext,
    suppress_horiz_align: bool,
) -> String {
    let mut notes = p.notes.clone();
    state.diagnostics.record_all(&notes);
    let mut parts = Vec::new();
    if p.style.page_break_before {
        parts.push(LayoutBreak::Page.render(context, state, &mut notes).to_string());
    }
    let prev_bg = state.bg_is_white;
    if effective_paragraph_shading(p, state.page_is_white).is_some() {
        state.bg_is_white = false;
    }
    let text = render_inlines_in(
        &p.inlines,
        doc_defaults,
        &p.style,
        options,
        state,
        &mut notes,
        FlowContext::Nested,
    );
    state.bg_is_white = prev_bg;

    let comments = state.diagnostics.format_inline_notes(&notes, options.comments);
    if !comments.is_empty() {
        parts.push(comments);
    }

    let trimmed = text.trim();
    if !trimmed.is_empty() {
        let marked = state.outlines.mark_item(p, trimmed);
        let title = format!("#title{}", wrap_content(&marked));
        let mut wrapped = apply_paragraph_alignment(title, p, state, suppress_horiz_align);
        if let Some(bm) = state.bookmarks.tag(p) {
            wrapped.push_str(&format!(" <{bm}>"));
        }
        parts.push(wrapped);
    } else if let Some(bm) = state.bookmarks.tag(p) {
        parts.push(format!("#metadata(none) <{bm}>"));
    }

    parts.join("\n\n")
}
