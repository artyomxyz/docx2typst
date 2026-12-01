//! Regression tests for Wave 2A idiomatic writer cleanup and bugfixes.

use docx2typst_core::{DiagnosticCode, Options, convert};

mod common;
use common::{W_NS, minimal_doc};

#[test]
fn cleans_hyperlink_styling_shortens_bare_urls_and_keeps_single_line() {
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/guide" TargetMode="External"/>
      <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://bare.example.org" TargetMode="External"/>
      <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://warn.example.org" TargetMode="External"/>
    </Relationships>"#;
    let body = r#"
      <w:p>
        <w:r><w:t xml:space="preserve">Read </w:t></w:r>
        <w:hyperlink r:id="rId1">
          <w:r><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/><w:b/></w:rPr><w:t>the guide</w:t></w:r>
        </w:hyperlink>
        <w:r><w:t xml:space="preserve"> or visit </w:t></w:r>
        <w:hyperlink r:id="rId2">
          <w:r><w:rPr><w:color w:val="0000FF"/><w:u w:val="single"/></w:rPr><w:t>https://bare.example.org/</w:t></w:r>
        </w:hyperlink>
        <w:r><w:t xml:space="preserve"> and </w:t></w:r>
        <w:hyperlink r:id="rId3">
          <w:r><w:rPr><w:color w:val="CC0000"/><w:u w:val="single"/></w:rPr><w:t>https://warn.example.org</w:t></w:r>
        </w:hyperlink>
        <w:r><w:t>.</w:t></w:r>
      </w:p>
    "#;
    let bytes = minimal_doc(body, &[("word/_rels/document.xml.rels", rels.as_bytes())]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains(r#"#link("https://example.com/guide")[*the guide*]"#), "{}", out.typst);
    assert!(out.typst.contains(r#"#link("https://bare.example.org")"#), "{}", out.typst);
    assert!(!out.typst.contains("0563C1"));
    assert!(!out.typst.contains("0000FF"));
    // Non-default red link color is preserved, on a single line (no `\//` multiline wrap bug)
    assert!(
        out.typst.contains(r##"#link("https://warn.example.org")[#text(fill: rgb("#CC0000"))[https:\//warn.example.org]];."##),
        "{}",
        out.typst
    );
}

#[test]
fn avoids_spurious_semicolon_after_bold_or_italic_wrapped_code_and_trailing_tabs() {
    let body = r#"
      <w:p>
        <w:r><w:rPr><w:b/><w:smallCaps/></w:rPr><w:t>Title</w:t></w:r>
        <w:r><w:t>.</w:t></w:r>
      </w:p>
      <w:p>
        <w:r><w:t>Trailing tab before spaces</w:t><w:tab/></w:r>
        <w:r><w:t xml:space="preserve">   </w:t></w:r>
      </w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();

    assert!(out.typst.contains("*#smallcaps[Title]*."), "{}", out.typst);
    assert!(!out.typst.contains("*;."));
    assert!(out.typst.contains("\nTrailing tab before spaces\n"), "{}", out.typst);
    assert!(!out.typst.contains("#h("));
}

#[test]
fn clamps_oversized_textbox_width_and_omits_comment_only_header() {
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rIdHdr" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/>
      <Relationship Id="rIdEmf" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/logo.emf"/>
    </Relationships>"#;
    let hdr = format!(
        r#"<w:hdr xmlns:w="{W_NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
            xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
            xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><a:blip r:embed="rIdEmf"/></wp:inline></w:drawing></w:r></w:p>
        </w:hdr>"#
    );
    let hdr_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rIdEmf" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/logo.emf"/>
    </Relationships>"#;
    let body = r#"
      <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdHdr"/></w:sectPr></w:pPr>
        <w:r><w:drawing><wp:inline>
          <wp:extent cx="68999100" cy="914400"/>
          <wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:txbx><w:txbxContent><w:p><w:r><w:t>Wide box</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp>
        </wp:inline></w:drawing></w:r>
      </w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/header1.xml", hdr.as_bytes()),
            ("word/_rels/header1.xml.rels", hdr_rels.as_bytes()),
            ("word/media/logo.emf", b"emf"),
        ],
    );
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains("width: 100%"), "{}", out.typst);
    assert!(!out.typst.contains("5433pt"));
    assert!(!out.typst.contains("header:"), "comment-only header must be omitted:\n{}", out.typst);
    assert!(out.diagnostics.iter().any(|d| d.code == DiagnosticCode::MetafileUnsupported));
}

#[test]
fn snaps_metric_margins_to_clean_centimeters_while_preserving_exact_inches() {
    let body = r#"
      <w:p><w:pPr><w:sectPr>
        <w:pgSz w:w="11906" w:h="16838"/>
        <w:pgMar w:top="1417" w:bottom="1134" w:left="1701" w:right="851"/>
      </w:sectPr></w:pPr><w:r><w:t>Metric page</w:t></w:r></w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();

    assert!(
        out.typst.contains("margin: (top: 2.5cm, bottom: 2cm, left: 3cm, right: 1.5cm)"),
        "{}",
        out.typst
    );
}

#[test]
fn suppresses_lang_micro_noise_and_cleans_footnotes() {
    let styles = format!(
        r#"<w:styles xmlns:w="{W_NS}">
          <w:docDefaults><w:rPrDefault><w:rPr>
            <w:sz w:val="24"/><w:lang w:val="ru-RU"/>
          </w:rPr></w:rPrDefault></w:docDefaults>
        </w:styles>"#
    );
    let fn_xml = format!(
        r#"<w:footnotes xmlns:w="{W_NS}">
          <w:footnote w:id="1">
            <w:p>
              <w:pPr><w:jc w:val="both"/><w:ind w:left="284"/></w:pPr>
              <w:r><w:tab/></w:r>
              <w:r><w:rPr><w:sz w:val="20"/></w:rPr><w:t>Clean footnote text.</w:t></w:r>
            </w:p>
          </w:footnote>
        </w:footnotes>"#
    );
    let body = r#"
      <w:p>
        <w:r><w:t xml:space="preserve">Длинный основной русский текст документа: </w:t></w:r>
        <w:r><w:rPr><w:lang w:val="en-US"/></w:rPr><w:t>www</w:t></w:r>
        <w:r><w:t>.</w:t></w:r>
        <w:r><w:rPr><w:lang w:val="en-US"/></w:rPr><w:t>ru</w:t></w:r>
        <w:r><w:t xml:space="preserve"> и </w:t></w:r>
        <w:r><w:rPr><w:lang w:val="en-US"/></w:rPr><w:t>for</w:t></w:r>
        <w:r><w:t xml:space="preserve"> </w:t></w:r>
        <w:r><w:rPr><w:lang w:val="en-US"/></w:rPr><w:t>k</w:t></w:r>
        <w:r><w:t xml:space="preserve"> </w:t></w:r>
        <w:r><w:rPr><w:lang w:val="en-US"/></w:rPr><w:t>:=</w:t></w:r>
        <w:r><w:t xml:space="preserve"> </w:t></w:r>
        <w:r><w:rPr><w:lang w:val="en-US"/></w:rPr><w:t>hello</w:t></w:r>
        <w:r><w:t>.</w:t></w:r>
        <w:r><w:rPr><w:lang w:val="en-US"/></w:rPr><w:t>world</w:t></w:r>
        <w:r><w:footnoteReference w:id="1"/></w:r>
      </w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/styles.xml", styles.as_bytes()),
            ("word/footnotes.xml", fn_xml.as_bytes()),
        ],
    );
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains("www.ru и for k := "), "{}", out.typst);
    assert!(out.typst.contains(r#"#text(lang: "en")[hello.world]"#), "{}", out.typst);
    assert!(out.typst.contains("#footnote[Clean footnote text.]"), "{}", out.typst);
    assert!(!out.typst.contains("#footnote[#par"));
}

#[test]
fn hoists_table_header_fill_bold_mode_stroke_white_fill_and_clean_fr_tracks() {
    let std_border = r#"<w:tcBorders>
      <w:top w:val="single" w:sz="4" w:color="333333"/>
      <w:bottom w:val="single" w:sz="4" w:color="333333"/>
      <w:left w:val="single" w:sz="4" w:color="333333"/>
      <w:right w:val="single" w:sz="4" w:color="333333"/>
    </w:tcBorders>"#;
    let partial_border = r#"<w:tcBorders>
      <w:left w:val="single" w:sz="4" w:color="333333"/>
      <w:right w:val="single" w:sz="4" w:color="333333"/>
    </w:tcBorders>"#;
    let body = format!(
        r#"<w:tbl>
          <w:tblGrid><w:gridCol w:w="2480"/><w:gridCol w:w="7520"/></w:tblGrid>
          <w:tr>
            <w:trPr><w:tblHeader/></w:trPr>
            <w:tc><w:tcPr>{std_border}<w:shd w:val="clear" w:fill="DCE7F5"/></w:tcPr>
              <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Key</w:t></w:r></w:p></w:tc>
            <w:tc><w:tcPr>{std_border}<w:shd w:val="clear" w:fill="DCE7F5"/></w:tcPr>
              <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Value</w:t></w:r></w:p></w:tc>
          </w:tr>
          <w:tr>
            <w:tc><w:tcPr>{std_border}<w:shd w:val="clear" w:fill="FFFFFF"/></w:tcPr>
              <w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc>
            <w:tc><w:tcPr>{std_border}<w:shd w:val="clear" w:fill="FFFFFF"/></w:tcPr>
              <w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc>
          </w:tr>
          <w:tr>
            <w:tc><w:tcPr>{std_border}</w:tcPr><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc>
            <w:tc><w:tcPr>{partial_border}</w:tcPr><w:p><w:r><w:t>2</w:t></w:r></w:p></w:tc>
          </w:tr>
        </w:tbl>"#
    );
    let out = convert(&minimal_doc(&body, &[]), &Options::default()).unwrap();

    assert!(out.typst.contains("columns: (1fr, 3fr),"), "{}", out.typst);
    assert!(out.typst.contains(r##"stroke: 0.5pt + rgb("#333333"),"##), "{}", out.typst);
    assert!(out.typst.contains(r##"fill: (_, y) => if y == 0 { rgb("#DCE7F5") },"##), "{}", out.typst);
    assert!(out.typst.contains("#show table.cell.where(y: 0): strong"), "{}", out.typst);
    assert!(out.typst.contains("[Key], [Value]"), "{}", out.typst);
    assert!(!out.typst.contains(r##"fill: rgb("#FFFFFF")"##), "{}", out.typst);
    assert!(out.typst.contains(r##"table.cell(stroke: (x: 0.5pt + rgb("#333333"), y: none))[2]"##), "{}", out.typst);
}

#[test]
fn keeps_field_cached_result_and_section_break_in_summary_only() {
    let body = r#"
      <w:p>
        <w:r><w:fldChar w:fldCharType="begin"/><w:instrText> AUTHOR </w:instrText>
          <w:fldChar w:fldCharType="separate"/><w:t>Jane Doe</w:t><w:fldChar w:fldCharType="end"/></w:r>
      </w:p>
      <w:p><w:pPr><w:sectPr/></w:pPr><w:r><w:t>Sec 1</w:t></w:r></w:p>
      <w:p><w:pPr><w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/></w:sectPr></w:pPr><w:r><w:t>Sec 2</w:t></w:r></w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();

    assert!(out.typst.contains("[field-cached-result]"), "{}", out.typst);
    assert!(out.typst.contains("[section-break-as-new-page]"), "{}", out.typst);
    assert!(!out.typst.contains("// [docx] Word field rendered using its cached static value"), "{}", out.typst);
    assert!(!out.typst.contains("// [docx] Word section break converted to a standard Typst page break"), "{}", out.typst);
}
