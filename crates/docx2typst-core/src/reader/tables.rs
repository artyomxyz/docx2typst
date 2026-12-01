//! OOXML table (`w:tbl`) parsing, grid/colspan/rowspan resolution, borders, and shading.

use std::collections::HashSet;

use roxmltree::Node;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{
    Alignment, Table, TableCell, TableRow, TextStyle, VerticalAlign,
};
use crate::reader::styles::{apply_style_run_properties, merge_borders, parse_cell_margins};
use crate::reader::xml::{
    child_w, parse_border_set, parse_shading, twips_to_pt, w_attr, w_bool,
};
use crate::reader::{ReaderCtx, Rels};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VMergeState {
    None,
    Restart,
    Continue,
}

struct RawCell {
    cell: TableCell,
    vmerge: VMergeState,
    col_start: usize,
}

struct RawRow {
    cells: Vec<RawCell>,
    is_header: bool,
    height: Option<f64>,
}

pub fn parse_table(
    node: Node<'_, '_>,
    ctx: &mut ReaderCtx,
    rels: &Rels,
    inherited_run: &TextStyle,
) -> Table {
    let mut table = Table::default();
    let mut table_run = inherited_run.clone();

    if let Some(tbl_pr) = child_w(node, "tblPr") {
        let style_id = child_w(tbl_pr, "tblStyle").and_then(|n| w_attr(n, "val"));
        let (style_borders, style_margins, sr) = ctx.styles.resolve_table_style(style_id, &mut table.notes);
        apply_style_run_properties(&mut table_run, &sr);

        if child_w(tbl_pr, "tblpPr").is_some() {
            table.notes.push(Diagnostic::new(
                DiagnosticCode::FloatingTableWrapApproximated,
                None,
            ));
        }
        if let Some(cs) = child_w(tbl_pr, "tblCellSpacing") {
            if w_attr(cs, "w").and_then(twips_to_pt).unwrap_or(0.0) > 0.1 {
                table.notes.push(Diagnostic::new(
                    DiagnosticCode::TableCellSpacingApproximated,
                    None,
                ));
            }
        }
        if let Some(jc) = child_w(tbl_pr, "jc").and_then(|n| w_attr(n, "val")) {
            table.align = match jc {
                "center" => Some(Alignment::Center),
                "right" | "end" => Some(Alignment::Right),
                "left" | "start" => Some(Alignment::Left),
                _ => None,
            };
        }
        if let Some(bidi) = child_w(tbl_pr, "bidiVisual") {
            table.rtl = w_bool(bidi);
        }
        if let Some(b) = child_w(tbl_pr, "tblBorders") {
            let direct = parse_border_set(b, &ctx.theme);
            table.borders = merge_borders(style_borders.as_ref(), &direct);
        } else if let Some(sb) = style_borders {
            table.borders = sb;
        }
        if let Some(m) = child_w(tbl_pr, "tblCellMar") {
            table.cell_margins = parse_cell_margins(m);
        } else if let Some(sm) = style_margins {
            table.cell_margins = sm;
        }
    }

    if let Some(grid) = child_w(node, "tblGrid") {
        for col in grid.children().filter(|n| n.is_element() && n.tag_name().name() == "gridCol") {
            if let Some(w) = w_attr(col, "w").and_then(twips_to_pt) {
                if w > 0.0 {
                    table.column_widths.push(w);
                }
            }
        }
    }

    let mut raw_rows: Vec<RawRow> = Vec::new();
    let mut max_cols = table.column_widths.len();

    for tr in node.children().filter(|n| n.is_element() && n.tag_name().name() == "tr") {
        let mut is_header = false;
        let mut height = None;
        let mut grid_before = 0usize;
        if let Some(tr_pr) = child_w(tr, "trPr") {
            if let Some(h) = child_w(tr_pr, "tblHeader") {
                is_header = w_bool(h);
            }
            if let Some(th) = child_w(tr_pr, "trHeight") {
                height = w_attr(th, "val").and_then(twips_to_pt).filter(|&v| v > 0.0);
            }
            if let Some(gb) = child_w(tr_pr, "gridBefore")
                .and_then(|n| w_attr(n, "val"))
                .and_then(|s| s.parse::<usize>().ok())
            {
                grid_before = gb;
            }
        }

        let mut raw_cells = Vec::new();
        let mut col_idx = 0usize;
        if grid_before > 0 {
            raw_cells.push(RawCell {
                cell: TableCell {
                    col_span: grid_before,
                    row_span: 1,
                    ..Default::default()
                },
                vmerge: VMergeState::None,
                col_start: 0,
            });
            col_idx = grid_before;
        }

        for tc in tr.children().filter(|n| n.is_element() && n.tag_name().name() == "tc") {
            let mut cell = TableCell {
                col_span: 1,
                row_span: 1,
                ..Default::default()
            };
            let mut vmerge = VMergeState::None;

            if let Some(tc_pr) = child_w(tc, "tcPr") {
                if let Some(gs) = child_w(tc_pr, "gridSpan")
                    .and_then(|n| w_attr(n, "val"))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    cell.col_span = gs.max(1);
                }
                if let Some(vm) = child_w(tc_pr, "vMerge") {
                    vmerge = match w_attr(vm, "val") {
                        Some("restart") => VMergeState::Restart,
                        _ => VMergeState::Continue,
                    };
                }
                if let Some(w_node) = child_w(tc_pr, "tcW") {
                    if w_attr(w_node, "type").unwrap_or("dxa") == "dxa" {
                        cell.width = w_attr(w_node, "w").and_then(twips_to_pt).filter(|&v| v > 0.0);
                    }
                }
                if let Some(shd) = child_w(tc_pr, "shd") {
                    let (fill, patterned) = parse_shading(shd, &ctx.theme);
                    cell.fill = fill;
                    if patterned {
                        table.notes.push(Diagnostic::new(
                            DiagnosticCode::PatternedTableShadingApproximated,
                            None,
                        ));
                    }
                }
                if let Some(b) = child_w(tc_pr, "tcBorders") {
                    cell.borders = parse_border_set(b, &ctx.theme);
                }
                if let Some(va) = child_w(tc_pr, "vAlign").and_then(|n| w_attr(n, "val")) {
                    cell.vertical_align = match va {
                        "center" => Some(VerticalAlign::Middle),
                        "bottom" => Some(VerticalAlign::Bottom),
                        _ => Some(VerticalAlign::Top),
                    };
                }
                if let Some(m) = child_w(tc_pr, "tcMar") {
                    cell.margins = Some(parse_cell_margins(m));
                }
                if let Some(td) = child_w(tc_pr, "textDirection").and_then(|n| w_attr(n, "val")) {
                    if matches!(td, "btLr" | "tbRl" | "tbRlV" | "lrTbV") {
                        cell.vertical_text = true;
                        table.notes.push(Diagnostic::new(
                            DiagnosticCode::TableTextDirectionApproximated,
                            Some(td.to_string()),
                        ));
                    }
                }
            }

            cell.blocks = ctx.parse_container_blocks(tc, rels, &table_run);
            let span = cell.col_span;
            raw_cells.push(RawCell {
                cell,
                vmerge,
                col_start: col_idx,
            });
            col_idx += span;
        }
        max_cols = max_cols.max(col_idx);
        raw_rows.push(RawRow {
            cells: raw_cells,
            is_header,
            height,
        });
    }

    // Resolve vMerge continuation cells into exact `row_span` on their owning cell.
    // Track active vertical merge owner per column: (owner_row_idx, owner_cell_idx, owner_col_start, owner_col_span)
    let mut active_owner: Vec<Option<(usize, usize, usize, usize)>> = vec![None; max_cols];
    let mut resolved_rows: Vec<TableRow> = Vec::with_capacity(raw_rows.len());

    for (r_idx, raw) in raw_rows.into_iter().enumerate() {
        let mut out_cells = Vec::new();
        let mut incremented_owners: HashSet<(usize, usize)> = HashSet::new();
        let mut touched_cols = vec![false; max_cols];

        for rc in raw.cells {
            let span_end = (rc.col_start + rc.cell.col_span).min(active_owner.len());
            for slot in &mut touched_cols[rc.col_start.min(max_cols)..span_end] {
                *slot = true;
            }
            if rc.vmerge == VMergeState::Continue {
                if let Some((owner_r, owner_c, owner_start, owner_span)) =
                    active_owner.get(rc.col_start).copied().flatten()
                {
                    if rc.col_start == owner_start && rc.cell.col_span == owner_span {
                        if incremented_owners.insert((owner_r, owner_c)) {
                            if let Some(owner) = resolved_rows
                                .get_mut(owner_r)
                                .and_then(|row| row.cells.get_mut(owner_c))
                            {
                                owner.row_span += 1;
                            }
                        }
                        continue;
                    }
                }
            }
            let new_c_idx = out_cells.len();
            let owner_entry = if rc.vmerge == VMergeState::Restart {
                Some((r_idx, new_c_idx, rc.col_start, rc.cell.col_span))
            } else {
                None
            };
            for slot in &mut active_owner[rc.col_start.min(max_cols)..span_end] {
                *slot = owner_entry;
            }
            out_cells.push(rc.cell);
        }

        // Clear any active owners in columns that were not touched in this row
        for (c, touched) in touched_cols.iter().enumerate() {
            if !*touched {
                active_owner[c] = None;
            }
        }

        resolved_rows.push(TableRow {
            cells: out_cells,
            is_header: raw.is_header,
            height: raw.height,
        });
    }

    // Ensure repeating header rows don't have a rowspan crossing out of the header group.
    let mut header_count = resolved_rows.iter().take_while(|r| r.is_header).count();
    if header_count > 0 {
        let crosses = resolved_rows[..header_count]
            .iter()
            .enumerate()
            .any(|(i, row)| row.cells.iter().any(|c| i + c.row_span > header_count));
        if crosses {
            for row in &mut resolved_rows[..header_count] {
                row.is_header = false;
            }
            header_count = 0;
            table.notes.push(Diagnostic::new(
                DiagnosticCode::SpanningTableHeaderNotRepeated,
                None,
            ));
        }
    }

    // Normalize the 2D occupancy grid so Typst's `#table(...)` auto-placer can never hit
    // overlapping cells, colspan overflows, or row-wrap drift even on malformed OOXML tables.
    let col_count = max_cols.max(table.column_widths.len()).max(1);
    normalize_table_grid(&mut resolved_rows, col_count, header_count);

    // Populate fallback column widths if tblGrid was missing or shorter than col_count.
    if table.column_widths.len() < col_count {
        if let Some(first) = resolved_rows.first() {
            let inferred: Vec<f64> = first
                .cells
                .iter()
                .flat_map(|c| {
                    let per = c.width.map(|w| w / (c.col_span as f64)).unwrap_or(100.0);
                    std::iter::repeat_n(per, c.col_span)
                })
                .collect();
            if inferred.len() >= col_count {
                table.column_widths = inferred[..col_count].to_vec();
            } else {
                table.column_widths.resize(col_count, 100.0);
            }
        } else {
            table.column_widths.resize(col_count, 100.0);
        }
    } else if table.column_widths.len() > col_count {
        table.column_widths.truncate(col_count);
    }

    table.rows = resolved_rows;
    table
}

/// Simulate exact Typst `#table` cell placement on a `rows x col_count` grid, clamping any
/// overlapping spans and padding unoccupied row slots with empty filler cells.
fn normalize_table_grid(rows: &mut [TableRow], col_count: usize, header_count: usize) {
    let num_rows = rows.len();
    if num_rows == 0 || col_count == 0 {
        return;
    }
    let mut occupied = vec![vec![false; col_count]; num_rows];

    for r in 0..num_rows {
        let max_row_end = if header_count > 0 && r < header_count {
            header_count
        } else {
            num_rows
        };
        let orig_cells = std::mem::take(&mut rows[r].cells);
        let mut placed_cells: Vec<TableCell> = Vec::with_capacity(orig_cells.len());
        let mut cursor = 0usize;

        for mut cell in orig_cells {
            while cursor < col_count && occupied[r][cursor] {
                cursor += 1;
            }
            if cursor >= col_count {
                // Overflow cell past grid width: preserve any text by appending into the last placed cell
                if !cell.blocks.is_empty() {
                    if let Some(prev) = placed_cells.last_mut() {
                        prev.blocks.extend(cell.blocks);
                    }
                }
                continue;
            }

            // Maximum contiguous unoccupied width starting at `cursor` in row `r`
            let mut avail_w = 0usize;
            while cursor + avail_w < col_count && !occupied[r][cursor + avail_w] {
                avail_w += 1;
            }
            let cspan = cell.col_span.clamp(1, avail_w.max(1));

            // Maximum valid rowspan that doesn't exceed section/table bounds or collide
            let max_rspan = (max_row_end - r).max(1);
            let mut rspan = cell.row_span.clamp(1, max_rspan);
            while rspan > 1 {
                let mut ok = true;
                for rr in r..(r + rspan) {
                    for cc in cursor..(cursor + cspan) {
                        if occupied[rr][cc] {
                            ok = false;
                            break;
                        }
                    }
                    if !ok {
                        break;
                    }
                }
                if ok {
                    break;
                }
                rspan -= 1;
            }

            cell.col_span = cspan;
            cell.row_span = rspan;
            for rr in r..(r + rspan) {
                for cc in cursor..(cursor + cspan) {
                    occupied[rr][cc] = true;
                }
            }
            cursor += cspan;
            placed_cells.push(cell);
        }

        // Fill any remaining unoccupied slots in row `r` so the next row starts cleanly at column 0
        for c in 0..col_count {
            if !occupied[r][c] {
                occupied[r][c] = true;
                placed_cells.push(TableCell {
                    col_span: 1,
                    row_span: 1,
                    ..Default::default()
                });
            }
        }

        rows[r].cells = placed_cells;
    }
}
