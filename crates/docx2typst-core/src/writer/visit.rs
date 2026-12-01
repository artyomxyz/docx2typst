//! Read-only traversal of the document flows used to select shared Typst rules.

use crate::model::{Block, Document, Inline};

pub(super) fn document_blocks(doc: &Document, emit_page_setup: bool, mut visit: impl FnMut(&Block)) {
    document_flows(doc, emit_page_setup, |block, _| visit(block));
}

/// The main body includes its table cells. Running stories, text boxes, and
/// notes participate in document-wide styles but do not determine body defaults.
pub(super) fn document_flows(doc: &Document, emit_page_setup: bool, mut visit: impl FnMut(&Block, bool)) {
    for section in &doc.sections {
        blocks(&section.blocks, true, &mut visit);
        if emit_page_setup {
            for story in [&section.headers, &section.footers] {
                if let Some(default) = &story.default {
                    blocks(default, false, &mut visit);
                }
                if let Some(first) = story.first.as_ref().filter(|_| section.page.different_first_page) {
                    blocks(first, false, &mut visit);
                }
                if let Some(even) = story.even.as_ref().filter(|_| doc.even_and_odd_headers) {
                    blocks(even, false, &mut visit);
                }
            }
        }
    }
    for note in &doc.endnotes {
        blocks(&note.blocks, false, &mut visit);
    }
}

fn blocks(items: &[Block], in_body: bool, visit: &mut impl FnMut(&Block, bool)) {
    for block in items {
        visit(block, in_body);
        match block {
            Block::Table(table) => {
                for cell in table.rows.iter().flat_map(|row| &row.cells) {
                    blocks(&cell.blocks, in_body, visit);
                }
            }
            Block::Paragraph(paragraph) => {
                inlines(&paragraph.inlines, &mut |inline| {
                    if let Inline::Footnote { blocks: nested, .. } | Inline::TextBox { blocks: nested, .. } = inline {
                        blocks(nested, false, visit);
                    }
                });
            }
        }
    }
}

pub(super) fn inlines(items: &[Inline], visit: &mut impl FnMut(&Inline)) {
    for inline in items {
        match inline {
            Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
                inlines(children, visit)
            }
            _ => visit(inline),
        }
    }
}
