//! Resolve targeted Word bookmarks (`w:bookmarkStart`) to unique, compile-safe Typst `<bm-...>` labels.

use std::collections::{HashMap, HashSet};

use crate::model::{Block, Document, Inline, Paragraph};

#[derive(Default)]
pub(super) struct Bookmarks {
    /// Lowercased Word bookmark name -> unique Typst label (without `<` / `>`).
    anchors: HashMap<String, String>,
    /// Target `Paragraph` pointer -> canonical Typst label emitted for that paragraph.
    para_tags: HashMap<*const Paragraph, String>,
}

impl Bookmarks {
    pub fn collect(doc: &Document) -> Self {
        let mut referenced: HashSet<String> = HashSet::new();
        for section in &doc.sections {
            collect_referenced_in_blocks(&section.blocks, &mut referenced);
            for story in [&section.headers, &section.footers] {
                for opt in [&story.default, &story.first, &story.even] {
                    if let Some(blocks) = opt {
                        collect_referenced_in_blocks(blocks, &mut referenced);
                    }
                }
            }
        }
        for note in &doc.endnotes {
            collect_referenced_in_blocks(&note.blocks, &mut referenced);
        }

        let mut out = Self::default();
        if referenced.is_empty() {
            return out;
        }

        let mut used_labels: HashSet<String> = HashSet::new();
        // Only register targets in rendered document-body and endnote flows (never headers/footers
        // which can repeat across pages or be omitted when `emit_page_setup == false`).
        for section in &doc.sections {
            collect_targets_in_blocks(&section.blocks, &referenced, &mut used_labels, &mut out);
        }
        for note in &doc.endnotes {
            collect_targets_in_blocks(&note.blocks, &referenced, &mut used_labels, &mut out);
        }
        out
    }

    pub fn resolve(&self, anchor: &str) -> Option<&str> {
        self.anchors
            .get(&anchor.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn tag(&self, p: &Paragraph) -> Option<&str> {
        self.para_tags
            .get(&(p as *const Paragraph))
            .map(String::as_str)
    }
}

fn collect_referenced_in_blocks(blocks: &[Block], referenced: &mut HashSet<String>) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => collect_referenced_in_inlines(&p.inlines, referenced),
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    collect_referenced_in_blocks(&cell.blocks, referenced);
                }
            }
        }
    }
}

fn collect_referenced_in_inlines(inlines: &[Inline], referenced: &mut HashSet<String>) {
    for inline in inlines {
        match inline {
            Inline::InternalLink { anchor, children } => {
                let trimmed = anchor.trim();
                if !trimmed.is_empty() {
                    referenced.insert(trimmed.to_ascii_lowercase());
                }
                collect_referenced_in_inlines(children, referenced);
            }
            Inline::Link { children, .. } => collect_referenced_in_inlines(children, referenced),
            Inline::Footnote { blocks, .. } | Inline::TextBox { blocks, .. } => {
                collect_referenced_in_blocks(blocks, referenced);
            }
            _ => {}
        }
    }
}

fn collect_targets_in_blocks(
    blocks: &[Block],
    referenced: &HashSet<String>,
    used_labels: &mut HashSet<String>,
    out: &mut Bookmarks,
) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                let can_anchor = !(p.heading_level.is_some() || p.list.is_some())
                    || paragraph_has_renderable_inlines(&p.inlines);
                if can_anchor {
                    for bm in &p.bookmarks {
                        let key = bm.to_ascii_lowercase();
                        if !referenced.contains(&key) || out.anchors.contains_key(&key) {
                            continue;
                        }
                        let ptr = p as *const Paragraph;
                        let tag = if let Some(existing) = out.para_tags.get(&ptr) {
                            existing.clone()
                        } else {
                            let fresh = unique_bookmark_label(bm, used_labels);
                            out.para_tags.insert(ptr, fresh.clone());
                            fresh
                        };
                        out.anchors.insert(key, tag);
                    }
                }
                collect_targets_in_inlines(&p.inlines, referenced, used_labels, out);
            }
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    collect_targets_in_blocks(&cell.blocks, referenced, used_labels, out);
                }
            }
        }
    }
}

fn collect_targets_in_inlines(
    inlines: &[Inline],
    referenced: &HashSet<String>,
    used_labels: &mut HashSet<String>,
    out: &mut Bookmarks,
) {
    for inline in inlines {
        match inline {
            Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
                collect_targets_in_inlines(children, referenced, used_labels, out);
            }
            Inline::Footnote { blocks, .. } | Inline::TextBox { blocks, .. } => {
                collect_targets_in_blocks(blocks, referenced, used_labels, out);
            }
            _ => {}
        }
    }
}

fn paragraph_has_renderable_inlines(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inl| match inl {
        Inline::Text { text, .. } => !text.trim().is_empty(),
        Inline::Math { body, .. } => !body.trim().is_empty(),
        Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
            paragraph_has_renderable_inlines(children)
        }
        Inline::Footnote { blocks, .. } | Inline::TextBox { blocks, .. } => {
            blocks.iter().any(|b| match b {
                Block::Paragraph(p) => paragraph_has_renderable_inlines(&p.inlines),
                Block::Table(t) => !t.rows.is_empty(),
            })
        }
        Inline::Image { .. }
        | Inline::EndnoteRef { .. }
        | Inline::PageNumber
        | Inline::TotalPages
        | Inline::TableOfContents(_)
        | Inline::Checkbox { .. } => true,
        Inline::LineBreak
        | Inline::PageBreak
        | Inline::ColumnBreak
        | Inline::Tab
        | Inline::Unsupported(_) => false,
    })
}

fn unique_bookmark_label(raw: &str, used: &mut HashSet<String>) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if matches!(ch, '_' | '-') {
            if !slug.is_empty() && !prev_dash {
                slug.push(ch);
                prev_dash = ch == '-';
            }
        } else if !slug.is_empty() && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches(['-', '_']);
    let base = if trimmed.is_empty() {
        "bm-ref".to_string()
    } else {
        format!("bm-{trimmed}")
    };
    let mut candidate = base.clone();
    let mut suffix = 2usize;
    while !used.insert(candidate.clone()) {
        candidate = format!("{base}-{suffix}");
        suffix += 1;
    }
    candidate
}
