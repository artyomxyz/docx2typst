mod common;

use common::minimal_doc;
use docx2typst_core::{Options, convert};

fn table(properties: &str, rows: &str) -> String {
    format!("<w:tbl><w:tblPr>{properties}</w:tblPr>{rows}</w:tbl>")
}

fn cell(properties: &str, contents: &str) -> String {
    format!("<w:tc><w:tcPr>{properties}</w:tcPr>{contents}</w:tc>")
}

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn convert_tables(body: &str) -> String {
    convert(&minimal_doc(body, &[]), &Options::default()).unwrap().typst
}

#[test]
fn groups_short_rows_and_uses_one_alignment_across_header_and_body() {
    let center = r#"<w:vAlign w:val="center"/>"#;
    let row = |header, first, second| format!(
        "<w:tr>{header}{}{}</w:tr>", cell(center, &paragraph(first)), cell(center, &paragraph(second)),
    );
    let rows = row("<w:trPr><w:tblHeader/></w:trPr>", "Title", "Amount")
        + &row("", "Paper", "12");
    let typst = convert_tables(&table("", &rows));
    assert!(typst.contains("  align: horizon,\n  table.header(\n    [Title], [Amount]\n  ),\n  [Paper], [12],"));
    assert!(!typst.contains("table.cell("));
    assert!(!typst.contains("#set table"));
}

#[test]
fn keeps_mixed_alignment_local_and_keeps_multiline_cells_expanded() {
    let middle = cell(r#"<w:vAlign w:val="center"/>"#, &paragraph("Centered"));
    let multiline = cell("", &(paragraph("First") + &paragraph("Second")));
    let typst = convert_tables(&table("", &format!("<w:tr>{middle}{multiline}</w:tr>")));
    assert!(typst.contains("  table.cell(align: horizon)[Centered],\n  [\n    First\n\n    Second\n  ],"));
    assert!(!typst.contains("\n  align: horizon,"));
}

#[test]
fn shared_defaults_preserve_nested_table_exceptions() {
    let plain_row = format!("<w:tr>{}</w:tr>", cell("", &paragraph("Plain")));
    let different_margins = r#"<w:tblCellMar><w:top w:w="200"/><w:bottom w:w="200"/></w:tblCellMar>"#;
    let different_stroke = r#"<w:tblBorders><w:top w:val="single" w:sz="8"/></w:tblBorders>"#;
    let nested = table(&format!("{different_margins}{different_stroke}"), &plain_row);
    let outer = table("", &format!("<w:tr>{}</w:tr>", cell("", &nested)));
    let typst = convert_tables(&(outer + &table("", &plain_row)));
    assert!(typst.contains("#set table(inset: (x: 5pt, y: 4pt), stroke: none)"));
    assert_eq!(typst.matches("inset: (x: 5pt, y: 4pt)").count(), 1);
    assert_eq!(typst.matches("stroke: none").count(), 1);
    assert!(typst.contains("inset: (x: 5.4pt, y: 10pt)"));
    assert!(typst.contains("stroke: 1pt"));
    assert_eq!(typst.matches("#table(\n").count(), 3);
}
