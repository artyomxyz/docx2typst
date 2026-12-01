use docx2typst_core::{Options, convert};

mod common;
use common::{W_NS, minimal_doc};

#[test]
fn repeated_page_settings_preserve_breaks_and_counter_resets() {
    let body = r#"
      <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="a"/></w:sectPr></w:pPr><w:r><w:t>One</w:t></w:r></w:p>
      <w:p><w:pPr><w:sectPr><w:type w:val="oddPage"/><w:pgNumType w:start="8"/></w:sectPr></w:pPr><w:r><w:t>Two</w:t></w:r></w:p>
      <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="b"/></w:sectPr></w:pPr><w:r><w:t>Three</w:t></w:r></w:p>
      <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="a"/><w:type w:val="evenPage"/></w:sectPr></w:pPr><w:r><w:t>Four</w:t></w:r></w:p>
      <w:p><w:r><w:t>Five</w:t></w:r></w:p>
    "#;
    let rels = br#"<Relationships><Relationship Id="a" Target="a.xml"/><Relationship Id="b" Target="b.xml"/></Relationships>"#;
    let header = |text| format!(r#"<w:hdr xmlns:w="{W_NS}"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:hdr>"#);
    let bytes = minimal_doc(body, &[
        ("word/_rels/document.xml.rels", rels),
        ("word/a.xml", header("First").as_bytes()),
        ("word/b.xml", header("Second").as_bytes()),
    ]);
    let s = convert(&bytes, &Options::default()).unwrap().typst;
    assert_eq!(s.matches("#set page(").count(), 3);
    assert_eq!(s.matches("#pagebreak(").count(), 4);
    assert!(s.contains("header: [First]") && s.contains("header: [Second]"));
    assert!(s.contains("#pagebreak(to: \"odd\", weak: true)\n\n#counter(page).update(8)"));
    assert!(s.contains("#pagebreak(to: \"even\", weak: true)\n\n#set page("));
    assert_eq!(s.matches("header: [First]").count(), 2);
}

#[test]
fn clears_page_settings_that_would_otherwise_be_inherited() {
    let body = r#"
      <w:p><w:pPr><w:sectPr>
        <w:headerReference w:type="default" r:id="title"/>
        <w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/>
        <w:pgNumType w:fmt="upperRoman"/>
      </w:sectPr></w:pPr><w:r><w:t>Title page</w:t></w:r></w:p>
      <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="empty"/></w:sectPr></w:pPr>
        <w:r><w:t>Portrait, empty header</w:t></w:r></w:p>
      <w:p><w:r><w:t>Same settings</w:t></w:r></w:p>
    "#;
    let rels = br#"<Relationships><Relationship Id="title" Target="title.xml"/><Relationship Id="empty" Target="empty.xml"/></Relationships>"#;
    let title = format!(r#"<w:hdr xmlns:w="{W_NS}"><w:p><w:r><w:t>Title</w:t></w:r></w:p></w:hdr>"#);
    let empty = format!(r#"<w:hdr xmlns:w="{W_NS}"><w:p/></w:hdr>"#);
    let bytes = minimal_doc(body, &[
        ("word/_rels/document.xml.rels", rels),
        ("word/title.xml", title.as_bytes()),
        ("word/empty.xml", empty.as_bytes()),
    ]);
    let s = convert(&bytes, &Options::default()).unwrap().typst;
    assert_eq!(s.matches("#set page(").count(), 2);
    let last_rule = s.rsplit("#set page(").next().unwrap();
    assert!(last_rule.contains("flipped: false"));
    assert!(last_rule.contains("numbering: none"));
    assert!(last_rule.contains("header: auto"));
}

#[test]
fn repeated_footer_text_styles_are_local_and_leave_fields_unstyled() {
    let body = r#"<w:p><w:pPr><w:sectPr><w:footerReference w:type="default" r:id="f"/></w:sectPr></w:pPr>
        <w:r><w:t>Body</w:t></w:r></w:p>"#;
    let rels = br#"<Relationships><Relationship Id="f" Target="footer.xml"/></Relationships>"#;
    let span = |text| format!(r#"<w:r><w:rPr><w:rFonts w:ascii="Example Family"/><w:sz w:val="16"/><w:color w:val="335577"/></w:rPr><w:t>{text}</w:t></w:r>"#);
    let footer = format!(r#"<w:ftr xmlns:w="{W_NS}"><w:p>{}<w:fldSimple w:instr="PAGE"/>{}</w:p><w:p>{}</w:p></w:ftr>"#,
        span("Page"), span("of"), span("End"));
    let bytes = minimal_doc(body, &[
        ("word/_rels/document.xml.rels", rels),
        ("word/footer.xml", footer.as_bytes()),
    ]);
    let s = convert(&bytes, &Options::default()).unwrap().typst;
    assert_eq!(s.matches("#let footer-label = text.with(").count(), 1);
    assert_eq!(s.matches("#footer-label[").count(), 3);
    assert!(s.contains("#footer-label[Page]#context counter(page).display()#footer-label[of]"));
}
