//! Idiomatic Typst inline run, link, image, footnote, and tab serialization.

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{
    Alignment, Block, Inline, ParagraphStyle, TabAlign, TabLeader, TabStop, TextStyle,
    VerticalScript,
};
use crate::options::Options;
use crate::writer::{RenderState, WriterState};
use crate::writer::story_text::StoryText;
use crate::writer::blocks::{FlowContext, LayoutBreak, render_blocks_in};
use crate::writer::escape::{escape_typst, escape_typst_at, fmt_border, fmt_pt, quote_str, wrap_content};

/// Render a slice of inlines inside a paragraph whose effective base style is `base_style`.
pub fn render_inlines(
    inlines: &[Inline],
    base_style: &TextStyle,
    par_style: &ParagraphStyle,
    options: &Options,
    state: &mut WriterState,
    extra_notes: &mut Vec<Diagnostic>,
    in_container: bool,
) -> String {
    let context = if in_container { FlowContext::Nested } else { FlowContext::Body };
    render_inlines_in(inlines, base_style, par_style, options, &mut state.render_state(), extra_notes, context)
}

pub(super) fn render_inlines_in(
    inlines: &[Inline],
    base_style: &TextStyle,
    par_style: &ParagraphStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    extra_notes: &mut Vec<Diagnostic>,
    context: FlowContext,
) -> String {
    // Trim trailing manual line breaks (would escape `]`), invisible trailing tabs
    // (preserving tabs when the paragraph has a visible tab leader like dot fill-in lines),
    // and unstyled trailing whitespace runs.
    let has_leader_stop = par_style
        .tabs
        .iter()
        .any(|t| !matches!(t.align, TabAlign::Clear | TabAlign::Bar) && t.leader != TabLeader::None);
    let mut inlines = inlines;
    while let Some((last, rest)) = inlines.split_last() {
        let is_trailing_void = match last {
            Inline::LineBreak => true,
            Inline::Tab => !has_leader_stop,
            Inline::Text { text, style } => {
                text.trim().is_empty()
                    && style.underline != Some(true)
                    && style.highlight.is_none()
            }
            _ => false,
        };
        if is_trailing_void {
            inlines = rest;
        } else {
            break;
        }
    }
    let tab_runs = count_tab_runs(inlines);
    let mut active_stops: Vec<&TabStop> = par_style
        .tabs
        .iter()
        .filter(|t| !matches!(t.align, TabAlign::Clear | TabAlign::Bar))
        .collect();
    active_stops.sort_by(|a, b| a.position.total_cmp(&b.position));
    let last_stop = active_stops.last().copied();
    let has_right_stop = last_stop.is_some_and(|t| t.align == TabAlign::Right);
    let has_center_and_right =
        has_right_stop && active_stops.iter().any(|t| t.align == TabAlign::Center);
    let active_stops_first_center =
        active_stops.first().is_some_and(|t| t.align == TabAlign::Center);
    let leading_center_tab = tab_runs == 1
        && active_stops_first_center
        && matches!(inlines.first(), Some(Inline::Tab));
    let mut tab_run_idx = 0usize;
    let mut emitted_multi_tab_note = false;
    let bg_is_white = state.bg_is_white;

    // Collect rendered pieces paired with whether the piece ends in a `#...` code expression
    // (which needs a `;` terminator if the immediately following piece starts with `(`, `[`, or `.`).
    let mut pieces: Vec<(String, bool)> = Vec::with_capacity(inlines.len());

    let mut line_start = true;
    let mut idx = 0usize;
    while idx < inlines.len() {
        let first_new_piece = pieces.len();
        match &inlines[idx] {
            Inline::Text { text, style } => {
                let prev_alnum = idx > 0 && ends_with_alnum(&inlines[idx - 1]);
                let prev_slash = idx > 0 && ends_with_slash(&inlines[idx - 1]);
                let format = RunFormatting::relative_to_text(text, style, base_style, bg_is_white);
                let outer = format.without_vertical();
                let can_nest_vertical = outer != RunFormatting::default();

                let mut segments: Vec<(String, Option<VerticalScript>)> =
                    vec![(text.clone(), format.vertical)];

                while let Some(Inline::Text { text: next_text, style: next_style }) = inlines.get(idx + 1) {
                    let next_fmt = RunFormatting::relative_to_text(next_text, next_style, base_style, bg_is_white);
                    if next_fmt == format && segments.len() == 1 {
                        segments[0].0.push_str(next_text);
                        idx += 1;
                    } else if can_nest_vertical && next_fmt.without_vertical() == outer {
                        if segments.last().is_some_and(|(_, v)| *v == next_fmt.vertical) {
                            segments.last_mut().unwrap().0.push_str(next_text);
                        } else {
                            segments.push((next_text.clone(), next_fmt.vertical));
                        }
                        idx += 1;
                    } else if (is_style_neutral_space(next_text, &next_fmt)
                        && !outer.underline
                        && outer.highlight.is_none()
                        || is_punct_lang_bridge(next_text, &next_fmt, &format))
                        && has_matching_text_after(inlines, idx + 2, base_style, bg_is_white, &format, &outer, can_nest_vertical)
                    {
                        if segments.last().is_some_and(|(_, v)| v.is_none()) {
                            segments.last_mut().unwrap().0.push_str(next_text);
                        } else {
                            segments.push((next_text.clone(), None));
                        }
                        idx += 1;
                    } else {
                        break;
                    }
                }
                let next = inlines.get(idx + 1);
                let (rendered, ends_code) = if segments.len() == 1 {
                    render_text_run(
                        &segments[0].0,
                        &format,
                        line_start,
                        prev_alnum || next.is_some_and(starts_with_alnum),
                        prev_slash || next.is_some_and(starts_with_slash),
                        &mut state.story_text,
                    )
                } else {
                    render_grouped_text_runs(
                        &segments,
                        &outer,
                        line_start,
                        prev_alnum || next.is_some_and(starts_with_alnum),
                        prev_slash || next.is_some_and(starts_with_slash),
                        &mut state.story_text,
                    )
                };
                if !rendered.is_empty() {
                    pieces.push((rendered, ends_code));
                }
            }
            Inline::LineBreak => pieces.push((" \\\n".to_string(), false)),
            Inline::PageBreak => {
                let markup = LayoutBreak::Page.render(context, state, extra_notes);
                pieces.push((markup.to_string(), true));
            }
            Inline::ColumnBreak => {
                let markup = LayoutBreak::Column.render(context, state, extra_notes);
                pieces.push((markup.to_string(), true));
            }
            Inline::Tab => {
                // Coalesce consecutive tabs into a single spacing/leader call
                let mut run_len = 1usize;
                while idx + run_len < inlines.len()
                    && matches!(inlines[idx + run_len], Inline::Tab)
                {
                    run_len += 1;
                }
                idx += run_len - 1;
                let this_run = tab_run_idx;
                tab_run_idx += 1;

                let is_last_run = this_run + 1 == tab_runs;
                if leading_center_tab {
                    let leader = active_stops
                        .first()
                        .map(|s| s.leader)
                        .unwrap_or(TabLeader::None);
                    pieces.push((tab_flex_markup(leader).to_string(), true));
                } else if tab_runs == 1 && has_right_stop {
                    let leader = last_stop.map(|s| s.leader).unwrap_or(TabLeader::None);
                    pieces.push((tab_flex_markup(leader).to_string(), true));
                } else if tab_runs == 2 && has_center_and_right {
                    let leader = active_stops
                        .get(this_run)
                        .map(|s| s.leader)
                        .unwrap_or(TabLeader::None);
                    pieces.push((tab_flex_markup(leader).to_string(), true));
                } else if tab_runs >= 2 && is_last_run && has_right_stop {
                    let leader = last_stop.map(|s| s.leader).unwrap_or(TabLeader::None);
                    pieces.push((tab_flex_markup(leader).to_string(), true));
                } else if tab_runs == 1 {
                    let leader = active_stops
                        .first()
                        .map(|s| s.leader)
                        .unwrap_or(TabLeader::None);
                    if leader != TabLeader::None {
                        pieces.push((tab_flex_markup(leader).to_string(), true));
                    } else {
                        let ems = (run_len * 2).min(24);
                        pieces.push((format!("#h({ems}em)"), true));
                    }
                } else {
                    let simple_two_stop_right =
                        tab_runs == 2 && has_right_stop && active_stops.len() <= 2;
                    if !simple_two_stop_right && !emitted_multi_tab_note {
                        let d = Diagnostic::new(DiagnosticCode::MultiStopTabApproximated, None);
                        state.diagnostics.record(&d);
                        extra_notes.push(d);
                        emitted_multi_tab_note = true;
                    }
                    let leader = active_stops
                        .get(this_run)
                        .map(|s| s.leader)
                        .unwrap_or(TabLeader::None);
                    if leader != TabLeader::None {
                        pieces.push((tab_flex_markup(leader).to_string(), true));
                    } else {
                        let ems = (run_len * 2).min(24);
                        pieces.push((format!("#h({ems}em)"), true));
                    }
                }
            }
            Inline::Link { target, children } => {
                let cleaned_children = strip_hyperlink_defaults(children, base_style);
                let clean_target = target.trim();
                let inner = render_inlines_in(
                    &cleaned_children,
                    base_style,
                    par_style,
                    options,
                    state,
                    extra_notes,
                    FlowContext::Nested,
                );
                if !inner.is_empty() {
                    if clean_target.is_empty() {
                        pieces.push((inner, false));
                    } else if is_bare_url_link(clean_target, &cleaned_children, base_style, bg_is_white) {
                        pieces.push((format!("#link({})", quote_str(clean_target)), true));
                    } else {
                        pieces.push((
                            format!("#link({}){}", quote_str(clean_target), wrap_content(&inner)),
                            true,
                        ));
                    }
                }
            }
            Inline::InternalLink { anchor, children } => {
                let cleaned_children = strip_hyperlink_defaults(children, base_style);
                let inner = render_inlines_in(
                    &cleaned_children,
                    base_style,
                    par_style,
                    options,
                    state,
                    extra_notes,
                    FlowContext::Nested,
                );
                if !inner.is_empty() {
                    if let Some(label) = state.bookmarks.resolve(anchor) {
                        pieces.push((
                            format!("#link(<{label}>){}", wrap_content(&inner)),
                            true,
                        ));
                    } else {
                        let d = Diagnostic::new(
                            DiagnosticCode::InternalOrUnsupportedLinkAsText,
                            Some(anchor.clone()),
                        );
                        state.diagnostics.record(&d);
                        extra_notes.push(d);
                        pieces.push((inner, false));
                    }
                }
            }
            Inline::Math { body, display } => {
                let rendered = if *display {
                    format!("$ {body} $")
                } else {
                    format!("${body}$")
                };
                pieces.push((rendered, false));
            }
            Inline::Image {
                asset_name,
                width,
                height,
                alt,
                ..
            } => {
                let path = if options.asset_dir.is_empty() {
                    asset_name.clone()
                } else {
                    format!("{}/{asset_name}", options.asset_dir.trim_end_matches('/'))
                };
                let mut args = vec![quote_str(&path)];
                if let Some(w) = width {
                    args.push(format!("width: {}", fmt_pt(*w)));
                } else if let Some(h) = height {
                    args.push(format!("height: {}", fmt_pt(*h)));
                }
                if let Some(a) = alt {
                    args.push(format!("alt: {}", quote_str(a)));
                }
                pieces.push((format!("#image({})", args.join(", ")), true));
            }
            Inline::Footnote { blocks, .. } => {
                let (cleaned_blocks, fn_base) = clean_footnote_blocks(blocks, base_style);
                let body = render_blocks_in(&cleaned_blocks, &fn_base, options, state, FlowContext::Nested);
                let trimmed = body.trim();
                if !trimmed.is_empty() {
                    pieces.push((format!("#footnote{}", wrap_content(trimmed)), true));
                }
            }
            Inline::EndnoteRef { number, custom_mark } => {
                let label = custom_mark
                    .as_deref()
                    .map(escape_typst)
                    .unwrap_or_else(|| number.to_string());
                pieces.push((format!("#link(<endnote-{number}>)[#super[{label}]]"), true));
            }
            Inline::TableOfContents(spec) => pieces.push((state.outlines.render(spec), true)),
            Inline::PageNumber => {
                pieces.push(("#context counter(page).display()".to_string(), true));
            }
            Inline::TotalPages => {
                pieces.push(("#context counter(page).final().first()".to_string(), true));
            }
            Inline::Checkbox { checked } => {
                pieces.push((if *checked { "☑" } else { "☐" }.to_string(), false));
            }
            Inline::TextBox {
                blocks,
                width,
                fill,
                stroke,
            } => {
                let prev_bg = state.bg_is_white;
                if fill.as_deref().is_some_and(|f| !f.eq_ignore_ascii_case("FFFFFF")) {
                    state.bg_is_white = false;
                }
                let body = render_blocks_in(blocks, base_style, options, state, FlowContext::Nested);
                state.bg_is_white = prev_bg;
                let trimmed = body.trim();
                if !trimmed.is_empty() {
                    let mut args = vec!["inset: 6pt".to_string()];
                    if let Some(w) = width {
                        if *w > 520.0 {
                            args.push("width: 100%".to_string());
                        } else {
                            args.push(format!("width: {}", fmt_pt(*w)));
                        }
                    }
                    let eff_fill = fill
                        .as_deref()
                        .filter(|f| !(state.page_is_white && f.eq_ignore_ascii_case("FFFFFF")));
                    if let Some(f) = eff_fill {
                        args.push(format!("fill: rgb(\"#{f}\")"));
                    }
                    if let Some(s) = stroke {
                        args.push(format!("stroke: {}", fmt_border(s)));
                    } else if eff_fill.is_none() {
                        args.push("stroke: 0.5pt".to_string());
                    }
                    pieces.push((
                        format!("\n#block({}){}\n", args.join(", "), wrap_content(trimmed)),
                        false,
                    ));
                }
            }
            Inline::Unsupported(diag) => {
                state.diagnostics.record(diag);
                extra_notes.push(diag.clone());
            }
        }
        for (piece, _) in &pieces[first_new_piece..] {
            line_start = match piece.rsplit_once('\n') {
                Some((_, last_line)) => last_line.trim().is_empty(),
                None => line_start && piece.trim().is_empty(),
            };
        }
        idx += 1;
    }

    // Strip any trailing `#h(...)` horizontal spacing pieces that became trailing
    // after skipped/empty items (e.g. omitted unsupported inline after a tab).
    while let Some((last, _)) = pieces.last() {
        if last.trim().is_empty() || last.starts_with("#h(") {
            pieces.pop();
        } else {
            break;
        }
    }

    if leading_center_tab {
        pieces.push(("#h(1fr)".to_string(), true));
    }

    let mut out = String::new();
    for i in 0..pieces.len() {
        let (ref text, ends_code) = pieces[i];
        out.push_str(text);
        if ends_code {
            if let Some((next_text, _)) = pieces.get(i + 1) {
                if next_text
                    .chars()
                    .next()
                    .is_some_and(|c| matches!(c, '(' | '[' | '.'))
                {
                    out.push(';');
                }
            }
        }
    }
    out
}

fn count_tab_runs(inlines: &[Inline]) -> usize {
    let mut runs = 0usize;
    let mut in_tab = false;
    for inline in inlines {
        if matches!(inline, Inline::Tab) {
            if !in_tab {
                runs += 1;
                in_tab = true;
            }
        } else {
            in_tab = false;
        }
    }
    runs
}

fn tab_flex_markup(leader: TabLeader) -> &'static str {
    match leader {
        TabLeader::None => "#h(1fr)",
        TabLeader::Dot => "#box(width: 1fr, repeat[.])",
        TabLeader::Hyphen => "#box(width: 1fr, repeat[-])",
        TabLeader::Underscore => "#box(width: 1fr, repeat[\\_])",
    }
}

fn is_style_neutral_space(text: &str, format: &RunFormatting<'_>) -> bool {
    !text.is_empty()
        && text.chars().all(|c| c == ' ' || c == '\u{00A0}')
        && !format.underline
        && format.highlight.is_none()
}

fn is_punct_lang_bridge(text: &str, next_fmt: &RunFormatting<'_>, format: &RunFormatting<'_>) -> bool {
    !text.is_empty()
        && !text.chars().any(char::is_alphabetic)
        && next_fmt.with_lang(format.lang) == *format
}

fn should_suppress_lang(text: &str) -> bool {
    if !text.chars().any(char::is_alphabetic) {
        return true;
    }
    let trimmed = text.trim();
    trimmed.is_ascii()
        && trimmed.chars().filter(|c| c.is_ascii_alphabetic()).count() <= 3
        && trimmed.chars().count() <= 4
}

fn is_default_hyperlink_color(hex: &str) -> bool {
    matches!(
        hex.to_ascii_uppercase().as_str(),
        "0000FF" | "0563C1" | "1155CC" | "4275BD" | "800080" | "0066CC" | "0000EE"
    )
}

fn strip_hyperlink_defaults(inlines: &[Inline], base_style: &TextStyle) -> Vec<Inline> {
    inlines
        .iter()
        .map(|inl| match inl {
            Inline::Text { text, style } => {
                let mut clean = style.clone();
                if clean.underline == Some(true) && base_style.underline != Some(true) {
                    clean.underline = base_style.underline;
                }
                if clean
                    .color
                    .as_deref()
                    .is_some_and(|c| is_default_hyperlink_color(c) && base_style.color.as_deref() != Some(c))
                {
                    clean.color = base_style.color.clone();
                }
                if text.is_ascii() && clean.lang.as_deref() != base_style.lang.as_deref() {
                    clean.lang = base_style.lang.clone();
                }
                Inline::Text {
                    text: text.clone(),
                    style: clean,
                }
            }
            Inline::Link { target, children } => Inline::Link {
                target: target.clone(),
                children: strip_hyperlink_defaults(children, base_style),
            },
            Inline::InternalLink { anchor, children } => Inline::InternalLink {
                anchor: anchor.clone(),
                children: strip_hyperlink_defaults(children, base_style),
            },
            other => other.clone(),
        })
        .collect()
}

fn is_bare_url_link(
    target: &str,
    children: &[Inline],
    base_style: &TextStyle,
    bg_is_white: bool,
) -> bool {
    if !(target.starts_with("http://") || target.starts_with("https://")) {
        return false;
    }
    let mut label = String::new();
    for inl in children {
        let Inline::Text { text, style } = inl else {
            return false;
        };
        if RunFormatting::relative_to_text(text, style, base_style, bg_is_white)
            != RunFormatting::default()
        {
            return false;
        }
        label.push_str(text);
    }
    let clean_label = label.trim().trim_end_matches('/');
    let clean_target = target.trim().trim_end_matches('/');
    !clean_label.is_empty() && clean_label == clean_target
}

fn clean_footnote_blocks(blocks: &[Block], base_style: &TextStyle) -> (Vec<Block>, TextStyle) {
    let mut cleaned = blocks.to_vec();
    let mut uniform_size: Option<Option<f64>> = None;

    for block in &mut cleaned {
        let Block::Paragraph(p) = block else {
            continue;
        };
        // Strip leading tab/whitespace indent marker emitted by Word's Footnote Text style.
        let mut idx = 0usize;
        let mut saw_tab = false;
        while idx < p.inlines.len() {
            match &p.inlines[idx] {
                Inline::Tab => {
                    saw_tab = true;
                    idx += 1;
                }
                Inline::Text { text, style }
                    if text.trim().is_empty()
                        && style.underline != Some(true)
                        && style.highlight.is_none() =>
                {
                    idx += 1;
                }
                _ => break,
            }
        }
        if saw_tab && idx > 0 {
            p.inlines.drain(..idx);
        }
        p.style.left_indent = None;
        p.style.right_indent = None;
        if matches!(p.style.align, Some(Alignment::Left | Alignment::Justify)) {
            p.style.align = None;
        }
        for inl in &p.inlines {
            if let Inline::Text { text, style } = inl {
                if !text.trim().is_empty() {
                    match uniform_size {
                        None => uniform_size = Some(style.size),
                        Some(prev) if prev != style.size => uniform_size = Some(None),
                        _ => {}
                    }
                }
            }
        }
    }

    let mut fn_base = base_style.clone();
    if let Some(Some(sz)) = uniform_size {
        if sz >= 6.0 && sz <= base_style.size.unwrap_or(12.0) {
            fn_base.size = Some(sz);
        }
    }
    (cleaned, fn_base)
}

fn has_matching_text_after(
    inlines: &[Inline],
    start: usize,
    base_style: &TextStyle,
    bg_is_white: bool,
    format: &RunFormatting<'_>,
    outer: &RunFormatting<'_>,
    can_nest_vertical: bool,
) -> bool {
    for inline in &inlines[start..] {
        let Inline::Text { text, style } = inline else {
            return false;
        };
        let fmt = RunFormatting::relative_to_text(text, style, base_style, bg_is_white);
        if is_style_neutral_space(text, &fmt) || is_punct_lang_bridge(text, &fmt, format) {
            continue;
        }
        return fmt == *format || (can_nest_vertical && fmt.without_vertical() == *outer);
    }
    false
}

/// The formatting this run actually emits relative to its enclosing text.
#[derive(Debug, Default, Clone, PartialEq)]
struct RunFormatting<'a> {
    font: Option<&'a str>,
    size: Option<f64>,
    color: Option<&'a str>,
    lang: Option<&'a str>,
    bold: Option<bool>,
    italic: Option<bool>,
    case: Option<&'static str>,
    underline: bool,
    strike: bool,
    vertical: Option<VerticalScript>,
    highlight: Option<&'a str>,
}

impl<'a> RunFormatting<'a> {
    fn relative_to_text(text: &str, style: &'a TextStyle, base: &TextStyle, bg_is_white: bool) -> Self {
        let case = if style.all_caps == Some(true) && base.all_caps != Some(true) {
            Some("upper")
        } else if style.small_caps == Some(true) && base.small_caps != Some(true) {
            Some("smallcaps")
        } else {
            None
        };
        let lang = if should_suppress_lang(text) {
            None
        } else {
            style.lang.as_deref().filter(|&lang| Some(lang) != base.lang.as_deref())
        };
        Self {
            font: style.font.as_deref().filter(|&font| Some(font) != base.font.as_deref()),
            size: style.size.filter(|size| base.size.is_none_or(|b| (b - size).abs() > 0.1)),
            color: style.color.as_deref()
                .filter(|&color| color != base.color.as_deref().unwrap_or("000000")),
            lang,
            bold: style.bold.filter(|&b| b != base.bold.unwrap_or(false)),
            italic: style.italic.filter(|&i| i != base.italic.unwrap_or(false)),
            case,
            underline: style.underline == Some(true) && base.underline != Some(true),
            strike: style.strike == Some(true) && base.strike != Some(true),
            vertical: style.vertical.filter(|&v| Some(v) != base.vertical),
            highlight: style
                .highlight
                .as_deref()
                .filter(|&color| {
                    Some(color) != base.highlight.as_deref()
                        && !(bg_is_white && color.eq_ignore_ascii_case("FFFFFF"))
                }),
        }
    }

    fn with_lang(&self, lang: Option<&'a str>) -> Self {
        Self {
            lang,
            ..self.clone()
        }
    }

    fn without_vertical(&self) -> Self {
        Self {
            vertical: None,
            ..self.clone()
        }
    }
}

fn render_grouped_text_runs(
    segments: &[(String, Option<VerticalScript>)],
    outer: &RunFormatting<'_>,
    line_start: bool,
    mid_word: bool,
    adjacent_slash: bool,
    story_text: &mut StoryText,
) -> (String, bool) {
    // Strip outer spaces from the first/last segments so `*6#super[th] Feb*` stays tidy.
    let first_text = &segments[0].0;
    let lead_trimmed = first_text.trim_start_matches([' ', '\u{00A0}']);
    let lead_spaces = &first_text[..first_text.len() - lead_trimmed.len()];

    let last_text = &segments[segments.len() - 1].0;
    let trail_trimmed = last_text.trim_end_matches([' ', '\u{00A0}']);
    let trail_spaces = &last_text[trail_trimmed.len()..];

    let mut inner = String::new();
    let mut prev_ended_code = false;
    for (i, (seg_text, vertical)) in segments.iter().enumerate() {
        let mut s = seg_text.as_str();
        if i == 0 {
            s = &s[lead_spaces.len()..];
        }
        if i + 1 == segments.len() {
            s = &s[..s.len().saturating_sub(trail_spaces.len())];
        }
        if s.is_empty() {
            continue;
        }
        let escaped = escape_typst_at(s, (i == 0 && line_start) || vertical.is_some());
        if prev_ended_code && escaped.starts_with(['(', '[', '.']) {
            inner.push(';');
        }
        match vertical {
            Some(VerticalScript::Superscript) => {
                inner.push_str(&format!("#super[{escaped}]"));
                prev_ended_code = true;
            }
            Some(VerticalScript::Subscript) => {
                inner.push_str(&format!("#sub[{escaped}]"));
                prev_ended_code = true;
            }
            None => {
                inner.push_str(&escaped);
                prev_ended_code = false;
            }
        }
    }
    if inner.is_empty() {
        return render_space_only_run(
            &format!("{lead_spaces}{trail_spaces}"),
            outer,
            line_start,
        );
    }
    wrap_formatted_value(inner, lead_spaces, trail_spaces, outer, line_start, mid_word, adjacent_slash, story_text)
}

fn render_space_only_run(text: &str, format: &RunFormatting<'_>, line_start: bool) -> (String, bool) {
    if !line_start && text.chars().filter(|&c| c == ' ').count() >= 8 && format.highlight.is_none() {
        return ("#h(1fr)".to_string(), true);
    }
    let mut s = text.to_string();
    let mut used_code = false;
    if format.underline {
        s = format!("#underline[{s}]");
        used_code = true;
    }
    if let Some(hl) = format.highlight {
        s = format!("#highlight(fill: rgb(\"#{hl}\"))[{s}]");
        used_code = true;
    }
    (s, used_code)
}

fn escape_with_wide_space_gaps(core: &str, line_start: bool) -> String {
    if !core.contains("        ") {
        return escape_typst_at(core, line_start);
    }
    let mut out = String::new();
    let mut rest = core;
    let mut first = true;
    while let Some(pos) = rest.find("        ") {
        let before = &rest[..pos];
        if !before.is_empty() {
            let esc = escape_typst_at(before, first && line_start);
            if !first && esc.starts_with(['(', '[', '.']) {
                out.push(';');
            }
            out.push_str(&esc);
        }
        out.push_str("#h(1fr)");
        rest = rest[pos..].trim_start_matches(' ');
        first = false;
    }
    if !rest.is_empty() {
        let esc = escape_typst_at(rest, false);
        if esc.starts_with(['(', '[', '.']) {
            out.push(';');
        }
        out.push_str(&esc);
    }
    out
}

fn render_text_run(
    text: &str,
    format: &RunFormatting<'_>,
    line_start: bool,
    mid_word: bool,
    adjacent_slash: bool,
    story_text: &mut StoryText,
) -> (String, bool) {
    if text.is_empty() {
        return (String::new(), false);
    }
    // Separate leading/trailing spaces (including NBSP) so `*bold*` / `_italic_` don't wrap whitespace
    let trimmed_start = text.trim_start_matches([' ', '\u{00A0}']);
    let lead_spaces = &text[..text.len() - trimmed_start.len()];
    let core = trimmed_start.trim_end_matches([' ', '\u{00A0}']);
    let trail_spaces = &trimmed_start[core.len()..];

    if core.is_empty() {
        return render_space_only_run(text, format, line_start);
    }

    // A styled run may open a fresh Typst content block, even in the middle of a sentence.
    let mut value = if *format == RunFormatting::default() {
        escape_with_wide_space_gaps(core, line_start)
    } else {
        escape_typst_at(core, true)
    };
    if let Some(vertical) = format.vertical {
        let function = match vertical {
            VerticalScript::Superscript => "super",
            VerticalScript::Subscript => "sub",
        };
        value = format!("#{function}[{value}]");
    }
    wrap_formatted_value(value, lead_spaces, trail_spaces, format, line_start, mid_word, adjacent_slash, story_text)
}

#[allow(clippy::too_many_arguments)]
fn wrap_formatted_value(
    mut value: String,
    lead_spaces: &str,
    trail_spaces: &str,
    format: &RunFormatting<'_>,
    line_start: bool,
    mid_word: bool,
    adjacent_slash: bool,
    story_text: &mut StoryText,
) -> (String, bool) {
    let mut used_code = format.vertical.is_some();
    if let Some(case) = format.case {
        value = format!("#{case}[{value}]");
        used_code = true;
    }
    if format.underline {
        value = format!("#underline[{value}]");
        used_code = true;
    }
    if format.strike {
        value = format!("#strike[{value}]");
        used_code = true;
    }
    if let Some(hl) = format.highlight {
        value = format!("#highlight(fill: rgb(\"#{hl}\"))[{value}]");
        used_code = true;
    }

    let mut text_args = Vec::new();
    if let Some(font) = format.font {
        text_args.push(format!("font: {}", quote_str(font)));
    }
    if let Some(size) = format.size {
        text_args.push(format!("size: {}", fmt_pt(size)));
    }
    if let Some(color) = format.color {
        text_args.push(format!("fill: rgb(\"#{color}\")"));
    }
    if format.bold == Some(false) {
        text_args.push("weight: \"regular\"".to_string());
    }
    if format.italic == Some(false) {
        text_args.push("style: \"normal\"".to_string());
    }
    if let Some(lang) = format.lang {
        text_args.push(format!("lang: {}", quote_str(lang)));
    }

    if !text_args.is_empty() {
        if format.bold == Some(true) {
            text_args.push("weight: \"bold\"".to_string());
        }
        if format.italic == Some(true) {
            text_args.push("style: \"italic\"".to_string());
        }
        value = story_text.wrap(text_args.join(", "), &value);
        used_code = true;
    } else {
        if format.italic == Some(true) {
            value = if mid_word {
                used_code = true;
                format!("#emph[{value}]")
            } else {
                used_code = false;
                format!("_{value}_")
            };
        }
        if format.bold == Some(true) {
            let touches_slash = adjacent_slash || value.starts_with('/') || value.ends_with('/');
            value = if mid_word || touches_slash {
                used_code = true;
                format!("#strong[{value}]")
            } else {
                used_code = false;
                format!("*{value}*")
            };
        }
    }

    let lead_rendered = if !line_start && lead_spaces.chars().filter(|&c| c == ' ').count() >= 8 {
        if value.starts_with(['(', '[', '.']) {
            "#h(1fr);"
        } else {
            "#h(1fr)"
        }
    } else {
        lead_spaces
    };
    let (trail_rendered, trail_is_code) =
        if trail_spaces.chars().filter(|&c| c == ' ').count() >= 8 {
            ("#h(1fr)", true)
        } else {
            (trail_spaces, false)
        };
    let ends_code = trail_is_code || (used_code && trail_spaces.is_empty());
    (format!("{lead_rendered}{value}{trail_rendered}"), ends_code)
}

fn ends_with_alnum(inline: &Inline) -> bool {
    match inline {
        Inline::Text { text, .. } => text.chars().last().is_some_and(char::is_alphanumeric),
        _ => false,
    }
}

fn starts_with_alnum(inline: &Inline) -> bool {
    match inline {
        Inline::Text { text, .. } => text.chars().next().is_some_and(char::is_alphanumeric),
        _ => false,
    }
}

fn ends_with_slash(inline: &Inline) -> bool {
    match inline {
        Inline::Text { text, .. } => text.ends_with('/'),
        _ => false,
    }
}

fn starts_with_slash(inline: &Inline) -> bool {
    match inline {
        Inline::Text { text, .. } => text.starts_with('/'),
        _ => false,
    }
}
