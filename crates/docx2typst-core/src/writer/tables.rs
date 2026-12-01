//! Native, idiomatic Typst `#table(...)` writer.

use std::collections::BTreeMap;

use crate::model::{
    Alignment, Block, BorderStyle, CellMargins, Document, Inline, Table, TableCell, TableRow,
    TextStyle, VerticalAlign,
};
use crate::options::Options;
use crate::writer::{RenderState, WriterState};
use crate::writer::blocks::{
    FlowContext, effective_paragraph_shading, is_visually_empty, render_blocks_in,
    render_blocks_lifted_align,
};
use crate::writer::escape::{
    fmt_alignment, fmt_border, fmt_border_set_stroke, fmt_border_set_stroke_explicit_sides,
    fmt_pt, indent_lines, wrap_content,
};

/// Shared arguments that would otherwise be repeated at multiple table calls.
#[derive(Default)]
pub(super) struct TableDefaults {
    inset: Option<String>,
    stroke: Option<String>,
}

impl TableDefaults {
    pub fn collect(doc: &Document, emit_page_setup: bool) -> Self {
        let mut insets = BTreeMap::new();
        let mut strokes = BTreeMap::new();
        super::visit::document_blocks(doc, emit_page_setup, |block| {
            if let Block::Table(table) = block {
                if !table.rows.is_empty() {
                    *insets.entry(format_inset(table.cell_margins)).or_insert(0) += 1;
                    let stroke = hoisted_cell_only_stroke(table)
                        .unwrap_or_else(|| table_stroke(table));
                    *strokes.entry(stroke).or_insert(0) += 1;
                }
            }
        });
        Self {
            inset: most_repeated(insets),
            stroke: most_repeated(strokes),
        }
    }

    pub fn rule(&self) -> Option<String> {
        let mut args = Vec::new();
        if let Some(inset) = &self.inset {
            args.push(format!("inset: {inset}"));
        }
        if let Some(stroke) = &self.stroke {
            args.push(format!("stroke: {stroke}"));
        }
        (!args.is_empty()).then(|| format!("#set table({})", args.join(", ")))
    }
}

fn most_repeated(counts: BTreeMap<String, usize>) -> Option<String> {
    counts.into_iter()
        .filter(|(_, count)| *count > 1)
        .max_by_key(|(_, count)| *count)
        .map(|(value, _)| value)
}

pub fn render_table(
    table: &Table,
    base_style: &TextStyle,
    options: &Options,
    state: &mut WriterState,
) -> String {
    render_table_in(table, base_style, options, &mut state.render_state())
}

pub(super) fn render_table_in(
    table: &Table,
    base_style: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
) -> String {
    state.diagnostics.record_all(&table.notes);
    let comments = state.diagnostics.format_inline_notes(&table.notes, options.comments);

    if table.rows.is_empty() {
        return comments;
    }

    // Determine effective column count safely (never 0, never less than widest row)
    let max_row_cols = table
        .rows
        .iter()
        .map(|r| r.cells.iter().map(|c| c.col_span.max(1)).sum::<usize>())
        .max()
        .unwrap_or(1);
    let col_count = table.column_widths.len().max(max_row_cols).max(1);

    let columns_arg = format_columns(&table.column_widths, col_count);

    let mut args = vec![format!("columns: {columns_arg}")];

    if let Some(rows_arg) = format_fillable_row_heights(&table.rows) {
        args.push(format!("rows: {rows_arg}"));
    }

    let inset = format_inset(table.cell_margins);
    if state.table_defaults.inset.as_ref() != Some(&inset) {
        args.push(format!("inset: {inset}"));
    }
    let hoisted_cell_stroke = hoisted_cell_only_stroke(table);
    let stroke = hoisted_cell_stroke
        .clone()
        .unwrap_or_else(|| table_stroke(table));
    if state.table_defaults.stroke.as_ref() != Some(&stroke) {
        args.push(format!("stroke: {stroke}"));
    }

    // Lift single-paragraph horizontal alignment and combine with vertical alignment.
    let default_align = state.default_align;
    let page_is_white = state.page_is_white;
    let cell_aligns: Vec<Vec<Option<String>>> = table
        .rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| combined_cell_alignment(cell, default_align, page_is_white))
                .collect()
        })
        .collect();

    let table_align_spec = compute_table_alignment(table, &cell_aligns, col_count);
    if let Some(align_arg) = table_align_spec.table_arg() {
        args.push(format!("align: {align_arg}"));
    }

    let mut header_count = table.rows.iter().take_while(|r| r.is_header).count();
    if header_count == table.rows.len() {
        header_count = 0;
    }

    let hoisted_header_fill = uniform_header_fill(table, header_count, page_is_white);
    let hoisted_fill_rows = hoisted_header_fill.as_ref().map(|(n, _)| *n).unwrap_or(0);
    if let Some((rows_n, hex)) = &hoisted_header_fill {
        let cond = if *rows_n == 1 {
            "y == 0".to_string()
        } else {
            format!("y < {rows_n}")
        };
        args.push(format!("fill: (_, y) => if {cond} {{ rgb(\"#{hex}\") }}"));
    }

    let hoist_header_bold = should_hoist_header_bold(table, header_count, base_style);
    let mut header_bold_base = base_style.clone();
    if hoist_header_bold {
        header_bold_base.bold = Some(true);
    }

    let (headers, body) = table.rows.split_at(header_count);
    let mut render_row = |row_idx: usize, row: &TableRow| {
        let row_base = if hoist_header_bold && row_idx == 0 {
            &header_bold_base
        } else {
            base_style
        };
        let suppress_fill = row_idx < hoisted_fill_rows;
        let cells: Vec<_> = row
            .cells
            .iter()
            .enumerate()
            .map(|(col_idx, cell)| {
                let lifted_horiz =
                    cell_liftable_horiz(cell, default_align, page_is_white).is_some();
                let cell_align = cell_aligns[row_idx][col_idx].as_deref();
                let hoisted_align = table_align_spec.for_cell(col_idx);
                render_cell(
                    cell,
                    row_base,
                    options,
                    state,
                    lifted_horiz,
                    cell_align,
                    hoisted_align,
                    hoisted_cell_stroke.as_deref(),
                    suppress_fill,
                )
            })
            .collect();
        // Leave room for the indentation and final comma within a 100-column line.
        let short = cells.iter().all(|c| !c.contains('\n'))
            && cells.iter().map(|c| c.chars().count() + 2).sum::<usize>() <= 96;
        cells.join(if short { ", " } else { ",\n" })
    };
    if !headers.is_empty() {
        let rows: Vec<_> = headers
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.cells.is_empty())
            .map(|(r_idx, row)| render_row(r_idx, row))
            .collect();
        args.push(format!("table.header(\n{}\n)", indent_lines(&rows.join(",\n"), 2)));
    }
    args.extend(
        body.iter()
            .enumerate()
            .filter(|(_, r)| !r.cells.is_empty())
            .map(|(idx, row)| render_row(header_count + idx, row)),
    );

    let mut rendered = format!("#table(\n{},\n)", indent_lines(&args.join(",\n"), 2));

    if let Some(align) = table.align.filter(|a| matches!(a, Alignment::Center | Alignment::Right)) {
        if hoist_header_bold {
            rendered = format!(
                "#align({})[\n  #show table.cell.where(y: 0): strong\n{}\n]",
                fmt_alignment(align),
                indent_lines(&rendered, 2),
            );
        } else {
            rendered = format!("#align({})[\n{}\n]", fmt_alignment(align), indent_lines(&rendered, 2));
        }
    } else if hoist_header_bold {
        rendered = format!(
            "#[\n  #show table.cell.where(y: 0): strong\n{}\n]",
            indent_lines(&rendered, 2),
        );
    }

    if comments.is_empty() {
        rendered
    } else {
        format!("{comments}\n{rendered}")
    }
}

enum TableAlignSpec {
    None,
    Uniform(String),
    PerColumn(Vec<Option<String>>),
}

impl TableAlignSpec {
    fn table_arg(&self) -> Option<String> {
        match self {
            Self::None => None,
            Self::Uniform(a) => Some(a.clone()),
            Self::PerColumn(cols) => {
                let items: Vec<&str> = cols.iter().map(|c| c.as_deref().unwrap_or("auto")).collect();
                Some(format!("({})", items.join(", ")))
            }
        }
    }

    fn for_cell(&self, col_idx: usize) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Uniform(a) => Some(a.as_str()),
            Self::PerColumn(cols) => cols.get(col_idx).and_then(|c| c.as_deref()),
        }
    }
}

fn compute_table_alignment(
    table: &Table,
    cell_aligns: &[Vec<Option<String>>],
    col_count: usize,
) -> TableAlignSpec {
    let mut flat = cell_aligns.iter().flat_map(|row| row.iter());
    if let Some(Some(first)) = flat.next() {
        if flat.all(|a| a.as_deref() == Some(first.as_str())) {
            return TableAlignSpec::Uniform(first.clone());
        }
    }
    // Per-column alignment hoisting for clean multi-row rectangular grids (no spans).
    let rectangular = table.rows.len() >= 2
        && col_count >= 2
        && table
            .rows
            .iter()
            .all(|r| r.cells.len() == col_count && r.cells.iter().all(|c| c.col_span <= 1 && c.row_span <= 1));
    if !rectangular {
        return TableAlignSpec::None;
    }
    let mut col_aligns: Vec<Option<String>> = vec![None; col_count];
    for (c, slot) in col_aligns.iter_mut().enumerate() {
        let mut candidate: Option<&str> = None;
        let mut matches = 0usize;
        let mut ok = true;
        for (r, row) in table.rows.iter().enumerate() {
            let cell = &row.cells[c];
            let a = cell_aligns[r][c].as_deref();
            if cell_is_empty(cell) && a.is_none() {
                continue;
            }
            match (candidate, a) {
                (None, Some(val)) => {
                    candidate = Some(val);
                    matches += 1;
                }
                (Some(prev), Some(val)) if prev == val => {
                    matches += 1;
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && matches >= 2 {
            *slot = candidate.map(str::to_string);
        }
    }
    if col_aligns.iter().any(Option::is_some) {
        TableAlignSpec::PerColumn(col_aligns)
    } else {
        TableAlignSpec::None
    }
}

fn cell_is_empty(cell: &TableCell) -> bool {
    cell.blocks
        .iter()
        .all(|b| matches!(b, Block::Paragraph(p) if is_visually_empty(p)))
}

fn cell_liftable_horiz(
    cell: &TableCell,
    default_align: Alignment,
    page_is_white: bool,
) -> Option<&'static str> {
    if cell.blocks.len() != 1 || cell.vertical_text {
        return None;
    }
    let Block::Paragraph(p) = &cell.blocks[0] else {
        return None;
    };
    if p.heading_level.is_some()
        || p.list.is_some()
        || p.style.rtl
        || p.style.page_break_before
        || is_visually_empty(p)
        || p.inlines
            .iter()
            .any(|i| matches!(i, Inline::PageBreak | Inline::ColumnBreak))
        || p.style.borders.as_ref().and_then(fmt_border_set_stroke).is_some()
        || effective_paragraph_shading(p, page_is_white).is_some()
        || p.style.left_indent.unwrap_or(0.0) > 1.0
        || p.style.right_indent.unwrap_or(0.0) > 1.0
    {
        return None;
    }
    match p.style.align {
        Some(align @ (Alignment::Center | Alignment::Right)) if align != default_align => {
            Some(fmt_alignment(align))
        }
        _ => None,
    }
}

fn combined_cell_alignment(
    cell: &TableCell,
    default_align: Alignment,
    page_is_white: bool,
) -> Option<String> {
    let h = cell_liftable_horiz(cell, default_align, page_is_white);
    let v = cell_alignment(cell);
    match (h, v) {
        (Some(h), Some(v)) => Some(format!("{h} + {v}")),
        (Some(h), None) => Some(h.to_string()),
        (None, Some(v)) => Some(v.to_string()),
        (None, None) => None,
    }
}

fn effective_cell_fill(cell: &TableCell, page_is_white: bool) -> Option<&str> {
    cell.fill
        .as_deref()
        .filter(|f| !(page_is_white && f.eq_ignore_ascii_case("FFFFFF")))
}

/// If a table has no table-level borders (`tblBorders`) and >= 60% of cells share the exact
/// same explicit border stroke (with at least 2 cells, or 100% of cells), hoist that mode
/// stroke to `#table(stroke: ...)` and emit overrides only on dissenting cells.
fn hoisted_cell_only_stroke(table: &Table) -> Option<String> {
    if table.borders.has_any() {
        return None;
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_cells = 0usize;
    for row in &table.rows {
        for cell in &row.cells {
            total_cells += 1;
            if let Some(s) = fmt_border_set_stroke(&cell.borders) {
                *counts.entry(s).or_insert(0) += 1;
            }
        }
    }
    if total_cells == 0 {
        return None;
    }
    let (best_stroke, best_count) = counts.into_iter().max_by_key(|(_, c)| *c)?;
    if best_count == total_cells || (best_count >= 2 && best_count * 100 >= total_cells * 60) {
        Some(best_stroke)
    } else {
        None
    }
}

fn uniform_header_fill(
    table: &Table,
    header_count: usize,
    page_is_white: bool,
) -> Option<(usize, String)> {
    let target_rows = if header_count > 0 {
        header_count
    } else if table.rows.len() >= 2
        && table.rows[0].cells.iter().all(|c| c.row_span <= 1)
    {
        1
    } else {
        return None;
    };
    let mut header_cells = table.rows[..target_rows].iter().flat_map(|r| &r.cells);
    let first_fill = effective_cell_fill(header_cells.next()?, page_is_white)?;
    let mut count = 1usize;
    for cell in header_cells {
        if effective_cell_fill(cell, page_is_white) != Some(first_fill) {
            return None;
        }
        count += 1;
    }
    if count < 2 {
        return None;
    }
    let body_all_same = !table.rows[target_rows..].is_empty()
        && table.rows[target_rows..]
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| effective_cell_fill(c, page_is_white) == Some(first_fill));
    if body_all_same {
        return None;
    }
    Some((target_rows, first_fill.to_string()))
}

fn has_nested_table(table: &Table) -> bool {
    fn blocks_have_table(blocks: &[Block]) -> bool {
        blocks.iter().any(|b| match b {
            Block::Table(_) => true,
            Block::Paragraph(p) => p.inlines.iter().any(|i| match i {
                Inline::TextBox { blocks, .. } | Inline::Footnote { blocks, .. } => {
                    blocks_have_table(blocks)
                }
                _ => false,
            }),
        })
    }
    table
        .rows
        .iter()
        .flat_map(|r| &r.cells)
        .any(|c| blocks_have_table(&c.blocks))
}

fn should_hoist_header_bold(table: &Table, header_count: usize, base_style: &TextStyle) -> bool {
    if header_count != 1 || base_style.bold == Some(true) || has_nested_table(table) {
        return false;
    }
    let header_row = &table.rows[0];
    if header_row.cells.len() < 2 {
        return false;
    }
    let mut non_empty_cells = 0usize;
    for cell in &header_row.cells {
        if cell_is_empty(cell) {
            continue;
        }
        if !cell_all_runs_bold(cell) {
            return false;
        }
        non_empty_cells += 1;
    }
    non_empty_cells >= 2
}

fn cell_all_runs_bold(cell: &TableCell) -> bool {
    let mut saw_text = false;
    for block in &cell.blocks {
        let Block::Paragraph(p) = block else {
            return false;
        };
        if p.heading_level.is_some() || p.list.is_some() {
            return false;
        }
        if !inlines_all_bold(&p.inlines, &mut saw_text) {
            return false;
        }
    }
    saw_text
}

fn inlines_all_bold(inlines: &[Inline], saw_text: &mut bool) -> bool {
    for inl in inlines {
        match inl {
            Inline::Text { text, style } => {
                if !text.trim().is_empty() {
                    if style.bold != Some(true) {
                        return false;
                    }
                    *saw_text = true;
                }
            }
            Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
                if !inlines_all_bold(children, saw_text) {
                    return false;
                }
            }
            Inline::LineBreak | Inline::Tab => {}
            _ => return false,
        }
    }
    true
}

fn format_fillable_row_heights(rows: &[TableRow]) -> Option<String> {
    let has_tall_empty = rows.iter().any(|r| {
        r.height.is_some_and(|h| h >= 22.0) && r.cells.iter().all(cell_is_empty)
    });
    if !has_tall_empty {
        return None;
    }
    let items: Vec<String> = rows
        .iter()
        .map(|r| {
            if let Some(h) = r.height.filter(|&h| h >= 22.0) {
                if r.cells.iter().all(cell_is_empty) {
                    return fmt_pt(h.min(180.0));
                }
            }
            "auto".to_string()
        })
        .collect();
    Some(format!("({})", items.join(", ")))
}

fn format_inset(m: CellMargins) -> String {
    if (m.top - m.bottom).abs() < 0.2 && (m.left - m.right).abs() < 0.2 {
        if m.top <= 0.1 && (m.left - 5.4).abs() <= 0.5 {
            "(x: 5pt, y: 4pt)".to_string()
        } else {
            // Respect tight Word cell margins (e.g. dense 10-15 column tables with 1.4pt padding)
            // so narrow columns don't overflow across borders.
            format!("(x: {}, y: {})", fmt_pt(m.left.max(1.5)), fmt_pt(m.top.max(1.5)))
        }
    } else {
        format!(
            "(top: {}, bottom: {}, left: {}, right: {})",
            fmt_pt(m.top.max(1.5)),
            fmt_pt(m.bottom.max(1.5)),
            fmt_pt(m.left.max(1.5)),
            fmt_pt(m.right.max(1.5)),
        )
    }
}

fn cell_alignment(cell: &TableCell) -> Option<&'static str> {
    match cell.vertical_align {
        Some(VerticalAlign::Middle) => Some("horizon"),
        Some(VerticalAlign::Bottom) => Some("bottom"),
        Some(VerticalAlign::Top) | None => None,
    }
}

fn format_columns(widths: &[f64], col_count: usize) -> String {
    if col_count == 1 {
        return "(1fr,)".to_string();
    }
    if widths.len() == col_count {
        let total: f64 = widths.iter().sum();
        if total > 1.0 {
            // Check if all columns are essentially equal
            let avg = total / (col_count as f64);
            if widths.iter().all(|w| (w - avg).abs() <= avg * 0.04) {
                return format!("(1fr,) * {col_count}");
            }
            // Simplify noisy fractional tracks to clean small-integer `fr` ratios when within 3.5%
            if let Some(clean_frs) = simplify_fr_ratios(widths, total) {
                return format!("({})", clean_frs.join(", "));
            }
            // Emit clean proportional `fr` tracks so the table naturally fits any edited page width
            let frs: Vec<String> = widths
                .iter()
                .map(|w| {
                    let ratio = (w / total * 100.0).max(1.0);
                    let rounded = (ratio * 10.0).round() / 10.0;
                    let s = format!("{rounded:.1}");
                    format!("{}fr", s.trim_end_matches('0').trim_end_matches('.'))
                })
                .collect();
            return format!("({})", frs.join(", "));
        }
    }
    format!("(1fr,) * {col_count}")
}

fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

fn simplify_fr_ratios(widths: &[f64], total: f64) -> Option<Vec<String>> {
    let min_w = widths.iter().copied().fold(f64::INFINITY, f64::min);
    if min_w <= 0.0 {
        return None;
    }
    for mult in 1..=4 {
        let unit = min_w / f64::from(mult);
        let mut ints: Vec<u32> = widths
            .iter()
            .map(|&w| (w / unit).round().max(1.0) as u32)
            .collect();
        let g = ints.iter().copied().reduce(gcd_u32).unwrap_or(1);
        for v in &mut ints {
            *v /= g;
        }
        if ints.iter().any(|&v| v > 9) {
            continue;
        }
        let int_sum: f64 = ints.iter().map(|&v| f64::from(v)).sum();
        let accurate = widths.iter().zip(&ints).all(|(&w, &n)| {
            let actual = w / total;
            let approx = f64::from(n) / int_sum;
            let abs_err = (approx - actual).abs();
            let rel_err = abs_err / actual.max(1e-6);
            rel_err <= 0.035 && abs_err <= 0.025
        });
        if accurate {
            return Some(ints.into_iter().map(|n| format!("{n}fr")).collect());
        }
    }
    None
}

fn table_stroke(table: &Table) -> String {
    if !table.borders.has_any() {
        return "none".to_string();
    }
    // If all borders (outer + inner) share one visible stroke, emit a clean single value
    let Some(sample) = table
        .borders
        .top
        .as_ref()
        .or(table.borders.inside_h.as_ref())
        .or(table.borders.left.as_ref())
        .or(table.borders.bottom.as_ref())
        .or(table.borders.inside_v.as_ref())
        .or(table.borders.right.as_ref())
    else {
        return "none".to_string();
    };
    let all_outer_and_inner = [
        table.borders.top.as_ref(),
        table.borders.bottom.as_ref(),
        table.borders.left.as_ref(),
        table.borders.right.as_ref(),
        table.borders.inside_h.as_ref(),
        table.borders.inside_v.as_ref(),
    ];
    if all_outer_and_inner.iter().all(|b| b.is_none() || *b == Some(sample)) {
        let s = fmt_border(sample);
        if s != "none" {
            return s;
        }
    }
    // Otherwise check if horizontal-only (booktabs style) or general uniform stroke
    let has_v = [&table.borders.left, &table.borders.right, &table.borders.inside_v]
        .iter()
        .any(|b| b.as_ref().is_some_and(|x| x.style != BorderStyle::None && x.width > 0.0));
    let has_h = [&table.borders.top, &table.borders.bottom, &table.borders.inside_h]
        .iter()
        .any(|b| b.as_ref().is_some_and(|x| x.style != BorderStyle::None && x.width > 0.0));
    if has_h && !has_v {
        let h = table
            .borders
            .inside_h
            .as_ref()
            .or(table.borders.top.as_ref())
            .or(table.borders.bottom.as_ref())
            .map(fmt_border)
            .unwrap_or_else(|| "0.5pt".to_string());
        return format!("(x: none, y: {h})");
    }
    fmt_border_set_stroke(&table.borders).unwrap_or_else(|| fmt_border(sample))
}

#[allow(clippy::too_many_arguments)]
fn render_cell(
    cell: &TableCell,
    base_style: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    lifted_horiz: bool,
    cell_align: Option<&str>,
    hoisted_align: Option<&str>,
    hoisted_stroke: Option<&str>,
    suppress_fill: bool,
) -> String {
    let prev_bg = state.bg_is_white;
    let eff_fill = effective_cell_fill(cell, state.page_is_white).map(str::to_string);
    if eff_fill.is_some() {
        state.bg_is_white = false;
    }
    let mut content = if lifted_horiz {
        render_blocks_lifted_align(&cell.blocks, base_style, options, state, FlowContext::Nested)
    } else {
        render_blocks_in(&cell.blocks, base_style, options, state, FlowContext::Nested)
    };
    state.bg_is_white = prev_bg;
    content = content.trim().to_string();
    if cell.vertical_text && !content.is_empty() {
        content = format!("#rotate(-90deg, reflow: true)[{content}]");
    }

    let mut props = Vec::new();
    if cell.col_span > 1 {
        props.push(format!("colspan: {}", cell.col_span));
    }
    if cell.row_span > 1 {
        props.push(format!("rowspan: {}", cell.row_span));
    }
    if !suppress_fill {
        if let Some(fill) = &eff_fill {
            props.push(format!("fill: rgb(\"#{fill}\")"));
        }
    }
    if let Some(align) = cell_align {
        if hoisted_align != Some(align) {
            props.push(format!("align: {align}"));
        }
    }
    match hoisted_stroke {
        Some(table_stroke) => {
            let cell_stroke = fmt_border_set_stroke(&cell.borders);
            if cell_stroke.as_deref() != Some(table_stroke) {
                if cell.borders.has_any() {
                    props.push(format!(
                        "stroke: {}",
                        fmt_border_set_stroke_explicit_sides(&cell.borders)
                    ));
                } else {
                    props.push("stroke: none".to_string());
                }
            }
        }
        None => {
            if let Some(stroke) = fmt_border_set_stroke(&cell.borders) {
                props.push(format!("stroke: {stroke}"));
            }
        }
    }

    if props.is_empty() {
        wrap_content(&content)
    } else {
        format!("table.cell({}){}", props.join(", "), wrap_content(&content))
    }
}
