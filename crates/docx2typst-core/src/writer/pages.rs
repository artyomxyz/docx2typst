//! Render section page settings and their running headers and footers.

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{Block, Document, NumberFormat, RunningStories, Section, TextStyle};
use crate::options::Options;

use super::{RenderState, story_text};
use super::escape::{
    detect_paper, fmt_border_set_stroke, fmt_margin_dim, fmt_number_format, fmt_pt, indent_lines,
    quote_str, wrap_content,
};

#[derive(Default, PartialEq)]
pub(super) struct PageRule {
    dimensions: Vec<String>,
    flipped: bool,
    margin: String,
    fill: Option<String>,
    numbering: Option<String>,
    background: Option<String>,
    header: Option<String>,
    footer: Option<String>,
}

impl PageRule {
    pub fn render_after(&self, previous: Option<&Self>) -> Option<String> {
        if previous == Some(self) {
            return None;
        }
        let mut args = self.dimensions.clone();
        if self.flipped || previous.is_some_and(|p| p.flipped) {
            args.push(format!("flipped: {}", self.flipped));
        }
        args.push(format!("margin: {}", self.margin));
        // A Typst set rule inherits omitted arguments. Explicitly reset an option
        // when this section clears a running story, border or numbering format.
        let empty = Self::default();
        let prev = previous.unwrap_or(&empty);
        for (key, value, old, reset) in [
            ("fill", &self.fill, &prev.fill, "none"),
            ("numbering", &self.numbering, &prev.numbering, "none"),
            ("background", &self.background, &prev.background, "none"),
            ("header", &self.header, &prev.header, "auto"),
            ("footer", &self.footer, &prev.footer, "auto"),
        ] {
            if let Some(v) = value {
                args.push(format!("{key}: {v}"));
            } else if old.is_some() {
                args.push(format!("{key}: {reset}"));
            }
        }
        Some(format!("#set page(\n{},\n)", indent_lines(&args.join(",\n"), 2)))
    }
}

pub(super) fn page_rule(
    section: &Section,
    doc: &Document,
    defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    sec_notes: &mut Vec<Diagnostic>,
    is_first_section: bool,
) -> PageRule {
    let p = &section.page;
    let (dimensions, flipped) = if let Some((paper, flipped)) = detect_paper(p.width, p.height) {
        (vec![format!("paper: {}", quote_str(paper))], flipped)
    } else {
        (vec![format!("width: {}", fmt_pt(p.width)), format!("height: {}", fmt_pt(p.height))], false)
    };

    // Concise margin shorthand (clamped safely so malformed DOCX margins can never exceed page size)
    let max_y = (p.height * 0.45).max(0.0);
    let max_x = (p.width * 0.45).max(0.0);
    let top = p.top.clamp(0.0, max_y);
    let bottom = p.bottom.clamp(0.0, max_y);
    let left = p.left.clamp(0.0, max_x);
    let right = p.right.clamp(0.0, max_x);

    let same_y = (top - bottom).abs() <= 0.5;
    let same_x = (left - right).abs() <= 0.5;
    let margin = if same_x && same_y && (top - left).abs() <= 0.5 {
        fmt_margin_dim(top)
    } else if same_x && same_y {
        format!("(x: {}, y: {})", fmt_margin_dim(left), fmt_margin_dim(top))
    } else {
        format!(
            "(top: {}, bottom: {}, left: {}, right: {})",
            fmt_margin_dim(top),
            fmt_margin_dim(bottom),
            fmt_margin_dim(left),
            fmt_margin_dim(right),
        )
    };
    let fill = doc.page_fill.as_ref().map(|fill| format!("rgb(\"#{fill}\")"));
    let numbering = (p.page_number_format != NumberFormat::Decimal)
        .then(|| quote_str(fmt_number_format(p.page_number_format)));
    let background = p.borders.as_ref().and_then(fmt_border_set_stroke).map(|stroke| {
        format!("rect(width: 100% - 24pt, height: 100% - 24pt, stroke: {stroke})")
    });
    let header = render_running_story(
        &section.headers,
        p.different_first_page,
        doc.even_and_odd_headers,
        is_first_section,
        defaults,
        options,
        state,
        sec_notes,
        true,
    );
    let footer = render_running_story(
        &section.footers,
        p.different_first_page,
        doc.even_and_odd_headers,
        is_first_section,
        defaults,
        options,
        state,
        sec_notes,
        false,
    );
    PageRule { dimensions, flipped, margin, fill, numbering, background, header, footer }
}

#[allow(clippy::too_many_arguments)]
fn render_running_story(
    stories: &RunningStories,
    diff_first: bool,
    diff_even: bool,
    is_first_section: bool,
    defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    sec_notes: &mut Vec<Diagnostic>,
    is_header: bool,
) -> Option<String> {
    if stories.is_empty() {
        return None;
    }

    let name = if is_header { "header-label" } else { "footer-label" };
    let render_opt = |blocks: Option<&Vec<Block>>, state: &mut RenderState<'_>| -> String {
        blocks
            .map(|b| story_text::render_story(b, defaults, options, state, name).trim().to_string())
            .filter(|s| has_visible_typst_content(s))
            .unwrap_or_default()
    };

    let def_str = render_opt(stories.default.as_ref(), state);
    let mut first_str = if diff_first && is_first_section {
        Some(render_opt(stories.first.as_ref(), state))
    } else {
        None
    };
    let mut even_str = if diff_even && stories.even.is_some() {
        Some(render_opt(stories.even.as_ref(), state))
    } else {
        None
    };

    // Collapse branches that render identically to the default running story.
    if first_str.as_deref() == Some(def_str.as_str()) {
        first_str = None;
    }
    if even_str.as_deref() == Some(def_str.as_str()) {
        even_str = None;
    }

    if first_str.is_none() && even_str.is_none() {
        return if def_str.is_empty() {
            None
        } else {
            Some(wrap_content(&def_str))
        };
    }

    // Only warn about shared fixed margins when two distinct *non-empty* stories compete.
    if first_str.as_deref().is_some_and(|f| !f.is_empty()) && !def_str.is_empty() && !is_header {
        sec_notes.push(Diagnostic::new(DiagnosticCode::FirstFooterCommonMinimum, None));
    }
    if even_str.as_deref().is_some_and(|e| !e.is_empty()) && !def_str.is_empty() {
        sec_notes.push(Diagnostic::new(DiagnosticCode::EvenHeaderFooterCommonMargin, None));
    }

    let mut expr = String::from("context { ");
    if let Some(f) = first_str {
        expr.push_str(&format!("if here().page() == 1 {} else ", wrap_content(&f)));
    }
    if let Some(e) = even_str {
        expr.push_str(&format!("if calc.even(here().page()) {} else ", wrap_content(&e)));
    }
    expr.push_str(&format!("{} }}", wrap_content(&def_str)));
    Some(expr)
}

fn has_visible_typst_content(s: &str) -> bool {
    s.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty() && !trimmed.starts_with("//")
    })
}
