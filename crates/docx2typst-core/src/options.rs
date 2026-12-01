//! Public conversion options and output structures.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::diagnostics::Diagnostic;

/// How unsupported or approximated Word features are surfaced in generated `.typ` files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentMode {
    /// Emit a compact top-of-file summary and deduplicated inline `// [docx]` comments
    /// with actionable Typst options right above each affected element.
    #[default]
    Inline,
    /// Emit only the compact top-of-file summary comment (no inline comments in body).
    Summary,
    /// Omit all diagnostic comments from `.typ` output (structured diagnostics are still returned).
    None,
}

/// Configuration for DOCX to Typst conversion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Directory prefix used in `#image("<asset_dir>/...")` references.
    pub asset_dir: String,
    /// Controls diagnostic/option comments emitted into the generated `.typ` source.
    pub comments: CommentMode,
    /// Optional source file name shown in the top-of-file header comment.
    pub source_name: Option<String>,
    /// Emit `#set page(...)` geometry (margins, paper size, headers/footers).
    pub emit_page_setup: bool,
    /// Emit document-level `#set text(...)` and `#set par(...)` typography defaults.
    pub emit_typography: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            asset_dir: "assets".to_string(),
            comments: CommentMode::Inline,
            source_name: None,
            emit_page_setup: true,
            emit_typography: true,
        }
    }
}

/// Summary metadata about the converted DOCX document.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DocumentMetadata {
    pub converter_version: String,
    pub sections: usize,
    pub assets: usize,
    pub compatibility_mode: u32,
    pub default_font: Option<String>,
    pub default_lang: Option<String>,
    pub diagnostic_count: usize,
}

/// Complete in-memory conversion output (WASM- and CLI-friendly).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionOutput {
    /// Generated idiomatic Typst source.
    pub typst: String,
    /// Extracted binary assets keyed by filename (relative to `Options::asset_dir`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub assets: BTreeMap<String, Vec<u8>>,
    /// Structured diagnostics for all unsupported or approximated Word features.
    pub diagnostics: Vec<Diagnostic>,
    /// High-level conversion metadata.
    pub metadata: DocumentMetadata,
}
