//! Clean, idiomatic Typst document assembler.

pub mod blocks;
mod bookmarks;
pub mod comments;
pub mod escape;
mod headings;
mod pages;
mod outlines;
pub mod inlines;
mod story_text;
pub mod tables;
mod visit;

use std::collections::HashMap;

use crate::VERSION;
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{
    Alignment, Block, Document, Inline, LineSpacing, PageSetup,
    Paragraph, SectionBreak, TextStyle,
};
use crate::options::{ConversionOutput, DocumentMetadata, Options};
use crate::writer::blocks::{FlowContext, render_blocks_in};
use crate::writer::comments::DiagnosticBag;
use crate::writer::escape::{fmt_pt, indent_lines, quote_str};

pub struct WriterState {
    pub diagnostics: DiagnosticBag,
    pub default_align: Alignment,
}

struct RenderState<'a> {
    outlines: outlines::Outlines,
    bookmarks: bookmarks::Bookmarks,
    story_text: story_text::StoryText,
    diagnostics: &'a mut DiagnosticBag,
    default_align: Alignment,
    page_is_white: bool,
    bg_is_white: bool,
    par_spacing: Option<f64>,
    heading_styles: Option<headings::HeadingStyles>,
    table_defaults: tables::TableDefaults,
}

impl WriterState {
    fn render_state(&mut self) -> RenderState<'_> {
        RenderState {
            outlines: outlines::Outlines::default(),
            bookmarks: bookmarks::Bookmarks::default(),
            story_text: Default::default(),
            diagnostics: &mut self.diagnostics,
            default_align: self.default_align,
            page_is_white: true,
            bg_is_white: true,
            par_spacing: None,
            heading_styles: None,
            table_defaults: tables::TableDefaults::default(),
        }
    }
}

impl RenderState<'_> {
    fn heading_base(&self, paragraph: &Paragraph) -> TextStyle {
        match &self.heading_styles {
            Some(styles) => styles.base(paragraph),
            None => paragraph.text_style.clone(),
        }
    }
}

pub fn write_document(doc: &Document, options: &Options) -> ConversionOutput {
    let default_align = infer_default_align(doc, options.emit_typography);
    let page_is_white = doc
        .page_fill
        .as_deref()
        .is_none_or(|c| c.eq_ignore_ascii_case("FFFFFF"));
    let effective_defaults = infer_effective_defaults(doc, options.emit_page_setup);
    let heading_styles = options.emit_typography.then(|| {
        headings::HeadingStyles::collect(doc, &effective_defaults, options.emit_page_setup)
    });
    let outlines = outlines::Outlines::collect(doc, options.emit_page_setup, &effective_defaults, heading_styles.as_ref());
    let bookmarks = bookmarks::Bookmarks::collect(doc);
    let mut diagnostics = DiagnosticBag::default();
    let explicit_zero_par_spacing = options.emit_typography
        && doc.paragraph_defaults.after.is_none_or(|a| a <= 0.1)
        && has_dominant_zero_par_after(doc);
    let mut state = RenderState {
        outlines,
        bookmarks,
        story_text: Default::default(),
        diagnostics: &mut diagnostics,
        default_align,
        page_is_white,
        bg_is_white: page_is_white,
        par_spacing: doc.paragraph_defaults.after.filter(|after| options.emit_typography && *after > 0.1),
        table_defaults: tables::TableDefaults::collect(doc, options.emit_page_setup),
        heading_styles,
    };
    state.diagnostics.record_all(&doc.diagnostics);

    let mut body_parts: Vec<String> = Vec::new();
    let mut active_page: Option<&PageSetup> = None;
    let mut last_page_rule = None;

    for (idx, section) in doc.sections.iter().enumerate() {
        let mut sec_notes = section.notes.clone();
        let is_continuous = idx > 0 && section.page.break_kind == SectionBreak::Continuous;
        let same_sheet = active_page.is_some_and(|prev| {
            (prev.width - section.page.width).abs() <= 1.0
                && (prev.height - section.page.height).abs() <= 1.0
                && prev.landscape == section.page.landscape
        });

        let stays_continuous = is_continuous && same_sheet;

        if stays_continuous {
            if let Some(prev) = active_page {
                if (prev.top - section.page.top).abs() > 1.0
                    || (prev.bottom - section.page.bottom).abs() > 1.0
                    || (prev.left - section.page.left).abs() > 1.0
                    || (prev.right - section.page.right).abs() > 1.0
                {
                    sec_notes.push(Diagnostic::new(
                        DiagnosticCode::ContinuousSectionGeometryInherited,
                        None,
                    ));
                }
            }
        } else {
            if idx > 0 {
                let pb = match section.page.break_kind {
                    SectionBreak::OddPage => "#pagebreak(to: \"odd\", weak: true)",
                    SectionBreak::EvenPage => "#pagebreak(to: \"even\", weak: true)",
                    SectionBreak::NextPage => "#pagebreak(weak: true)",
                    _ => {
                        sec_notes.push(Diagnostic::new(DiagnosticCode::SectionBreakAsNewPage, None));
                        "#pagebreak(weak: true)"
                    }
                };
                body_parts.push(pb.to_string());
            }
            if options.emit_page_setup {
                let page_rule = pages::page_rule(
                    section,
                    doc,
                    &effective_defaults,
                    options,
                    &mut state,
                    &mut sec_notes,
                    idx == 0,
                );
                // Geometry and rendered running stories must both match. The section
                // break above and any page-number restart below are independent.
                if let Some(markup) = page_rule.render_after(last_page_rule.as_ref()) {
                    body_parts.push(markup);
                    last_page_rule = Some(page_rule);
                }
            }
            if let Some(start) = section.page.page_number_start {
                if idx > 0 || start != 1 {
                    body_parts.push(format!("#counter(page).update({start})"));
                }
            }
            active_page = Some(&section.page);
        }

        state.diagnostics.record_all(&sec_notes);
        let sec_comment = state.diagnostics.format_inline_notes(&sec_notes, options.comments);

        let context = if section.page.columns > 1 { FlowContext::Columns } else { FlowContext::Body };
        let mut sec_body = render_blocks_in(
            &section.blocks,
            &effective_defaults,
            options,
            &mut state,
            context,
        );
        if section.page.columns > 1 && !sec_body.trim().is_empty() {
            if stays_continuous {
                let d = Diagnostic::new(DiagnosticCode::ContinuousColumnsApproximated, None);
                state.diagnostics.record(&d);
                let c = state.diagnostics.format_inline_notes(&[d], options.comments);
                sec_body = format!(
                    "{c}{}#columns({}, gutter: {})[\n{}\n]",
                    if c.is_empty() { "" } else { "\n" },
                    section.page.columns,
                    fmt_pt(section.page.column_gutter),
                    indent_lines(&sec_body, 2),
                );
            } else {
                sec_body = format!(
                    "#columns({}, gutter: {})[\n{}\n]",
                    section.page.columns,
                    fmt_pt(section.page.column_gutter),
                    indent_lines(&sec_body, 2),
                );
            }
        }

        if !sec_comment.is_empty() {
            body_parts.push(sec_comment);
        }
        if !sec_body.trim().is_empty() {
            body_parts.push(sec_body);
        }
    }

    // Append clean native endnotes section if present
    if !doc.endnotes.is_empty() {
        let mut en_lines = vec!["= Endnotes".to_string()];
        for en in &doc.endnotes {
            let content = render_blocks_in(&en.blocks, &effective_defaults, options, &mut state, FlowContext::Nested);
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                en_lines.push(format!(
                    "+ {trimmed} <endnote-{}>",
                    en.number
                ));
            }
        }
        body_parts.push(en_lines.join("\n\n"));
    }

    // Build clean minimal preamble + header comment
    let mut preamble = Vec::new();
    let header_comment = state
        .diagnostics
        .format_header_summary(options.source_name.as_deref(), VERSION, options.comments);
    preamble.push(header_comment);

    if let Some(doc_meta) = render_document_metadata(doc) {
        preamble.push(doc_meta);
    }

    if options.emit_typography {
        let text_set = render_text_defaults(&effective_defaults);
        if !text_set.is_empty() {
            preamble.push(text_set);
        }
        let par_set = render_par_defaults(
            doc,
            default_align,
            state.par_spacing,
            explicit_zero_par_spacing,
        );
        if !par_set.is_empty() {
            preamble.push(par_set);
        }
        if let Some(styles) = &state.heading_styles {
            preamble.extend(styles.rules());
        }
        if has_external_link(doc, options.emit_page_setup) {
            preamble.push(
                "#show link: it => if type(it.dest) == str { text(fill: rgb(\"#0563c1\"), it) } else { it }"
                    .to_string(),
            );
        }
    }

    if let Some(helper) = state.outlines.helper() {
        preamble.push(helper.to_string());
    }

    if let Some(rule) = state.table_defaults.rule() {
        preamble.push(rule);
    }

    let mut sections_all = preamble;
    sections_all.extend(body_parts);
    let typst = sections_all.join("\n\n").trim_end().to_string() + "\n";

    let diagnostics = state.diagnostics.into_vec();
    let metadata = DocumentMetadata {
        converter_version: VERSION.to_string(),
        sections: doc.sections.len(),
        assets: doc.assets.len(),
        compatibility_mode: doc.compatibility_mode,
        default_font: effective_defaults.font.clone(),
        default_lang: effective_defaults.lang.clone(),
        diagnostic_count: diagnostics.len(),
    };

    ConversionOutput {
        typst,
        assets: doc.assets.clone(),
        diagnostics,
        metadata,
    }
}

/// Promote the dominant body font, size, and language into `#set text(...)` when a single value
/// accounts for >= 55% of non-whitespace body characters, eliminating redundant `#text(...)`
/// wrappers around every paragraph when Word's `docDefaults` differs from the actual body font.
fn infer_effective_defaults(doc: &Document, emit_page_setup: bool) -> TextStyle {
    let mut base = doc.defaults.clone();
    let mut font_counts: HashMap<String, usize> = HashMap::new();
    let mut size_counts: HashMap<i64, usize> = HashMap::new();
    let mut lang_counts: HashMap<String, usize> = HashMap::new();
    let mut total_chars = 0usize;

    let mut all_fonts_known = true;
    let mut all_languages_known = true;
    visit::document_flows(doc, emit_page_setup, |block, in_body| {
        let Block::Paragraph(paragraph) = block else { return };
        visit::inlines(&paragraph.inlines, &mut |inline| {
            let Inline::Text { text, style } = inline else { return };
            let n = text.chars().filter(|ch| !ch.is_whitespace()).count();
            if n == 0 { return; }

            // An unspecified face or language inherits the Typst default in
            // every flow, including headings and running stories.
            all_fonts_known &= style.font.is_some();
            all_languages_known &= style.lang.is_some();
            if in_body && paragraph.heading_level.is_none() {
                total_chars += n;
                if let Some(font) = &style.font {
                    *font_counts.entry(font.clone()).or_default() += n;
                }
                if let Some(size) = style.size {
                    *size_counts.entry((size * 10.0).round() as i64).or_default() += n;
                }
                if let Some(lang) = &style.lang {
                    *lang_counts.entry(lang.clone()).or_default() += n;
                }
            }
        });
    });

    if total_chars >= 20 {
        let threshold = (total_chars * 55) / 100;
        if let Some((font, count)) = font_counts.into_iter().max_by_key(|(_, c)| *c) {
            if all_fonts_known && count >= threshold {
                base.font = Some(font);
            }
        }
        if let Some((sz10, count)) = size_counts.into_iter().max_by_key(|(_, c)| *c) {
            if count >= threshold {
                base.size = Some((sz10 as f64) / 10.0);
            }
        }
        if let Some((lang, count)) = lang_counts.into_iter().max_by_key(|(_, c)| *c) {
            if all_languages_known && count >= threshold {
                base.lang = Some(lang);
            }
        }
    }

    base
}

fn render_text_defaults(defaults: &TextStyle) -> String {
    let mut args = Vec::new();
    if let Some(font) = &defaults.font {
        args.push(format!("font: {}", quote_str(font)));
    }
    if let Some(size) = defaults.size {
        args.push(format!("size: {}", fmt_pt(size)));
    }
    if let Some(color) = &defaults.color {
        if color != "000000" {
            args.push(format!("fill: rgb(\"#{color}\")"));
        }
    }
    if let Some(lang) = &defaults.lang {
        args.push(format!("lang: {}", quote_str(lang)));
    }
    if args.is_empty() {
        String::new()
    } else {
        format!("#set text({})", args.join(", "))
    }
}

/// Promote dominant body paragraph justification into `#set par(justify: true)` (or drop an
/// unused `Normal`-style justify default) when >= 55% of non-empty body prose paragraphs agree.
fn infer_default_align(doc: &Document, emit_typography: bool) -> Alignment {
    let base = doc.paragraph_defaults.align.unwrap_or(Alignment::Left);
    if !emit_typography {
        return base;
    }
    let mut total = 0usize;
    let mut justify = 0usize;
    let mut left = 0usize;
    for section in &doc.sections {
        for block in &section.blocks {
            let Block::Paragraph(p) = block else { continue };
            if p.heading_level.is_some() || p.list.is_some() || blocks::is_visually_empty(p) {
                continue;
            }
            total += 1;
            match p.style.align.unwrap_or(base) {
                Alignment::Justify => justify += 1,
                Alignment::Left => left += 1,
                _ => {}
            }
        }
    }
    if total >= 4 {
        let threshold = (total * 55).div_ceil(100);
        if justify >= threshold {
            return Alignment::Justify;
        }
        if base == Alignment::Justify && left >= threshold {
            return Alignment::Left;
        }
    }
    base
}

/// Detect documents where Word explicitly uses `w:spacing w:after="0"` across the majority of
/// body prose paragraphs (tight single-spaced forms, decrees, CVs, bibliographies) so Typst
/// emits clean `spacing: 0.65em` instead of its airy `1.2em` default.
fn has_dominant_zero_par_after(doc: &Document) -> bool {
    if doc.paragraph_defaults.after == Some(0.0) {
        return true;
    }
    let mut total = 0usize;
    let mut zero = 0usize;
    for section in &doc.sections {
        for block in &section.blocks {
            let Block::Paragraph(p) = block else { continue };
            if p.heading_level.is_some() || p.list.is_some() || blocks::is_visually_empty(p) {
                continue;
            }
            total += 1;
            if p.style.after.is_some_and(|a| a <= 0.5) {
                zero += 1;
            }
        }
    }
    total >= 4 && zero * 100 >= total * 55
}

fn render_par_defaults(
    doc: &Document,
    default_align: Alignment,
    spacing: Option<f64>,
    tight_zero_spacing: bool,
) -> String {
    let mut args = Vec::new();
    if default_align == Alignment::Justify {
        args.push("justify: true".to_string());
    }
    if let Some(after) = spacing {
        args.push(format!("spacing: {}", fmt_pt(after)));
    } else if tight_zero_spacing {
        args.push("spacing: 0.65em".to_string());
    }
    if let Some(LineSpacing::Multiple(m)) = doc.paragraph_defaults.line_spacing {
        if m > 260 {
            let factor = (f64::from(m) / 240.0) - 1.0;
            let extra = (factor * 1.15).clamp(0.4, 2.5);
            args.push(format!("leading: {:.2}em", extra));
        }
    }
    if let Some(fl) = doc.paragraph_defaults.first_line_indent {
        if fl > 1.0 {
            args.push(format!("first-line-indent: {}", fmt_pt(fl)));
        }
    }
    if args.is_empty() {
        String::new()
    } else {
        format!("#set par({})", args.join(", "))
    }
}

fn render_document_metadata(doc: &Document) -> Option<String> {
    let mut args = Vec::new();
    if let Some(title) = doc.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args.push(format!("title: {}", quote_str(title)));
    }
    if doc.authors.len() == 1 {
        args.push(format!("author: {}", quote_str(&doc.authors[0])));
    } else if doc.authors.len() > 1 {
        let items: Vec<String> = doc.authors.iter().map(|a| quote_str(a)).collect();
        args.push(format!("author: ({})", items.join(", ")));
    }
    if doc.keywords.len() == 1 {
        args.push(format!("keywords: {}", quote_str(&doc.keywords[0])));
    } else if doc.keywords.len() > 1 {
        let items: Vec<String> = doc.keywords.iter().map(|k| quote_str(k)).collect();
        args.push(format!("keywords: ({})", items.join(", ")));
    }
    (!args.is_empty()).then(|| format!("#set document({})", args.join(", ")))
}

fn has_external_link(doc: &Document, emit_page_setup: bool) -> bool {
    fn inlines_have_ext_link(items: &[Inline]) -> bool {
        items.iter().any(|inl| match inl {
            Inline::Link { target, children } => {
                !target.trim().is_empty() || inlines_have_ext_link(children)
            }
            Inline::InternalLink { children, .. } => inlines_have_ext_link(children),
            _ => false,
        })
    }
    let mut found = false;
    visit::document_blocks(doc, emit_page_setup, |block| {
        if !found {
            if let Block::Paragraph(p) = block {
                found = inlines_have_ext_link(&p.inlines);
            }
        }
    });
    found
}
