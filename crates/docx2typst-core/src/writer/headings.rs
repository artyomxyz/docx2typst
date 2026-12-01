//! Shared text properties for native Typst headings.

use std::collections::BTreeMap;

use crate::model::{Block, Document, Inline, Paragraph, TextStyle};
use crate::writer::visit;
use crate::writer::escape::{fmt_pt, quote_str};

struct HeadingText {
    font: Option<String>,
    size: Option<f64>,
    color: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
}

impl HeadingText {
    fn from_style(style: &TextStyle) -> Self {
        Self {
            font: style.font.clone(),
            size: style.size,
            color: style.color.clone(),
            bold: style.bold,
            italic: style.italic,
        }
    }

    fn keep_shared(&mut self, other: &Self) {
        if self.font != other.font {
            self.font = None;
        }
        if self.size != other.size {
            self.size = None;
        }
        if self.color != other.color {
            self.color = None;
        }
        if self.bold != other.bold {
            self.bold = None;
        }
        if self.italic != other.italic {
            self.italic = None;
        }
    }
}

pub(super) struct HeadingStyles {
    body_font: Option<String>,
    body_color: Option<String>,
    word_default_size: Option<f64>,
    has_headings: bool,
    levels: BTreeMap<u8, HeadingText>,
}

impl HeadingStyles {
    pub fn collect(doc: &Document, body: &TextStyle, emit_page_setup: bool) -> Self {
        let mut styles = Self {
            body_font: body.font.clone(),
            body_color: body.color.clone(),
            word_default_size: doc.defaults.size,
            has_headings: !doc.endnotes.is_empty(),
            levels: BTreeMap::new(),
        };
        visit::document_blocks(doc, emit_page_setup, |block| {
            if let Block::Paragraph(paragraph) = block {
                if let Some(level) = paragraph.heading_level.filter(|_| paragraph.list.is_none()) {
                    styles.collect_paragraph(paragraph, level);
                }
            }
        });
        styles
    }

    fn collect_paragraph(&mut self, paragraph: &Paragraph, level: u8) {
        self.has_headings = true;
        let mut uniform_runs: Option<HeadingText> = None;
        visit::inlines(&paragraph.inlines, &mut |inline| {
            if let Inline::Text { text, style } = inline {
                if !text.trim().is_empty() {
                    let sample = HeadingText::from_style(style);
                    match &mut uniform_runs {
                        Some(common) => common.keep_shared(&sample),
                        None => uniform_runs = Some(sample),
                    }
                }
            }
        });

        let Some(runs) = uniform_runs else {
            return;
        };
        // Mixed run formatting falls back to the paragraph style. Local overrides
        // are emitted by the inline writer relative to the chosen heading rule.
        let mut style = HeadingText {
            font: runs.font.or_else(|| paragraph.text_style.font.clone()),
            size: runs.size.or(paragraph.text_style.size),
            color: runs.color.or_else(|| paragraph.text_style.color.clone()),
            bold: runs.bold.or(paragraph.text_style.bold),
            italic: runs.italic.or(paragraph.text_style.italic),
        };
        if style.font == self.body_font {
            style.font = None;
        }
        // Body-size text with no distinct Word heading size keeps Typst's native
        // level-dependent scale, even if the body font size was inferred.
        if style.size == self.word_default_size {
            style.size = None;
        }
        if style.color.as_deref().unwrap_or("000000")
            == self.body_color.as_deref().unwrap_or("000000")
        {
            style.color = None;
        }
        self.levels
            .entry(level.clamp(1, 9))
            .and_modify(|shared| shared.keep_shared(&style))
            .or_insert(style);
    }

    pub fn rules(&self) -> Vec<String> {
        let mut rules = Vec::new();
        if self.has_headings {
            rules.push("#show heading: set block(above: 1.4em, below: 0.7em)".to_string());
        }
        for (level, style) in &self.levels {
            let mut args = Vec::new();
            if let Some(font) = &style.font {
                args.push(format!("font: {}", quote_str(font)));
            }
            if let Some(size) = style.size {
                args.push(format!("size: {}", fmt_pt(size)));
            }
            if let Some(color) = &style.color {
                args.push(format!("fill: rgb(\"#{color}\")"));
            }
            // Typst headings already use bold, upright type.
            if style.bold == Some(false) {
                args.push("weight: \"regular\"".to_string());
            }
            if style.italic == Some(true) {
                args.push("style: \"italic\"".to_string());
            }
            if !args.is_empty() {
                rules.push(format!(
                    "#show heading.where(level: {level}): set text({})",
                    args.join(", ")
                ));
            }
        }
        rules
    }

    pub fn base(&self, paragraph: &Paragraph) -> TextStyle {
        let shared = paragraph
            .heading_level
            .and_then(|n| self.levels.get(&n.clamp(1, 9)));
        let mut base = paragraph.text_style.clone();
        base.font = shared
            .and_then(|s| s.font.clone())
            .or_else(|| self.body_font.clone());
        base.size = shared.and_then(|s| s.size).or(self.word_default_size);
        base.color = shared
            .and_then(|s| s.color.clone())
            .or_else(|| self.body_color.clone());
        base.bold = shared.and_then(|s| s.bold).or(Some(true));
        base.italic = shared.and_then(|s| s.italic);
        base
    }
}

