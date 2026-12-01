use docx2typst_core::{CommentMode, Options, convert};

mod common;
use common::{W_NS, minimal_doc};

const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
    0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
    0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
    0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
    0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[test]
fn emits_document_metadata_preamble_link_rule_and_omits_redundant_heading_numbering() {
    let core_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
    <cp:coreProperties
        xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties"
        xmlns:dc="http://purl.org/dc/elements/1.1/">
      <dc:title>Quarterly Review</dc:title>
      <dc:creator>Alice; Bob</dc:creator>
      <cp:keywords>finance, typst</cp:keywords>
    </cp:coreProperties>"#;
    let rels = br#"<?xml version="1.0" encoding="UTF-8"?>
    <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rExt" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/report" TargetMode="External"/>
    </Relationships>"#;
    let styles = format!(
        r#"<w:styles xmlns:w="{W_NS}">
          <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style>
          <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
        </w:styles>"#
    );
    let body = r#"
      <w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Quarterly Review</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Overview</w:t></w:r></w:p>
      <w:p><w:r><w:t xml:space="preserve">Read </w:t></w:r><w:hyperlink r:id="rExt"><w:r><w:t>the report</w:t></w:r></w:hyperlink><w:r><w:t>.</w:t></w:r></w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("docProps/core.xml", core_xml),
            ("word/_rels/document.xml.rels", rels),
            ("word/styles.xml", styles.as_bytes()),
        ],
    );
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains("#set document(title: \"Quarterly Review\", author: (\"Alice\", \"Bob\"), keywords: (\"finance\", \"typst\"))"));
    assert!(!out.typst.contains("#set heading(numbering: none)"));
    assert!(out.typst.contains("#show heading: set block(above: 1.4em, below: 0.7em)"));
    assert!(out.typst.contains("#show link: it => if type(it.dest) == str { text(fill: rgb(\"#0563c1\"), it) } else { it }"));
    assert!(out.typst.contains("#title[Quarterly Review]"));
    assert!(out.typst.contains("= Overview"));
    assert!(out.typst.contains("#link(\"https://example.com/report\")[the report]"));
}

#[test]
fn suppresses_unwanted_spacers_and_cell_micro_padding() {
    let body = r#"
      <w:p/>
      <w:p><w:r><w:t>First paragraph.</w:t></w:r></w:p>
      <w:p/>
      <w:p><w:r><w:t>Second paragraph.</w:t></w:r></w:p>
      <w:p/>
      <w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>Heading After Blank</w:t></w:r></w:p>
      <w:p><w:r><w:t>Before multi-gap.</w:t></w:r></w:p>
      <w:p/><w:p/>
      <w:p><w:r><w:t>After multi-gap.</w:t></w:r></w:p>
      <w:p/>
      <w:p><w:r><w:br w:type="page"/></w:r></w:p>
      <w:p/>
      <w:p><w:r><w:t>After pagebreak.</w:t></w:r></w:p>
      <w:p><w:pPr><w:jc w:val="center"/><w:ind w:left="360" w:right="360"/></w:pPr><w:r><w:t>Symmetric centered</w:t></w:r></w:p>
      <w:tbl><w:tr><w:tc><w:p><w:pPr><w:ind w:left="100"/></w:pPr><w:r><w:t>Cell text</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
      <w:p/>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options { comments: CommentMode::None, ..Options::default() }).unwrap();

    assert!(out.typst.contains("First paragraph.\n\nSecond paragraph.\n\n= Heading After Blank"));
    assert!(out.typst.contains("Before multi-gap.\n\n#v(20pt)\n\nAfter multi-gap.\n\n#pagebreak()\n\nAfter pagebreak."));
    assert!(out.typst.contains("#align(center)[Symmetric centered]"));
    assert!(!out.typst.contains("#pad(left: 5pt)"));
    assert!(!out.typst.contains("#pad(left: 18pt"));
    assert!(!out.typst.trim_end().ends_with("#v(10pt)"));
}

#[test]
fn emits_semantic_figures_quotes_and_fenced_code_blocks() {
    let styles = format!(
        r#"<w:styles xmlns:w="{W_NS}">
          <w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/></w:style>
          <w:style w:type="paragraph" w:styleId="SourceCode"><w:name w:val="Source Code"/></w:style>
          <w:style w:type="paragraph" w:styleId="Caption"><w:name w:val="Caption"/></w:style>
        </w:styles>"#
    );
    let doc_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
    <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/chart.png"/>
    </Relationships>"#;
    let body = r##"
      <w:p><w:pPr><w:pStyle w:val="Quote"/><w:ind w:left="720"/></w:pPr><w:r><w:t>First quoted paragraph.</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Quote"/><w:ind w:left="720"/></w:pPr><w:r><w:t>Second quoted paragraph.</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="SourceCode"/></w:pPr><w:r><w:t>let s = "```";</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="SourceCode"/></w:pPr><w:r><w:t>println!("#{}", s);</w:t></w:r></w:p>
      <w:p>
        <w:bookmarkStart w:id="1" w:name="fig_chart"/>
        <w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/><wp:docPr id="1" name="Picture 1"/><a:graphic><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill><a:blip r:embed="rImg"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>
      </w:p>
      <w:p><w:pPr><w:pStyle w:val="Caption"/></w:pPr><w:r><w:t>Figure 1: Revenue growth</w:t></w:r></w:p>
      <w:p><w:r><w:t>Table 1: Summary metrics</w:t></w:r></w:p>
      <w:tbl>
        <w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Col A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Col B</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>2</w:t></w:r></w:p></w:tc></w:tr>
      </w:tbl>
      <w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink w:anchor="fig_chart"><w:r><w:t>chart</w:t></w:r></w:hyperlink></w:p>
    "##;
    let bytes = minimal_doc(
        body,
        &[
            ("word/styles.xml", styles.as_bytes()),
            ("word/_rels/document.xml.rels", doc_rels),
            ("word/media/chart.png", TINY_PNG),
        ],
    );
    let out = convert(&bytes, &Options { comments: CommentMode::None, ..Options::default() }).unwrap();

    assert!(out.typst.contains("#quote(block: true)[\n  First quoted paragraph.\n\n  Second quoted paragraph.\n]"));
    assert!(!out.typst.contains("#pad(left: 36pt)"));
    assert!(out.typst.contains("````\nlet s = \"```\";\nprintln!(\"#{}\", s);\n````"));
    assert!(out.typst.contains("#figure(\n  image(\"assets/chart.png\", width: 72pt),\n  caption: [Revenue growth],\n) <bm-fig_chart>"));
    assert!(out.typst.contains("#figure(\n  kind: table,\n  [\n    #show table.cell.where(y: 0): strong"));
    assert!(out.typst.contains("caption: [Summary metrics],\n)"));
    assert!(out.typst.contains("#link(<bm-fig_chart>)[chart]"));
}
