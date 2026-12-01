// Converted from diagnostics-showcase.docx with docx2typst v0.1.0
// Notes (3 distinct, 4 total) (see inline `// [docx]` comments below for options):
//   - [metafile-unsupported] (2x): Legacy Windows metafile (WMF/EMF) image is unsupported in pure Typst/WASM and was omitted.
//   - [field-cached-result]: Word field rendered using its cached static value.
//     Option: Replace with live Typst code such as `#context counter(page).display()` or `@label` cross-references.
//   - [toc-field-cached]: Word Table of Contents (TOC) field rendered as static cached text.

#set text(font: "Calibri", size: 11pt, lang: "en")

#set par(spacing: 7pt, leading: 0.40em)

#show heading: set block(above: 1.4em, below: 0.7em)

#show heading.where(level: 1): set text(size: 16pt, fill: rgb("#1E3A8A"))

#set page(
  paper: "a4",
  margin: 2cm,
)

#title[#text(size: 22pt, fill: rgb("#0F172A"), weight: "bold")[Diagnostics Showcase]]

When Word contains features that Typst cannot reproduce 1:1, docx2typst never silently drops them — it preserves cached content where possible and emits both structured JSON diagnostics and inline comments with concrete Typst alternatives.

= 1\. Bookmark-Scoped Table of Contents

// [docx] Word Table of Contents (TOC) field rendered as static cached text. (TOC \b "appendix_scope" \o "1-2")
// Option: Replace the static list with `#outline()` for an automatic, live Typst table of contents.

Appendix A — Legacy Schemas .... 4

= 2\. Legacy Windows Metafile (WMF)

// [docx] Legacy Windows metafile (WMF/EMF) image is unsupported in pure Typst/WASM and was omitted. (legacy-diagram.wmf)
// Option: Convert the WMF/EMF file externally to SVG or PNG, then insert `#image("assets/<name>.svg")`.

= 3\. Cached Dynamic Field

Document revision date: 2026-11-27
