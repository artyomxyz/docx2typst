use docx2typst_core::model::Block;
use docx2typst_core::reader::read_docx;
use docx2typst_core::{DiagnosticCode, Options, convert};

mod common;
use common::{W_NS, minimal_doc};

fn styled_docx(style_defs: &str, body: &str) -> Vec<u8> {
    let styles = format!(r#"<w:styles xmlns:w="{W_NS}">{style_defs}</w:styles>"#);
    minimal_doc(body, &[("word/styles.xml", styles.as_bytes())])
}

#[test]
fn paragraph_switches_can_be_inherited_and_cleared() {
    let styles = r#"
        <w:style w:type="paragraph" w:styleId="Base">
          <w:pPr><w:keepNext/><w:keepLines/><w:pageBreakBefore/><w:contextualSpacing/><w:bidi/></w:pPr>
        </w:style>
        <w:style w:type="paragraph" w:styleId="Child">
          <w:basedOn w:val="Base"/><w:pPr><w:keepNext w:val="off"/><w:bidi w:val="0"/></w:pPr>
        </w:style>"#;
    let body = r#"
        <w:p><w:pPr><w:pStyle w:val="Base"/></w:pPr><w:r><w:t>Inherited</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Child"/><w:keepLines w:val="false"/>
          <w:pageBreakBefore w:val="0"/><w:contextualSpacing w:val="off"/></w:pPr>
          <w:r><w:t>Overridden</w:t></w:r></w:p>"#;
    let bytes = styled_docx(styles, body);
    let doc = read_docx(&bytes).unwrap();
    let [Block::Paragraph(first), Block::Paragraph(second)] = doc.sections[0].blocks.as_slice() else {
        panic!("expected two paragraphs");
    };
    assert!(first.style.keep_next && first.style.keep_lines && first.style.contextual_spacing);
    assert!(first.style.page_break_before && first.style.rtl);
    assert!(!second.style.keep_next && !second.style.keep_lines && !second.style.contextual_spacing);
    assert!(!second.style.page_break_before && !second.style.rtl);
    assert!(first.notes.iter().any(|d| d.code == DiagnosticCode::RtlLayoutApproximated));
    assert!(second.notes.is_empty());

    let output = convert(&bytes, &Options::default()).unwrap();
    assert_eq!(output.typst.matches("#pagebreak()").count(), 1);
    assert!(output.typst.contains("#text(dir: rtl)[Inherited]"));
    assert!(output.typst.contains("\n\nOverridden\n"));
}

#[test]
fn visibility_toggles_in_styles_and_can_be_set_directly() {
    let styles = r#"
        <w:style w:type="paragraph" w:styleId="Hidden"><w:rPr><w:vanish/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="Toggle"><w:rPr><w:vanish/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="Inherit"><w:rPr><w:vanish w:val="0"/></w:rPr></w:style>"#;
    let body = r#"
        <w:p><w:pPr><w:pStyle w:val="Hidden"/></w:pPr>
          <w:r><w:rPr><w:i/></w:rPr><w:t>Hidden by paragraph</w:t></w:r>
          <w:r><w:rPr><w:vanish w:val="0"/></w:rPr><w:t>Directly visible.</w:t></w:r>
          <w:r><w:rPr><w:rStyle w:val="Toggle"/></w:rPr><w:t>Visible by toggle.</w:t></w:r>
          <w:r><w:rPr><w:rStyle w:val="Inherit"/></w:rPr><w:t>Hidden by inheritance</w:t></w:r>
          <w:r><w:rPr><w:rStyle w:val="Toggle"/><w:vanish/></w:rPr><w:t>Hidden directly</w:t></w:r>
        </w:p>
        <w:p><w:pPr><w:rPr><w:vanish/></w:rPr></w:pPr><w:r><w:t>Only the paragraph mark is hidden.</w:t></w:r></w:p>"#;
    let output = convert(&styled_docx(styles, body), &Options::default()).unwrap();
    assert!(output.typst.contains("Directly visible.Visible by toggle."));
    assert!(output.typst.contains("Only the paragraph mark is hidden."));
    assert!(!output.typst.contains("Hidden"));
}

#[test]
fn default_paragraph_style_toggles_once_after_the_table_style() {
    let styles = r#"
        <w:style w:type="paragraph" w:default="1" w:styleId="Hidden"><w:rPr><w:vanish/></w:rPr></w:style>
        <w:style w:type="table" w:styleId="Toggle"><w:rPr><w:vanish/></w:rPr></w:style>"#;
    let body = r#"
        <w:p><w:r><w:t>Hidden by default</w:t></w:r></w:p>
        <w:tbl><w:tblPr><w:tblStyle w:val="Toggle"/></w:tblPr><w:tr><w:tc>
          <w:p><w:r><w:t>Visible in cell</w:t></w:r></w:p>
        </w:tc></w:tr></w:tbl>"#;
    let output = convert(&styled_docx(styles, body), &Options::default()).unwrap();
    assert!(!output.typst.contains("Hidden by default"));
    assert!(output.typst.contains("Visible in cell"));
}
