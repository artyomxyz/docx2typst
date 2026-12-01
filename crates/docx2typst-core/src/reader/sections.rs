//! OOXML section properties (`w:sectPr`), page geometry, headers/footers, and notes metadata.

use roxmltree::Node;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{NumberFormat, PageSetup, SectionBreak};
use crate::reader::xml::{Theme, child_w, parse_border_set, r_attr, twips_to_pt, w_attr};

#[derive(Debug, Clone, Default)]
pub struct SectionRefs {
    pub header_default: Option<String>,
    pub header_first: Option<String>,
    pub header_even: Option<String>,
    pub footer_default: Option<String>,
    pub footer_first: Option<String>,
    pub footer_even: Option<String>,
}

pub fn parse_sect_pr(
    node: Node<'_, '_>,
    theme: &Theme,
    notes: &mut Vec<Diagnostic>,
) -> (PageSetup, SectionRefs) {
    let mut page = PageSetup::default();
    let mut refs = SectionRefs::default();

    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "pgSz" => {
                if let Some(w) = w_attr(child, "w").and_then(twips_to_pt) {
                    page.width = w;
                }
                if let Some(h) = w_attr(child, "h").and_then(twips_to_pt) {
                    page.height = h;
                }
                page.landscape = w_attr(child, "orient") == Some("landscape") || page.width > page.height;
            }
            "pgMar" => {
                if let Some(v) = w_attr(child, "top").and_then(twips_to_pt) {
                    page.top = v.abs();
                }
                if let Some(v) = w_attr(child, "bottom").and_then(twips_to_pt) {
                    page.bottom = v.abs();
                }
                if let Some(v) = w_attr(child, "left").and_then(twips_to_pt) {
                    page.left = v.abs();
                }
                if let Some(v) = w_attr(child, "right").and_then(twips_to_pt) {
                    page.right = v.abs();
                }
                if let Some(v) = w_attr(child, "header").and_then(twips_to_pt) {
                    page.header_dist = v.abs();
                }
                if let Some(v) = w_attr(child, "footer").and_then(twips_to_pt) {
                    page.footer_dist = v.abs();
                }
            }
            "cols" => {
                if let Some(num) = w_attr(child, "num").and_then(|s| s.parse::<usize>().ok()) {
                    page.columns = num.max(1);
                }
                if let Some(space) = w_attr(child, "space").and_then(twips_to_pt) {
                    page.column_gutter = space;
                }
                let equal = w_attr(child, "equalWidth")
                    .map(|v| !matches!(v, "0" | "false"))
                    .unwrap_or(true);
                let col_widths: Vec<f64> = child
                    .children()
                    .filter(|n| n.is_element() && n.tag_name().name() == "col")
                    .filter_map(|c| w_attr(c, "w").and_then(twips_to_pt))
                    .collect();
                if col_widths.len() > 1 {
                    page.columns = col_widths.len();
                    let min_w = col_widths.iter().copied().fold(f64::INFINITY, f64::min);
                    let max_w = col_widths.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    if !equal && (max_w - min_w) > 1.0 {
                        page.unequal_columns = true;
                        notes.push(Diagnostic::new(
                            DiagnosticCode::UnequalColumnWidthsApproximated,
                            Some(format!("{} columns", col_widths.len())),
                        ));
                    }
                }
            }
            "titlePg" => {
                page.different_first_page = w_attr(child, "val")
                    .map(|v| !matches!(v, "0" | "false"))
                    .unwrap_or(true);
            }
            "type" => {
                page.break_kind = match w_attr(child, "val") {
                    Some("continuous") => SectionBreak::Continuous,
                    Some("oddPage") => SectionBreak::OddPage,
                    Some("evenPage") => SectionBreak::EvenPage,
                    Some("nextColumn") => SectionBreak::NextColumn,
                    _ => SectionBreak::NextPage,
                };
            }
            "pgNumType" => {
                page.page_number_start = w_attr(child, "start").and_then(|s| s.parse::<u32>().ok());
                page.page_number_format = match w_attr(child, "fmt") {
                    Some("lowerRoman") => NumberFormat::LowerRoman,
                    Some("upperRoman") => NumberFormat::UpperRoman,
                    Some("lowerLetter") => NumberFormat::LowerLetter,
                    Some("upperLetter") => NumberFormat::UpperLetter,
                    _ => NumberFormat::Decimal,
                };
            }
            "pgBorders" => {
                let set = parse_border_set(child, theme);
                if set.has_any() {
                    page.borders = Some(set);
                }
            }
            "headerReference" => {
                if let Some(rid) = r_attr(child, "id").map(str::to_string) {
                    match w_attr(child, "type").unwrap_or("default") {
                        "first" => refs.header_first = Some(rid),
                        "even" => refs.header_even = Some(rid),
                        _ => refs.header_default = Some(rid),
                    }
                }
            }
            "footerReference" => {
                if let Some(rid) = r_attr(child, "id").map(str::to_string) {
                    match w_attr(child, "type").unwrap_or("default") {
                        "first" => refs.footer_first = Some(rid),
                        "even" => refs.footer_even = Some(rid),
                        _ => refs.footer_default = Some(rid),
                    }
                }
            }
            "footnotePr" => {
                if child_w(child, "numRestart").and_then(|n| w_attr(n, "val")) == Some("eachPage") {
                    notes.push(Diagnostic::new(DiagnosticCode::FootnotePageRestartUnsupported, None));
                }
                if let Some(pos) = child_w(child, "pos").and_then(|n| w_attr(n, "val")) {
                    if pos != "pageBottom" {
                        notes.push(Diagnostic::new(DiagnosticCode::FootnotesPlacedAtPageBottom, None));
                    }
                }
            }
            _ => {}
        }
    }

    (page, refs)
}
