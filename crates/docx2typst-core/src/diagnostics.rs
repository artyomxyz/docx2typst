//! Structured diagnostics and actionable Typst tips for unsupported or approximated Word features.

use serde::{Deserialize, Serialize};

/// Severity of a conversion diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
}

/// Typed catalog of Word features that are unsupported or approximated in clean, idiomatic Typst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiagnosticCode {
    // --- Pagination, Sections & Headers/Footers ---
    ContinuousSectionGeometryInherited,
    ContinuousSectionStoryChangeDeferred,
    SectionBreakAsNewPage,
    FirstFooterCommonMinimum,
    EvenHeaderFooterCommonMargin,
    UnequalColumnWidthsApproximated,
    ContinuousColumnsApproximated,
    PageBreakInColumnsAsColumnBreak,
    LayoutBreakInContainerAsLineBreak,

    // --- Floats, Drawings & Media ---
    FloatingWrapApproximated,
    FloatingTableWrapApproximated,
    MetafileUnsupported,
    ExternalOrMissingImageOmitted,
    EmbeddedObjectPreviewOnly,
    EmbeddedDocumentOmitted,
    UnsupportedVectorShapeOmitted,
    UnsupportedLegacyShapeOmitted,
    DrawingEffectsOmitted,
    DrawingGradientApproximated,
    TextboxRotationOrDirectionUnsupported,
    DrawingWithoutSupportedContent,

    // --- Fields, Math & Links ---
    FieldCachedResult,
    TocFieldCached,
    EquationKeptAsLinearText,
    InternalOrUnsupportedLinkAsText,
    MacroButtonAsText,

    // --- Tables ---
    TableCellSpacingApproximated,
    PatternedTableShadingApproximated,
    TableConditionalStyleApproximated,
    TableTextDirectionApproximated,
    SpanningTableHeaderNotRepeated,

    // --- Lists, Notes & Borders ---
    UnsupportedNumberFormat,
    UnresolvedNumbering,
    SymbolFontCharacterApproximated,
    FootnotePageRestartUnsupported,
    FootnotesPlacedAtPageBottom,
    CustomNoteSeparatorUnsupported,
    EndnotesInColumns,
    ParagraphFrameInFlow,
    ParagraphBorderStyleApproximated,
    ParagraphBetweenBorderApproximated,

    // --- Typography & Tabs ---
    MultiStopTabApproximated,
    RtlLayoutApproximated,
    CyclicStyleInheritance,
    UnsupportedLanguageTagOmitted,
}

impl DiagnosticCode {
    /// Stable kebab-case identifier (matches JSON serialization).
    pub fn as_str(self) -> &'static str {
        use DiagnosticCode::*;
        match self {
            ContinuousSectionGeometryInherited => "continuous-section-geometry-inherited",
            ContinuousSectionStoryChangeDeferred => "continuous-section-story-change-deferred",
            SectionBreakAsNewPage => "section-break-as-new-page",
            FirstFooterCommonMinimum => "first-footer-common-minimum",
            EvenHeaderFooterCommonMargin => "even-header-footer-common-margin",
            UnequalColumnWidthsApproximated => "unequal-column-widths-approximated",
            ContinuousColumnsApproximated => "continuous-columns-approximated",
            PageBreakInColumnsAsColumnBreak => "page-break-in-columns-as-column-break",
            LayoutBreakInContainerAsLineBreak => "layout-break-in-container-as-line-break",
            FloatingWrapApproximated => "floating-wrap-approximated",
            FloatingTableWrapApproximated => "floating-table-wrap-approximated",
            MetafileUnsupported => "metafile-unsupported",
            ExternalOrMissingImageOmitted => "external-or-missing-image-omitted",
            EmbeddedObjectPreviewOnly => "embedded-object-preview-only",
            EmbeddedDocumentOmitted => "embedded-document-omitted",
            UnsupportedVectorShapeOmitted => "unsupported-vector-shape-omitted",
            UnsupportedLegacyShapeOmitted => "unsupported-legacy-shape-omitted",
            DrawingEffectsOmitted => "drawing-effects-omitted",
            DrawingGradientApproximated => "drawing-gradient-approximated",
            TextboxRotationOrDirectionUnsupported => "textbox-rotation-or-direction-unsupported",
            DrawingWithoutSupportedContent => "drawing-without-supported-content",
            FieldCachedResult => "field-cached-result",
            TocFieldCached => "toc-field-cached",
            EquationKeptAsLinearText => "equation-kept-as-linear-text",
            InternalOrUnsupportedLinkAsText => "internal-or-unsupported-link-as-text",
            MacroButtonAsText => "macrobutton-as-text",
            TableCellSpacingApproximated => "table-cell-spacing-approximated",
            PatternedTableShadingApproximated => "patterned-table-shading-approximated",
            TableConditionalStyleApproximated => "table-conditional-style-approximated",
            TableTextDirectionApproximated => "table-text-direction-approximated",
            SpanningTableHeaderNotRepeated => "spanning-table-header-not-repeated",
            UnsupportedNumberFormat => "unsupported-number-format",
            UnresolvedNumbering => "unresolved-numbering",
            SymbolFontCharacterApproximated => "symbol-font-character-approximated",
            FootnotePageRestartUnsupported => "footnote-page-restart-unsupported",
            FootnotesPlacedAtPageBottom => "footnotes-placed-at-page-bottom",
            CustomNoteSeparatorUnsupported => "custom-note-separator-unsupported",
            EndnotesInColumns => "endnotes-in-columns",
            ParagraphFrameInFlow => "paragraph-frame-in-flow",
            ParagraphBorderStyleApproximated => "paragraph-border-style-approximated",
            ParagraphBetweenBorderApproximated => "paragraph-between-border-approximated",
            MultiStopTabApproximated => "multi-stop-tab-approximated",
            RtlLayoutApproximated => "rtl-layout-approximated",
            CyclicStyleInheritance => "cyclic-style-inheritance",
            UnsupportedLanguageTagOmitted => "unsupported-language-tag-omitted",
        }
    }

    /// Default severity for this diagnostic.
    pub fn severity(self) -> Severity {
        use DiagnosticCode::*;
        match self {
            MetafileUnsupported
            | ExternalOrMissingImageOmitted
            | EmbeddedDocumentOmitted
            | UnsupportedVectorShapeOmitted
            | UnsupportedLegacyShapeOmitted
            | EquationKeptAsLinearText
            | FloatingWrapApproximated
            | FloatingTableWrapApproximated
            | UnequalColumnWidthsApproximated
            | ContinuousSectionGeometryInherited
            | ContinuousSectionStoryChangeDeferred
            | FootnotePageRestartUnsupported
            | TableTextDirectionApproximated
            | UnresolvedNumbering => Severity::Warning,
            _ => Severity::Info,
        }
    }

    /// Human-readable explanation of the Word feature limitation.
    pub fn message(self) -> &'static str {
        use DiagnosticCode::*;
        match self {
            ContinuousSectionGeometryInherited => {
                "Continuous Word section changed page margins mid-page; Typst applies page margins across page breaks."
            }
            ContinuousSectionStoryChangeDeferred => {
                "Continuous Word section changed headers/footers mid-page; kept the active sheet's running header/footer."
            }
            SectionBreakAsNewPage => {
                "Word section break converted to a standard Typst page break."
            }
            FirstFooterCommonMinimum => {
                "First page and following pages use different header/footer content; Typst shares one fixed page margin."
            }
            EvenHeaderFooterCommonMargin => {
                "Odd and even pages use different headers/footers; Typst shares one fixed page margin."
            }
            UnequalColumnWidthsApproximated => {
                "Word section uses unequal column widths; Typst `#columns` uses equal tracks."
            }
            ContinuousColumnsApproximated => {
                "Word continuous multi-column section rendered with `#columns(...)`; column balancing may differ from Word."
            }
            PageBreakInColumnsAsColumnBreak => {
                "Page break inside a multi-column region mapped to `#colbreak()`."
            }
            LayoutBreakInContainerAsLineBreak => {
                "Page or column break inside nested content rendered as a line break."
            }
            FloatingWrapApproximated => {
                "Floating Word image/object text wrap is not native in Typst; placed inline in flow."
            }
            FloatingTableWrapApproximated => {
                "Floating Word table wrap positioned inline in flow."
            }
            MetafileUnsupported => {
                "Legacy Windows metafile (WMF/EMF) image is unsupported in pure Typst/WASM and was omitted."
            }
            ExternalOrMissingImageOmitted => {
                "External or missing DOCX image reference could not be embedded and was omitted."
            }
            EmbeddedObjectPreviewOnly => {
                "Embedded OLE object kept only its static preview image (if available)."
            }
            EmbeddedDocumentOmitted => {
                "Embedded sub-document (`altChunk`) is not supported and was omitted."
            }
            UnsupportedVectorShapeOmitted => {
                "Complex DrawingML vector shape/SmartArt/chart could not be converted natively and was omitted."
            }
            UnsupportedLegacyShapeOmitted => {
                "Legacy VML vector shape could not be converted natively and was omitted."
            }
            DrawingEffectsOmitted => {
                "Word drawing visual effects (shadows, glow, 3D) were omitted."
            }
            DrawingGradientApproximated => {
                "Word gradient fill simplified to a solid fallback color."
            }
            TextboxRotationOrDirectionUnsupported => {
                "Word textbox rotation or vertical text direction was simplified to horizontal text."
            }
            DrawingWithoutSupportedContent => {
                "Drawing container had no supported image or text content and was omitted."
            }
            FieldCachedResult => {
                "Word field rendered using its cached static value."
            }
            TocFieldCached => {
                "Word Table of Contents (TOC) field rendered as static cached text."
            }
            EquationKeptAsLinearText => {
                "Word equation (OMML) extracted as plain linear text."
            }
            InternalOrUnsupportedLinkAsText => {
                "Internal bookmark or unsupported hyperlink target kept as plain text."
            }
            MacroButtonAsText => {
                "Word MACROBUTTON field rendered as its display label."
            }
            TableCellSpacingApproximated => {
                "Word cell spacing (`tblCellSpacing`) approximated using table cell inset."
            }
            PatternedTableShadingApproximated => {
                "Patterned Word table shading simplified to a solid fill."
            }
            TableConditionalStyleApproximated => {
                "Word conditional table banding/first-column styling partially approximated."
            }
            TableTextDirectionApproximated => {
                "Vertical table cell text direction approximated using `#rotate(...)` or horizontal flow."
            }
            SpanningTableHeaderNotRepeated => {
                "Rowspan crossing the table header boundary prevented repeating `table.header`."
            }
            UnsupportedNumberFormat => {
                "Word list numbering format approximated with standard Typst numbering."
            }
            UnresolvedNumbering => {
                "List numbering definition was missing from `numbering.xml`; rendered as a plain paragraph."
            }
            SymbolFontCharacterApproximated => {
                "Private-use symbol font glyph mapped to a standard Unicode fallback."
            }
            FootnotePageRestartUnsupported => {
                "Per-page footnote numbering restart is not built into Typst; using continuous numbering."
            }
            FootnotesPlacedAtPageBottom => {
                "Word footnotes configured beneath text are placed at page bottom in Typst."
            }
            CustomNoteSeparatorUnsupported => {
                "Custom Word footnote/endnote separator simplified to standard rule."
            }
            EndnotesInColumns => {
                "Endnotes placed after the multi-column region rather than inside narrow columns."
            }
            ParagraphFrameInFlow => {
                "Legacy Word positioned paragraph frame (`w:framePr`) rendered in normal text flow."
            }
            ParagraphBorderStyleApproximated => {
                "Decorative Word paragraph border style mapped to a standard Typst stroke."
            }
            ParagraphBetweenBorderApproximated => {
                "Word `between` border across consecutive paragraphs simplified."
            }
            MultiStopTabApproximated => {
                "Custom multi-stop Word tab layout approximated with spaces or `#h(...)`."
            }
            RtlLayoutApproximated => {
                "Right-to-left (BiDi) paragraph layout uses Typst `dir: rtl`; mixed-script punctuation may differ."
            }
            CyclicStyleInheritance => {
                "Cyclic `basedOn` style reference detected in `styles.xml` and broken safely."
            }
            UnsupportedLanguageTagOmitted => {
                "Unrecognized Word language tag omitted from `#set text(lang: ...)`."
            }
        }
    }

    /// Actionable Typst option or tip shown alongside the warning comment.
    pub fn typst_option(self) -> &'static str {
        use DiagnosticCode::*;
        match self {
            ContinuousSectionGeometryInherited => {
                "Insert `#pagebreak()` + `#set page(margin: ...)` or wrap the section in `#pad(x: ...)[...]`."
            }
            ContinuousSectionStoryChangeDeferred => {
                "Insert `#pagebreak()` before `#set page(header: ..., footer: ...)` to switch headers/footers."
            }
            SectionBreakAsNewPage => {
                "Use `#pagebreak(to: \"odd\")` or `#pagebreak(to: \"even\")` if blank backing pages are desired."
            }
            FirstFooterCommonMinimum | EvenHeaderFooterCommonMargin => {
                "Adjust `#set page(margin: (top: ..., bottom: ...))` if running headers/footers overlap body text."
            }
            UnequalColumnWidthsApproximated => {
                "For fixed unequal columns, replace `#columns(...)` with `#grid(columns: (1fr, 2fr), gutter: 18pt, [...], [...])`."
            }
            ContinuousColumnsApproximated => {
                "Wrap specific balanced regions in `#columns(2)[...]` or use `#grid(...)` for exact column breaks."
            }
            PageBreakInColumnsAsColumnBreak => {
                "Close `#columns(...)` before `#pagebreak()` if a full page break was intended."
            }
            LayoutBreakInContainerAsLineBreak => {
                "Move the break outside the enclosing element to control pagination."
            }
            FloatingWrapApproximated => {
                "Use `#grid(columns: (auto, 1fr), gutter: 1em, image(...), [...])` for side-by-side layout, or `#place(...)` for fixed placement."
            }
            FloatingTableWrapApproximated => {
                "Wrap with `#place(...)` or `#grid(...)` if text should sit beside this table."
            }
            MetafileUnsupported => {
                "Convert the WMF/EMF file externally to SVG or PNG, then insert `#image(\"assets/<name>.svg\")`."
            }
            ExternalOrMissingImageOmitted => {
                "Provide the image file locally and insert `#image(\"path/to/image.png\")`."
            }
            EmbeddedObjectPreviewOnly => {
                "Replace with native Typst content (e.g., `#table(...)` for spreadsheets) or a higher-res SVG/PNG."
            }
            EmbeddedDocumentOmitted => {
                "Convert the embedded document separately and `#include \"part.typ\"`."
            }
            UnsupportedVectorShapeOmitted | UnsupportedLegacyShapeOmitted | DrawingWithoutSupportedContent => {
                "Recreate using Typst `#rect`, `#line`, `#curve`, or CeTZ, or export the graphic as SVG and use `#image(...)`."
            }
            DrawingEffectsOmitted => {
                "Add `#box(stroke: ..., fill: ...)` or export stylized artwork as SVG/PNG."
            }
            DrawingGradientApproximated => {
                "Replace the solid color with `gradient.linear(...)` if a gradient fill is needed."
            }
            TextboxRotationOrDirectionUnsupported => {
                "Wrap the box in `#rotate(-90deg, reflow: true)[...]` if rotated text is desired."
            }
            FieldCachedResult => {
                "Replace with live Typst code such as `#context counter(page).display()` or `@label` cross-references."
            }
            TocFieldCached => {
                "Replace the static list with `#outline()` for an automatic, live Typst table of contents."
            }
            EquationKeptAsLinearText => {
                "Rewrite using native Typst math syntax, e.g. `$ E = m c^2 $`."
            }
            InternalOrUnsupportedLinkAsText => {
                "Add `<my-label>` on the target heading and use `#link(<my-label>)[...]` or `@my-label`."
            }
            MacroButtonAsText => {
                "Edit the plain text directly; Word macros do not execute in Typst."
            }
            TableCellSpacingApproximated => {
                "Add `column-gutter` / `row-gutter` on `#table(...)` for separated cell borders."
            }
            PatternedTableShadingApproximated => {
                "Use `tiling(...)` on `table.cell(fill: ...)` if a hatch/dot pattern is required."
            }
            TableConditionalStyleApproximated => {
                "Use `fill: (_, y) => if calc.odd(y) { luma(245) }` on `#table(...)` for clean alternating row shading."
            }
            TableTextDirectionApproximated => {
                "Wrap cell content with `#rotate(-90deg, reflow: true)[...]` for vertical headers."
            }
            SpanningTableHeaderNotRepeated => {
                "Split the rowspan so header rows are self-contained inside `table.header(...)`."
            }
            UnsupportedNumberFormat => {
                "Customize numbering with `#set enum(numbering: \"1.a)\")` or a custom numbering function."
            }
            UnresolvedNumbering => {
                "Convert to a native Typst `-` bullet or `+` numbered list if list formatting was intended."
            }
            SymbolFontCharacterApproximated => {
                "Replace with a standard Unicode glyph or `#sym.*` symbol."
            }
            FootnotePageRestartUnsupported => {
                "Reset manually where needed with `#counter(footnote).update(0)`."
            }
            FootnotesPlacedAtPageBottom => {
                "Typst places `#footnote[...]` at page bottom; use inline notes or margin notes for beneath-text notes."
            }
            CustomNoteSeparatorUnsupported => {
                "Customize via `#set footnote.entry(separator: line(length: 30%, stroke: 0.5pt))`."
            }
            EndnotesInColumns => {
                "Move the endnotes heading/list inside or outside `#columns(...)` as preferred."
            }
            ParagraphFrameInFlow => {
                "Use `#place(...)` or `#grid(...)` if floating sidebar placement is desired."
            }
            ParagraphBorderStyleApproximated | ParagraphBetweenBorderApproximated => {
                "Adjust `#block(stroke: (paint: ..., thickness: ..., dash: ...), inset: ...)` to taste."
            }
            MultiStopTabApproximated => {
                "For aligned columns, replace tabbed lines with `#grid(columns: (...), ...)` or `#table(...)`."
            }
            RtlLayoutApproximated => {
                "Wrap mixed-direction spans with `#text(dir: ltr)[...]` or `#text(dir: rtl)[...]` if punctuation reorders."
            }
            CyclicStyleInheritance => {
                "Verify paragraph styling manually; the source DOCX had circular style definitions."
            }
            UnsupportedLanguageTagOmitted => {
                "Set an explicit ISO-639 language code with `#set text(lang: \"en\")`."
            }
        }
    }
}

/// A concrete diagnostic instance emitted during conversion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub severity: Severity,
    pub message: String,
    pub typst_option: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Number of occurrences collapsed into this summary entry (1 for node-level notes).
    pub count: usize,
}

impl Diagnostic {
    pub fn new(code: DiagnosticCode, detail: Option<String>) -> Self {
        Self {
            code,
            severity: code.severity(),
            message: code.message().to_string(),
            typst_option: code.typst_option().to_string(),
            detail,
            count: 1,
        }
    }
}
