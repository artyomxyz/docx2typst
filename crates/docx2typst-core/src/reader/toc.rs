//! Match TOC fields across paragraphs in one Word story. Only a complete,
//! supported field replaces its cached entries; other field results stay editable.

use std::ops::Range;

use roxmltree::Node;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{Block, Inline, Paragraph, TocSpec};
use super::xml::{W_NS, child_local, child_w, w_attr};

/// Content controls share the surrounding story's paragraph and section flow.
pub(super) fn flow_nodes<'a>(container: Node<'a, 'a>) -> Vec<Node<'a, 'a>> {
    fn collect<'a>(container: Node<'a, 'a>, nodes: &mut Vec<Node<'a, 'a>>) {
        for child in container.children().filter(Node::is_element) {
            if child.has_tag_name((W_NS, "sdt")) {
                if let Some(content) = child_w(child, "sdtContent") {
                    collect(content, nodes);
                }
            } else {
                nodes.push(child);
            }
        }
    }
    let mut nodes = Vec::new();
    collect(container, &mut nodes);
    nodes
}

#[derive(Default)]
pub(super) struct TocFields(Vec<TocField>);

struct TocField {
    range: Range<usize>,
    result_start: usize,
    end_marker: Option<usize>,
    instruction: String,
    spec: Option<TocSpec>,
}

#[derive(Default)]
struct OpenField {
    start: usize,
    instruction: String,
    instruction_end: usize,
    result_start: Option<usize>,
    crosses_table: bool,
}

impl OpenField {
    fn finish(self, end: Option<Range<usize>>) -> Option<TocField> {
        if !is_toc_instruction(&self.instruction) {
            return None;
        }
        // An unbalanced field must never swallow the following body text.
        let spec = end.as_ref().filter(|_| !self.crosses_table)
            .and_then(|_| TocSpec::from_instruction(&self.instruction));
        let result_start = self.result_start.unwrap_or(self.instruction_end);
        Some(TocField {
            range: self.start..end.as_ref().map_or(result_start, |r| r.end),
            result_start,
            end_marker: end.map(|r| r.start),
            instruction: self.instruction,
            spec,
        })
    }
}

pub(super) fn is_toc_instruction(instruction: &str) -> bool {
    instruction.trim_start().split(|ch: char| ch.is_whitespace() || ch == '\\')
        .next().is_some_and(|word| word.eq_ignore_ascii_case("TOC"))
}

pub(super) fn cached_diagnostic(instruction: &str) -> Diagnostic {
    let detail = instruction.split_whitespace().collect::<Vec<_>>().join(" ");
    Diagnostic::new(DiagnosticCode::TocFieldCached, Some(detail))
}

impl TocFields {
    pub fn scan(nodes: &[Node<'_, '_>]) -> Self {
        let mut stack = Vec::<OpenField>::new();
        let mut fields = Vec::new();
        for &node in nodes {
            if !node.has_tag_name((W_NS, "p")) {
                // Tables have their own cell flows. Preserve a cache that
                // extends across such a boundary rather than dropping a table.
                if let Some(outer) = stack.first_mut() {
                    outer.crosses_table = true;
                }
                continue;
            }
            visit_field_codes(node, &mut |code| {
                if code.has_tag_name((W_NS, "instrText")) {
                    if let Some(frame) = stack.last_mut().filter(|f| f.result_start.is_none()) {
                        frame.instruction.push_str(code.text().unwrap_or(""));
                        frame.instruction_end = code.range().end;
                    }
                    return;
                }
                match w_attr(code, "fldCharType") {
                    Some("begin") => stack.push(OpenField {
                        start: code.range().start,
                        instruction_end: code.range().end,
                        ..Default::default()
                    }),
                    Some("separate") => {
                        if let Some(frame) = stack.last_mut() {
                            frame.result_start = Some(code.range().end);
                        }
                    }
                    Some("end") => {
                        let closed = stack.pop();
                        if stack.is_empty() {
                            fields.extend(closed.and_then(|frame| frame.finish(Some(code.range()))));
                        }
                    }
                    _ => {}
                }
            });
        }
        if let Some(outer) = stack.into_iter().next() {
            fields.extend(outer.finish(None));
        }
        Self(fields)
    }

    fn overlapping(&self, node: Node<'_, '_>) -> Option<&TocField> {
        if self.0.is_empty() {
            return None;
        }
        let range = node.range();
        let index = self.0.partition_point(|f| f.range.end <= range.start);
        self.0.get(index).filter(|f| f.range.start < range.end)
    }

    pub fn consumes_paragraph(&self, node: Node<'_, '_>) -> bool {
        self.overlapping(node).is_some_and(|field| field.spec.is_some()
            && field.range.start <= node.range().start && node.range().end <= field.range.end)
    }

    pub fn live_field_touches(&self, node: Node<'_, '_>) -> bool {
        self.overlapping(node).is_some_and(|field| field.spec.is_some())
    }

    /// Skip complete cached XML subtrees. Nodes crossing a boundary recurse so
    /// surrounding text and breaks survive, even within the same Word run.
    pub fn handle(&self, node: Node<'_, '_>, notes: &mut Vec<Diagnostic>, out: &mut Vec<Inline>) -> bool {
        let Some(field) = self.overlapping(node) else { return false };
        let range = node.range();
        if range.start == field.range.start {
            if let Some(spec) = &field.spec {
                out.push(Inline::TableOfContents(spec.clone()));
            } else {
                notes.push(cached_diagnostic(&field.instruction));
            }
            return true;
        }
        if field.end_marker == Some(range.start) {
            return true;
        }
        let skip_end = if field.spec.is_some() { field.range.end } else { field.result_start };
        field.range.start < range.start && range.end <= skip_end
    }
}

/// Follow the same visible runs and inline containers as the inline reader.
/// Text boxes, deletions and alternate fallback branches are separate streams.
fn visit_field_codes(node: Node<'_, '_>, visit: &mut impl FnMut(Node<'_, '_>)) {
    for child in node.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "fldChar" | "instrText" if child.tag_name().namespace() == Some(W_NS) => visit(child),
            "r" | "hyperlink" | "ins" | "smartTag" | "customXml" | "moveTo" => visit_field_codes(child, visit),
            "sdt" => {
                if let Some(content) = child_w(child, "sdtContent") {
                    visit_field_codes(content, visit);
                }
            }
            "AlternateContent" => {
                if let Some(branch) = child_local(child, "Choice").or_else(|| child_local(child, "Fallback")) {
                    visit_field_codes(branch, visit);
                }
            }
            _ => {}
        }
    }
}

fn is_title(p: &Paragraph) -> bool {
    if p.style_name.as_deref().is_some_and(|name| {
        name.eq_ignore_ascii_case("TOC Heading") || name.eq_ignore_ascii_case("TOCHeading")
    }) {
        return true;
    }
    // An author can apply a normal heading style to the title. Require the
    // actual title text before excluding that otherwise ordinary heading.
    if p.heading_level.is_none() {
        return false;
    }
    let mut title = String::new();
    for inline in &p.inlines {
        let Inline::Text { text, .. } = inline else { return false };
        title.push_str(text);
    }
    let title = title.trim();
    title.eq_ignore_ascii_case("Contents") || title.eq_ignore_ascii_case("Table of Contents")
}

/// A Word TOC can begin in its title paragraph and finish in the middle of an
/// ordinary paragraph. Give the outline its own block without losing either.
pub(super) fn append_paragraph(blocks: &mut Vec<Block>, mut paragraph: Paragraph, touched: bool) {
    if !paragraph.inlines.iter().any(|i| matches!(i, Inline::TableOfContents(_))) {
        if !(touched && paragraph.is_empty() && paragraph.notes.is_empty() && !paragraph.style.page_break_before) {
            blocks.push(Block::Paragraph(paragraph));
        }
        return;
    }
    let inlines = std::mem::take(&mut paragraph.inlines);
    for inline in inlines {
        if let Inline::TableOfContents(_) = inline {
            flush_segment(blocks, &mut paragraph);
            if let Some(Block::Paragraph(prev)) = blocks.last_mut() {
                if is_title(prev) {
                    prev.is_toc_title = true;
                }
            }
            let mut outline = Paragraph::default();
            outline.style.page_break_before = std::mem::take(&mut paragraph.style.page_break_before);
            outline.notes = std::mem::take(&mut paragraph.notes);
            outline.inlines.push(inline);
            blocks.push(Block::Paragraph(outline));
        } else {
            paragraph.inlines.push(inline);
        }
    }
    flush_segment(blocks, &mut paragraph);
}

fn flush_segment(blocks: &mut Vec<Block>, paragraph: &mut Paragraph) {
    if !paragraph.inlines.is_empty() {
        let inlines = std::mem::take(&mut paragraph.inlines);
        let notes = std::mem::take(&mut paragraph.notes);
        let segment = Paragraph { inlines, notes, ..paragraph.clone() };
        blocks.push(Block::Paragraph(segment));
        paragraph.style.page_break_before = false;
        paragraph.list = None;
    }
}
