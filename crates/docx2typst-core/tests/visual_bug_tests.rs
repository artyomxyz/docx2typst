//! Regression tests for visual bugs discovered during side-by-side Word vs Typst PDF inspection.

use docx2typst_core::{Options, convert};
use std::io::{Cursor, Write};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn build_docx(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default();
        for (name, data) in parts {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }
    cursor.into_inner()
}

fn minimal_doc(body_xml: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:document xmlns:w="{W_NS}">
          <w:body>{body_xml}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:bottom="1440" w:left="1440" w:right="1440"/></w:sectPr></w:body>
        </w:document>"#
    );
    let mut parts: Vec<(&str, &[u8])> = vec![("word/document.xml", doc_xml.as_bytes())];
    parts.extend_from_slice(extra);
    build_docx(&parts)
}

#[test]
fn ppr_rpr_does_not_bleed_bold_or_underline_onto_body_runs() {
    let body = r#"
        <w:p>
          <w:pPr><w:rPr><w:b/><w:u w:val="single"/></w:rPr></w:pPr>
          <w:r><w:t>Plain body text after a bold paragraph mark.</w:t></w:r>
        </w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();
    assert!(out.typst.contains("Plain body text after a bold paragraph mark."));
    assert!(!out.typst.contains("#underline"));
    assert!(!out.typst.contains("*Plain"));
    assert!(!out.typst.contains("weight: \"bold\""));
}

#[test]
fn numfmt_none_does_not_emit_spurious_bullets_and_preserves_alignment() {
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W_NS}">
          <w:abstractNum w:abstractNumId="1">
            <w:lvl w:ilvl="0"><w:numFmt w:val="none"/><w:lvlText w:val=""/></w:lvl>
          </w:abstractNum>
          <w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>
        </w:numbering>"#
    );
    let body = r#"
        <w:p>
          <w:pPr><w:jc w:val="center"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>
          <w:r><w:rPr><w:b/></w:rPr><w:t>RESOLUTION</w:t></w:r>
        </w:p>
    "#;
    let out = convert(
        &minimal_doc(body, &[("word/numbering.xml", numbering.as_bytes())]),
        &Options::default(),
    )
    .unwrap();
    assert!(out.typst.contains("#align(center)[*RESOLUTION*]"));
    assert!(!out.typst.contains("- *RESOLUTION*"));
}

#[test]
fn same_num_instance_continues_numbering_after_interrupting_paragraph() {
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W_NS}">
          <w:abstractNum w:abstractNumId="2">
            <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
          </w:abstractNum>
          <w:num w:numId="2"><w:abstractNumId w:val="2"/></w:num>
        </w:numbering>"#
    );
    let body = r#"
        <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>First clause</w:t></w:r></w:p>
        <w:p><w:r><w:t>Interrupting note</w:t></w:r></w:p>
        <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>Second clause</w:t></w:r></w:p>
    "#;
    let out = convert(
        &minimal_doc(body, &[("word/numbering.xml", numbering.as_bytes())]),
        &Options::default(),
    )
    .unwrap();
    assert!(out.typst.contains("+ First clause"));
    assert!(out.typst.contains("2. Second clause"));
}

#[test]
fn preserves_trailing_dot_leader_tabs_and_checkbox_bullet_markers() {
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W_NS}">
          <w:abstractNum w:abstractNumId="5">
            <w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="☐"/></w:lvl>
          </w:abstractNum>
          <w:num w:numId="5"><w:abstractNumId w:val="5"/></w:num>
        </w:numbering>"#
    );
    let body = r#"
        <w:p>
          <w:pPr><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9000"/></w:tabs></w:pPr>
          <w:r><w:t>Email</w:t><w:tab/></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="5"/></w:numPr></w:pPr>
          <w:r><w:t>Approved</w:t></w:r>
        </w:p>
    "#;
    let out = convert(
        &minimal_doc(body, &[("word/numbering.xml", numbering.as_bytes())]),
        &Options::default(),
    )
    .unwrap();
    assert!(out.typst.contains("Email#box(width: 1fr, repeat[.])"));
    assert!(out.typst.contains("#set list(marker: [☐])"));
}

#[test]
fn pad_wraps_par_for_justified_indented_text_and_hanging_indents_use_native_par() {
    let body = r#"
        <w:p>
          <w:pPr><w:jc w:val="both"/><w:ind w:left="284"/></w:pPr>
          <w:r><w:t>Justified indented text must remain visible.</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:ind w:left="720" w:hanging="720"/></w:pPr>
          <w:r><w:t>MLA hanging bibliography entry.</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:ind w:firstLine="567"/></w:pPr>
          <w:r><w:t>Indented academic paragraph.</w:t></w:r>
        </w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();
    // `#pad(...)` MUST be outside `#par(...)` so Typst never drops block content inside `#par`
    assert!(out.typst.contains("#pad(left: 14.2pt)[#par(justify: true)[Justified indented text must remain visible.]]"));
    // Hanging indent uses native `#par(hanging-indent: ...)` with zero outer `#pad`
    assert!(out.typst.contains("#par(hanging-indent: 36pt)[MLA hanging bibliography entry.]"));
    // First-line indent uses native `#par(first-line-indent: (amount: ..., all: true))`
    assert!(out.typst.contains("first-line-indent: (amount: 28.35pt, all: true)"));
}
