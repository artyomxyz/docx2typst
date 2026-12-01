//! Diagnostic aggregation and clean inline `// [docx]` comment formatting.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::options::CommentMode;

/// Maximum number of inline `// [docx]` notices emitted per diagnostic code in one document
/// (the first carries the full `// Option:` tip; up to 2 more with distinct details are 1-liners).
const MAX_INLINE_NOTES_PER_CODE: usize = 3;

/// Collects all document diagnostics (for structured JSON output and top-of-file summary).
#[derive(Debug, Default, Clone)]
pub struct DiagnosticBag {
    by_code: BTreeMap<DiagnosticCode, (usize, Option<String>)>,
    inline_emitted: HashMap<DiagnosticCode, usize>,
    inline_details_seen: HashSet<(DiagnosticCode, String)>,
}

/// Diagnostics kept in the top-of-file summary only (never emitted inline in body prose).
fn is_summary_only_in_inline_mode(code: DiagnosticCode) -> bool {
    matches!(
        code,
        DiagnosticCode::FieldCachedResult | DiagnosticCode::SectionBreakAsNewPage
    )
}

impl DiagnosticBag {
    pub fn record(&mut self, diag: &Diagnostic) {
        let entry = self.by_code.entry(diag.code).or_insert((0, None));
        entry.0 += diag.count.max(1);
        if entry.1.is_none() && diag.detail.is_some() {
            entry.1 = diag.detail.clone();
        }
    }

    pub fn record_all(&mut self, diags: &[Diagnostic]) {
        for d in diags {
            self.record(d);
        }
    }

    /// Format deduplicated inline `// [docx]` comments while capping repeated noise per code.
    /// The top-of-file summary always lists exact `(Nx)` totals for every diagnostic code.
    pub fn format_inline_notes(&mut self, notes: &[Diagnostic], mode: CommentMode) -> String {
        if mode != CommentMode::Inline || notes.is_empty() {
            return String::new();
        }
        let mut local_seen = HashSet::new();
        let mut lines = Vec::new();
        for d in notes {
            if is_summary_only_in_inline_mode(d.code) {
                continue;
            }
            let key = (d.code, d.detail.as_deref());
            if !local_seen.insert(key) {
                continue;
            }
            let emitted = self.inline_emitted.entry(d.code).or_insert(0);
            let detail_str = d.detail.as_deref().unwrap_or("");
            if *emitted == 0 {
                *emitted = 1;
                if !detail_str.is_empty() {
                    self.inline_details_seen.insert((d.code, detail_str.to_string()));
                    lines.push(format!("// [docx] {} ({detail_str})", d.message));
                } else {
                    lines.push(format!("// [docx] {}", d.message));
                }
                lines.push(format!("// Option: {}", d.typst_option));
            } else if *emitted < MAX_INLINE_NOTES_PER_CODE
                && !detail_str.is_empty()
                && self.inline_details_seen.insert((d.code, detail_str.to_string()))
            {
                *emitted += 1;
                lines.push(format!("// [docx] {} ({detail_str})", d.message));
            }
        }
        lines.join("\n")
    }

    pub fn into_vec(&self) -> Vec<Diagnostic> {
        let mut out: Vec<Diagnostic> = self
            .by_code
            .iter()
            .map(|(code, (count, detail))| {
                let mut d = Diagnostic::new(*code, detail.clone());
                d.count = *count;
                d
            })
            .collect();
        out.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.code.cmp(&b.code)));
        out
    }

    /// Render the compact top-of-file conversion summary comment.
    pub fn format_header_summary(&self, source_name: Option<&str>, version: &str, mode: CommentMode) -> String {
        let mut lines = Vec::new();
        match source_name {
            Some(name) => lines.push(format!("// Converted from {name} with docx2typst v{version}")),
            None => lines.push(format!("// Converted from DOCX with docx2typst v{version}")),
        }
        if mode == CommentMode::None || self.by_code.is_empty() {
            return lines.join("\n");
        }
        let summary = self.into_vec();
        let total: usize = summary.iter().map(|d| d.count).sum();
        let suffix = if mode == CommentMode::Inline && !self.inline_emitted.is_empty() {
            " (see inline `// [docx]` comments below for options)"
        } else {
            ""
        };
        lines.push(format!(
            "// Notes ({} distinct, {} total){suffix}:",
            summary.len(),
            total
        ));
        for d in summary.iter().take(12) {
            let count_tag = if d.count > 1 {
                format!(" ({}x)", d.count)
            } else {
                String::new()
            };
            lines.push(format!("//   - [{}]{count_tag}: {}", d.code.as_str(), d.message));
            if mode == CommentMode::Summary
                || (mode == CommentMode::Inline && is_summary_only_in_inline_mode(d.code))
            {
                lines.push(format!("//     Option: {}", d.typst_option));
            }
        }
        if summary.len() > 12 {
            lines.push(format!("//   - ... and {} more (see JSON diagnostics)", summary.len() - 12));
        }
        lines.join("\n")
    }
}

/// Format deduplicated inline `// [docx]` comments for a block/section/table.
pub fn format_inline_notes(notes: &[Diagnostic], mode: CommentMode) -> String {
    if mode != CommentMode::Inline || notes.is_empty() {
        return String::new();
    }
    let mut seen = HashSet::new();
    let mut lines = Vec::new();
    for d in notes {
        if is_summary_only_in_inline_mode(d.code) {
            continue;
        }
        let key = (d.code, d.detail.as_deref());
        if !seen.insert(key) {
            continue;
        }
        match &d.detail {
            Some(det) if !det.is_empty() => {
                lines.push(format!("// [docx] {} ({det})", d.message));
            }
            _ => {
                lines.push(format!("// [docx] {}", d.message));
            }
        }
        lines.push(format!("// Option: {}", d.typst_option));
    }
    lines.join("\n")
}
