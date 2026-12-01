//! Pure-Rust, WASM-ready DOCX to clean, idiomatic Typst converter.

pub mod diagnostics;
pub mod model;
pub mod options;
pub mod reader;
pub mod writer;

pub use diagnostics::{Diagnostic, DiagnosticCode, Severity};
pub use options::{CommentMode, ConversionOutput, DocumentMetadata, Options};

use thiserror::Error;

/// Crate version embedded in conversion metadata and header comments.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Errors returned when a DOCX archive cannot be read or parsed.
#[derive(Debug, Error)]
pub enum ConvertError {
    #[error("invalid DOCX ZIP archive: {0}")]
    InvalidZip(String),
    #[error("DOCX archive is missing word/document.xml")]
    MissingDocumentXml,
    #[error("malformed XML in DOCX: {0}")]
    InvalidXml(String),
}

/// Convert raw `.docx` bytes directly in memory into clean, idiomatic Typst,
/// extracted binary assets, and structured diagnostics.
pub fn convert(docx_bytes: &[u8], options: &Options) -> Result<ConversionOutput, ConvertError> {
    let doc = reader::read_docx(docx_bytes)?;
    Ok(writer::write_document(&doc, options))
}
