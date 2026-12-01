mod common;

use common::minimal_doc;
use docx2typst_core::model::{Block, Inline, Paragraph, ParagraphRole};
use docx2typst_core::reader::read_docx;
use docx2typst_core::reader::xml::normalize_font_name;

const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
    0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
    0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
    0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
    0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn paragraphs(doc: &docx2typst_core::model::Document) -> Vec<&Paragraph> {
    doc.sections
        .iter()
        .flat_map(|s| s.blocks.iter())
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p),
            Block::Table(_) => None,
        })
        .collect()
}

fn plain_text(p: &Paragraph) -> String {
    let mut out = String::new();
    for inl in &p.inlines {
        match inl {
            Inline::Text { text, .. } => out.push_str(text),
            Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
                for child in children {
                    if let Inline::Text { text, .. } = child {
                        out.push_str(text);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[test]
fn parses_core_properties_via_rels_and_fallback() {
    let pkg_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
    <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="/word/document.xml"/>
      <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="/custom/meta.xml"/>
    </Relationships>"#;
    let custom_core = br#"<?xml version="1.0" encoding="UTF-8"?>
    <cp:coreProperties
        xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties"
        xmlns:dc="http://purl.org/dc/elements/1.1/">
      <dc:title>  Annual Engineering Review  </dc:title>
      <dc:creator> Alice Smith ; Bob Jones ; </dc:creator>
      <cp:keywords>rust, typst; docx, </cp:keywords>
    </cp:coreProperties>"#;
    let bytes = minimal_doc(
        "<w:p><w:r><w:t>Hello</w:t></w:r></w:p>",
        &[
            ("_rels/.rels", pkg_rels),
            ("custom/meta.xml", custom_core),
        ],
    );
    let doc = read_docx(&bytes).expect("parse via rels");
    assert_eq!(doc.title.as_deref(), Some("Annual Engineering Review"));
    assert_eq!(doc.authors, vec!["Alice Smith", "Bob Jones"]);
    assert_eq!(doc.keywords, vec!["rust", "typst", "docx"]);

    // Fallback to docProps/core.xml when _rels/.rels has no core-properties relationship
    let fallback_core = br#"<?xml version="1.0" encoding="UTF-8"?>
    <cp:coreProperties
        xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties"
        xmlns:dc="http://purl.org/dc/elements/1.1/">
      <dc:title>   </dc:title>
      <dc:creator>Single Author</dc:creator>
      <cp:keywords>alpha; beta</cp:keywords>
    </cp:coreProperties>"#;
    let fallback_bytes = minimal_doc(
        "<w:p><w:r><w:t>Hello</w:t></w:r></w:p>",
        &[("docProps/core.xml", fallback_core)],
    );
    let fallback_doc = read_docx(&fallback_bytes).expect("parse fallback core.xml");
    assert_eq!(fallback_doc.title, None);
    assert_eq!(fallback_doc.authors, vec!["Single Author"]);
    assert_eq!(fallback_doc.keywords, vec!["alpha", "beta"]);
}

#[test]
fn detects_semantic_paragraph_roles_and_guards_non_text_headings() {
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:styles xmlns:w="{ns}">
          <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style>
          <w:style w:type="paragraph" w:styleId="TitleWithOutline">
            <w:name w:val="Title"/>
            <w:pPr><w:outlineLvl w:val="0"/></w:pPr>
          </w:style>
          <w:style w:type="paragraph" w:styleId="IntenseQuote"><w:name w:val="Intense Quote"/></w:style>
          <w:style w:type="paragraph" w:styleId="CustomQuote"><w:name w:val="My Pull Quote"/><w:basedOn w:val="IntenseQuote"/></w:style>
          <w:style w:type="paragraph" w:styleId="SourceCode"><w:name w:val="Source Code"/></w:style>
          <w:style w:type="paragraph" w:styleId="FigureCaption"><w:name w:val="Figure Caption"/></w:style>
          <w:style w:type="paragraph" w:styleId="Heading3">
            <w:name w:val="heading 3"/>
            <w:pPr><w:outlineLvl w:val="2"/></w:pPr>
          </w:style>
        </w:styles>"#,
        ns = common::W_NS
    );
    let doc_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
    <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pic.png"/>
    </Relationships>"#;
    let body = r#"
      <w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Main Title</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="TitleWithOutline"/></w:pPr><w:r><w:t>Outline Title</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="CustomQuote"/></w:pPr><w:r><w:t>A quoted line.</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="BlockQuote"/></w:pPr><w:r><w:t>Unlisted blockquote.</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="SourceCode"/></w:pPr><w:r><w:t>let x = 1;</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="HTMLPreformatted"/></w:pPr><w:r><w:t>pre</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="FigureCaption"/></w:pPr><w:r><w:t>Figure 1</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading3"/></w:pPr>
        <w:r><w:t xml:space="preserve">   </w:t></w:r>
        <w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="1" name="Picture 1"/><a:graphic><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill><a:blip r:embed="rImg"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>
      </w:p>
      <w:p><w:pPr><w:outlineLvl w:val="3"/></w:pPr>
        <w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="2" name="Box"/><a:graphic><a:graphicData><wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:txbx><w:txbxContent><w:p><w:r><w:t>Boxed text</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>
      </w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading3"/></w:pPr><w:r><w:t>Real Heading</w:t></w:r></w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/styles.xml", styles.as_bytes()),
            ("word/_rels/document.xml.rels", doc_rels),
            ("word/media/pic.png", TINY_PNG),
        ],
    );
    let doc = read_docx(&bytes).expect("parse roles");
    let paras = paragraphs(&doc);
    assert_eq!(paras.len(), 10);

    assert_eq!(paras[0].role, ParagraphRole::Title);
    assert_eq!(paras[0].heading_level, None);

    // Title with outlineLvl becomes a heading, NOT ParagraphRole::Title
    assert_eq!(paras[1].role, ParagraphRole::Normal);
    assert_eq!(paras[1].heading_level, Some(1));

    assert_eq!(paras[2].role, ParagraphRole::Quote);
    assert_eq!(paras[3].role, ParagraphRole::Quote);
    assert_eq!(paras[4].role, ParagraphRole::Code);
    assert_eq!(paras[5].role, ParagraphRole::Code);
    assert_eq!(paras[6].role, ParagraphRole::Caption);

    // Heading3 containing only whitespace + image must NOT remain a heading
    assert_eq!(paras[7].heading_level, None);
    assert!(paras[7].inlines.iter().any(|i| matches!(i, Inline::Image { .. })));

    // Heading4 containing only a textbox must NOT remain a heading
    assert_eq!(paras[8].heading_level, None);
    assert!(paras[8].inlines.iter().any(|i| matches!(i, Inline::TextBox { .. })));

    // Heading3 with actual text keeps heading_level
    assert_eq!(paras[9].heading_level, Some(3));
}

#[test]
fn normalizes_dirty_word_font_names_without_mangling_real_families() {
    assert_eq!(normalize_font_name("Times New Roman;Times New Roman").as_deref(), Some("Times New Roman"));
    assert_eq!(normalize_font_name("Calibri;Century Gothic").as_deref(), Some("Calibri"));
    assert_eq!(normalize_font_name("; ; Georgia").as_deref(), Some("Georgia"));
    assert_eq!(normalize_font_name("Calibri (Body)").as_deref(), Some("Calibri"));
    assert_eq!(normalize_font_name("Cambria (Headings)").as_deref(), Some("Cambria"));
    assert_eq!(normalize_font_name("Roboto (Major)").as_deref(), Some("Roboto"));
    assert_eq!(normalize_font_name("Inter (Minor)").as_deref(), Some("Inter"));
    assert_eq!(normalize_font_name("TimesNewRomanPSMT").as_deref(), Some("Times New Roman"));
    assert_eq!(normalize_font_name("TimesNewRomanPS-BoldMT").as_deref(), Some("Times New Roman"));
    assert_eq!(normalize_font_name("CourierNewPSMT").as_deref(), Some("Courier New"));
    assert_eq!(normalize_font_name("ArialMT").as_deref(), Some("Arial"));
    assert_eq!(normalize_font_name("Calibri-Bold").as_deref(), Some("Calibri"));
    assert_eq!(normalize_font_name("Calibri,Bold").as_deref(), Some("Calibri"));
    assert_eq!(normalize_font_name("Calibri,Italic").as_deref(), Some("Calibri"));
    assert_eq!(normalize_font_name("Calibri,Regular").as_deref(), Some("Calibri"));
    assert_eq!(normalize_font_name("Calibri-Regular").as_deref(), Some("Calibri"));

    // Preserve real family names containing spaces or trailing " MT"
    assert_eq!(normalize_font_name("Arial Black").as_deref(), Some("Arial Black"));
    assert_eq!(normalize_font_name("Times New Roman").as_deref(), Some("Times New Roman"));
    assert_eq!(normalize_font_name("Gill Sans MT").as_deref(), Some("Gill Sans MT"));
    assert_eq!(normalize_font_name("   "), None);

    // End-to-end check through reader
    let body = r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="TimesNewRomanPSMT;Arial"/></w:rPr><w:t>Hello</w:t></w:r></w:p>"#;
    let doc = read_docx(&minimal_doc(body, &[])).unwrap();
    let paras = paragraphs(&doc);
    match &paras[0].inlines[0] {
        Inline::Text { style, .. } => assert_eq!(style.font.as_deref(), Some("Times New Roman")),
        other => panic!("expected Text, got {other:?}"),
    }
}

#[test]
fn strips_office_auto_generated_image_alt_text() {
    let doc_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
    <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/a.png"/>
    </Relationships>"#;
    let body = r#"
      <w:p><w:r><w:drawing><wp:inline>
        <wp:extent cx="914400" cy="914400"/>
        <wp:docPr id="1" name="Picture 1" descr="A screenshot of a report&#10;&#10;Description automatically generated"/>
        <a:graphic><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill><a:blip r:embed="r1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
      </wp:inline></w:drawing></w:r></w:p>
      <w:p><w:r><w:drawing><wp:inline>
        <wp:extent cx="914400" cy="914400"/>
        <wp:docPr id="2" name="Picture 2" descr="A picture containing text, chart"/>
        <a:graphic><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill><a:blip r:embed="r1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
      </wp:inline></w:drawing></w:r></w:p>
      <w:p><w:r><w:drawing><wp:inline>
        <wp:extent cx="914400" cy="914400"/>
        <wp:docPr id="3" name="Picture 3" descr="Quarterly revenue bar chart"/>
        <a:graphic><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill><a:blip r:embed="r1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
      </wp:inline></w:drawing></w:r></w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/_rels/document.xml.rels", doc_rels),
            ("word/media/a.png", TINY_PNG),
        ],
    );
    let doc = read_docx(&bytes).unwrap();
    let paras = paragraphs(&doc);
    let alt0 = match &paras[0].inlines[0] {
        Inline::Image { alt, .. } => alt.clone(),
        other => panic!("expected Image, got {other:?}"),
    };
    let alt1 = match &paras[1].inlines[0] {
        Inline::Image { alt, .. } => alt.clone(),
        other => panic!("expected Image, got {other:?}"),
    };
    let alt2 = match &paras[2].inlines[0] {
        Inline::Image { alt, .. } => alt.clone(),
        other => panic!("expected Image, got {other:?}"),
    };
    assert_eq!(alt0, None);
    assert_eq!(alt1, None);
    assert_eq!(alt2.as_deref(), Some("Quarterly revenue bar chart"));
}

#[test]
fn cleans_stray_nbsp_in_prose_while_preserving_intentional_ties() {
    let body = concat!(
        "<w:p><w:r><w:t>Hello\u{00A0}world\u{00A0}from\u{00A0}Word.</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>Split\u{00A0}</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>across</w:t></w:r><w:r><w:t>\u{00A0}runs.</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>10\u{00A0}kg, §\u{00A0}4, №\u{00A0}12, Fig.\u{00A0}1, A.\u{00A0}B., John\u{00A0}F.\u{00A0}Kennedy</w:t></w:r></w:p>",
    );
    let doc = read_docx(&minimal_doc(body, &[])).unwrap();
    let paras = paragraphs(&doc);
    assert_eq!(plain_text(paras[0]), "Hello world from Word.");
    assert_eq!(plain_text(paras[1]), "Split across runs.");
    assert_eq!(
        plain_text(paras[2]),
        "10\u{00A0}kg, §\u{00A0}4, №\u{00A0}12, Fig.\u{00A0}1, A.\u{00A0}B., John\u{00A0}F.\u{00A0}Kennedy"
    );
}
