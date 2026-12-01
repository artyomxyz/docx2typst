//! Clean, immutable, strongly-typed intermediate representation (IR) for DOCX documents.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::diagnostics::Diagnostic;

/// Complete parsed DOCX document, ready for Typst serialization.
#[derive(Debug, Clone, Default)]
pub struct Document {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub keywords: Vec<String>,
    pub sections: Vec<Section>,
    pub defaults: TextStyle,
    pub paragraph_defaults: ParagraphStyle,
    pub assets: BTreeMap<String, Vec<u8>>,
    pub compatibility_mode: u32,
    pub page_fill: Option<String>,
    pub even_and_odd_headers: bool,
    pub mirror_margins: bool,
    pub endnotes: Vec<EndnoteEntry>,
    pub diagnostics: Vec<Diagnostic>,
}

/// A collected endnote referenced in body flow.
#[derive(Debug, Clone)]
pub struct EndnoteEntry {
    pub id: String,
    pub number: usize,
    pub custom_mark: Option<String>,
    pub blocks: Vec<Block>,
}

/// A Word section (`w:sectPr`) with its body blocks and running headers/footers.
#[derive(Debug, Clone)]
pub struct Section {
    pub page: PageSetup,
    pub blocks: Vec<Block>,
    pub headers: RunningStories,
    pub footers: RunningStories,
    pub notes: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Default)]
pub struct RunningStories {
    pub default: Option<Vec<Block>>,
    pub first: Option<Vec<Block>>,
    pub even: Option<Vec<Block>>,
}

impl RunningStories {
    pub fn is_empty(&self) -> bool {
        self.default.as_ref().is_none_or(Vec::is_empty)
            && self.first.as_ref().is_none_or(Vec::is_empty)
            && self.even.as_ref().is_none_or(Vec::is_empty)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SectionBreak {
    #[default]
    NextPage,
    Continuous,
    OddPage,
    EvenPage,
    NextColumn,
}

/// Physical page geometry and section layout properties (in points).
#[derive(Debug, Clone)]
pub struct PageSetup {
    pub width: f64,
    pub height: f64,
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
    pub header_dist: f64,
    pub footer_dist: f64,
    pub landscape: bool,
    pub columns: usize,
    pub column_gutter: f64,
    pub unequal_columns: bool,
    pub different_first_page: bool,
    pub break_kind: SectionBreak,
    pub page_number_start: Option<u32>,
    pub page_number_format: NumberFormat,
    pub borders: Option<BorderSet>,
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            width: 612.0,
            height: 792.0,
            top: 72.0,
            bottom: 72.0,
            left: 72.0,
            right: 72.0,
            header_dist: 36.0,
            footer_dist: 36.0,
            landscape: false,
            columns: 1,
            column_gutter: 36.0,
            unequal_columns: false,
            different_first_page: false,
            break_kind: SectionBreak::NextPage,
            page_number_start: None,
            page_number_format: NumberFormat::Decimal,
            borders: None,
        }
    }
}

/// Top-level or cell-level flow block.
#[derive(Debug, Clone)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
}

impl Block {
    pub fn notes(&self) -> &[Diagnostic] {
        match self {
            Block::Paragraph(p) => &p.notes,
            Block::Table(t) => &t.notes,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParagraphRole {
    #[default]
    Normal,
    Title,
    Quote,
    Code,
    Caption,
}

#[derive(Debug, Clone, Default)]
pub struct Paragraph {
    pub inlines: Vec<Inline>,
    pub style: ParagraphStyle,
    pub text_style: TextStyle,
    pub heading_level: Option<u8>,
    pub role: ParagraphRole,
    /// A Word contents heading keeps its presentation and is excluded from the outline.
    pub is_toc_title: bool,
    pub list: Option<ListInfo>,
    pub style_name: Option<String>,
    pub bookmarks: Vec<String>,
    pub notes: Vec<Diagnostic>,
}

impl Paragraph {
    pub fn is_empty(&self) -> bool {
        self.inlines.is_empty() && self.list.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineSpacing {
    /// Multiplier (e.g. `1.15`, `1.5`, `2.0`).
    Multiple(u32), // stored as 240ths of a line (240 = single, 360 = 1.5x, 480 = double)
    /// Exact line height in points (stored as tenths of a pt for Eq/Hash convenience).
    Exact(u32),
    /// Minimum line height in points (tenths of a pt).
    AtLeast(u32),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParagraphStyle {
    pub align: Option<Alignment>,
    pub before: Option<f64>,
    pub after: Option<f64>,
    pub line_spacing: Option<LineSpacing>,
    pub left_indent: Option<f64>,
    pub right_indent: Option<f64>,
    pub first_line_indent: Option<f64>,
    pub hanging_indent: Option<f64>,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub page_break_before: bool,
    pub contextual_spacing: bool,
    pub rtl: bool,
    pub shading: Option<String>,
    pub borders: Option<BorderSet>,
    pub tabs: Vec<TabStop>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabStop {
    pub position: f64,
    pub align: TabAlign,
    pub leader: TabLeader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabAlign {
    Left,
    Center,
    Right,
    Decimal,
    Clear,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabLeader {
    #[default]
    None,
    Dot,
    Hyphen,
    Underscore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerticalScript {
    Superscript,
    Subscript,
}

/// OOXML run properties that vary by script. The reader selects the applicable
/// font and language before placing text spans in the document.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptFont {
    pub face: Option<String>,
    /// An Office theme can leave its generic face empty and supply separate
    /// typefaces per ISO 15924 script. The same table is shared by all runs.
    pub supplemental: Option<Arc<BTreeMap<String, String>>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptTypography {
    pub high_ansi_font: Option<String>,
    pub east_asian_font: Option<ScriptFont>,
    pub complex_font: Option<ScriptFont>,
    pub east_asian_language: Option<String>,
    pub complex_language: Option<String>,
    pub complex_script: Option<bool>,
    pub rtl: Option<bool>,
    pub east_asian_hint: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextStyle {
    pub font: Option<String>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub small_caps: Option<bool>,
    pub all_caps: Option<bool>,
    pub color: Option<String>,
    pub highlight: Option<String>,
    pub vertical: Option<VerticalScript>,
    pub lang: Option<String>,
    pub scripts: Option<Arc<ScriptTypography>>,
    pub vanish: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NumberFormat {
    #[default]
    Decimal,
    LowerRoman,
    UpperRoman,
    LowerLetter,
    UpperLetter,
    Bullet,
    None,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListInfo {
    pub num_id: String,
    pub level: u8,
    pub format: NumberFormat,
    pub pattern: String,
    pub start: u32,
    /// Resolved item number in document order (for numbered lists).
    pub counter: u32,
    pub bullet_char: Option<String>,
}

/// Heading levels and named paragraph styles included in a live table of contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocSpec {
    pub levels: Option<(u8, u8)>,
    pub styles: Vec<(String, u8)>,
}

#[derive(Debug, Clone)]
pub enum Inline {
    Text {
        text: String,
        style: TextStyle,
    },
    LineBreak,
    PageBreak,
    ColumnBreak,
    Tab,
    Link {
        target: String,
        children: Vec<Inline>,
    },
    InternalLink {
        anchor: String,
        children: Vec<Inline>,
    },
    Math {
        body: String,
        display: bool,
    },
    Image {
        asset_name: String,
        width: Option<f64>,
        height: Option<f64>,
        alt: Option<String>,
        floating: bool,
    },
    Footnote {
        blocks: Vec<Block>,
        custom_mark: Option<String>,
    },
    EndnoteRef {
        number: usize,
        custom_mark: Option<String>,
    },
    PageNumber,
    TotalPages,
    TableOfContents(TocSpec),
    Checkbox {
        checked: bool,
    },
    TextBox {
        blocks: Vec<Block>,
        width: Option<f64>,
        fill: Option<String>,
        stroke: Option<Border>,
    },
    /// Inline placeholder for an omitted unsupported element so its comment stays anchored.
    Unsupported(Diagnostic),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Border {
    pub color: Option<String>,
    pub width: f64,
    pub style: BorderStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
    Double,
    None,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BorderSet {
    pub top: Option<Border>,
    pub bottom: Option<Border>,
    pub left: Option<Border>,
    pub right: Option<Border>,
    pub inside_h: Option<Border>,
    pub inside_v: Option<Border>,
}

impl BorderSet {
    pub fn has_any(&self) -> bool {
        [&self.top, &self.bottom, &self.left, &self.right, &self.inside_h, &self.inside_v]
            .into_iter()
            .any(|b| b.as_ref().is_some_and(|b| b.style != BorderStyle::None && b.width > 0.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerticalAlign {
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    pub column_widths: Vec<f64>,
    pub rows: Vec<TableRow>,
    pub borders: BorderSet,
    pub cell_margins: CellMargins,
    pub align: Option<Alignment>,
    pub rtl: bool,
    pub notes: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellMargins {
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

impl Default for CellMargins {
    fn default() -> Self {
        Self {
            top: 0.0,
            bottom: 0.0,
            left: 5.4,
            right: 5.4,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
    pub is_header: bool,
    pub height: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct TableCell {
    pub blocks: Vec<Block>,
    pub col_span: usize,
    pub row_span: usize,
    pub width: Option<f64>,
    pub fill: Option<String>,
    pub borders: BorderSet,
    pub vertical_align: Option<VerticalAlign>,
    pub margins: Option<CellMargins>,
    pub vertical_text: bool,
}
