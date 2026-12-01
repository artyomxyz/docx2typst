use docx2typst_core::{CommentMode, ConversionOutput, DiagnosticCode, Options, convert};

mod common;
use common::{W_NS, minimal_doc};

fn render(body: &str, styles: &str) -> ConversionOutput {
    let styles = format!(r#"<w:styles xmlns:w="{W_NS}">{styles}</w:styles>"#);
    let bytes = minimal_doc(body, &[("word/styles.xml", styles.as_bytes())]);
    convert(&bytes, &Options { comments: CommentMode::None, ..Default::default() }).unwrap()
}

#[test]
fn deep_word_headings_keep_their_level_for_restricted_outlines() {
    let body = r#"
      <w:p><w:fldSimple w:instr="TOC \o &quot;7-9&quot; \u"/></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading7"/></w:pPr><w:r><w:t>Seven</w:t></w:r></w:p>
      <w:p><w:pPr><w:outlineLvl w:val="8"/></w:pPr><w:r><w:t>Nine</w:t></w:r></w:p>
    "#;
    let out = render(body, "");
    assert!(out.typst.contains("======= Seven\n"));
    assert!(out.typst.contains("========= Nine\n"));
    assert!(out.typst.contains("heading.where(level: 7)"));
    assert!(out.typst.contains("heading.where(level: 9)"));
}

#[test]
fn simple_heading_field_becomes_a_live_outline() {
    let body = r#"
        <w:p><w:fldSimple w:instr=" TOC \o &quot;1-3&quot; \h \z \u ">
          <w:r><w:t>Cached entry on page 99</w:t></w:r>
        </w:fldSimple></w:p>
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>First chapter</w:t></w:r></w:p>
    "#;
    let styles = r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>
        <w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#;
    let out = render(body, styles);
    assert_eq!(out.typst.matches("#outline(").count(), 1);
    assert!(!out.typst.contains("Cached entry"));
    assert!(!out.diagnostics.iter().any(|d| d.code == DiagnosticCode::TocFieldCached));
}

#[test]
fn replaces_a_cross_paragraph_field_inside_a_content_control() {
    let body = r#"
      <w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj></w:sdtPr>
      <w:sdtContent>
        <w:p><w:r><w:t>Contents</w:t></w:r>
          <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> TO</w:instrText></w:r>
          <w:r><w:instrText>C \o "1-2" \h</w:instrText><w:fldChar w:fldCharType="separate"/></w:r>
        </w:p>
        <w:p><w:hyperlink w:anchor="_Toc001"><w:r><w:t>Stale title</w:t><w:tab/></w:r>
          <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGEREF _Toc001 \h </w:instrText></w:r>
          <w:r><w:fldChar w:fldCharType="separate"/><w:t>999</w:t><w:fldChar w:fldCharType="end"/></w:r>
        </w:hyperlink></w:p>
        <w:p><w:r><w:t>Another cached entry</w:t><w:fldChar w:fldCharType="end"/></w:r>
          <w:r><w:br w:type="page"/><w:t>Body after contents</w:t></w:r></w:p>
      </w:sdtContent></w:sdt>
      <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Fresh title</w:t></w:r></w:p>
    "#;
    let styles = r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>
        <w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#;
    let out = render(body, styles);
    assert_eq!(out.typst.matches("#outline(").count(), 1);
    assert_eq!(out.typst.matches("Contents").count(), 1);
    let outline = out.typst.find("#outline(").unwrap();
    assert!(out.typst[outline..].contains("#pagebreak("));
    assert!(out.typst[outline..].contains("Body after contents"));
    assert!(out.typst[outline..].contains("Fresh title"));
    for cached in ["Stale title", "Another cached entry", "999"] {
        assert!(!out.typst.contains(cached));
    }
    assert!(!out.diagnostics.iter().any(|d| matches!(
        d.code, DiagnosticCode::TocFieldCached | DiagnosticCode::FieldCachedResult
            | DiagnosticCode::InternalOrUnsupportedLinkAsText
    )));
}

#[test]
fn handles_word_style_names_in_a_custom_toc() {
    let styles = r#"
        <w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/>
          <w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
        <w:style w:type="paragraph" w:styleId="Lettered"><w:name w:val="Heading 3 + letter"/>
          <w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style>
        <w:style w:type="paragraph" w:styleId="Appendix"><w:name w:val="Appendix"/>
          <w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style>
    "#;
    let body = r#"
      <w:p><w:fldSimple w:instr=" TOC \h \z \t &quot;Heading 2,2,Heading 3 + letter,3&quot;">
        <w:r><w:t>Cached titles on the wrong page</w:t></w:r></w:fldSimple></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Main chapter</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Lettered"/></w:pPr><w:r><w:t>Included subsection</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Appendix"/></w:pPr><w:r><w:t>Excluded appendix</w:t></w:r></w:p>
    "#;
    let out = render(body, styles);
    assert_eq!(out.typst, include_str!("fixtures/custom-contents.typ"));
    assert!(!out.diagnostics.iter().any(|d| d.code == DiagnosticCode::TocFieldCached));
}

#[test]
fn bookmark_scoped_field_preserves_cached_paragraphs_and_reports_once() {
    let body = r#"
      <w:p><w:r><w:fldChar w:fldCharType="begin"/><w:instrText>TOC \b ChapterOne</w:instrText>
        <w:fldChar w:fldCharType="separate"/><w:t>First cached title</w:t></w:r></w:p>
      <w:p><w:r><w:t>Second cached title</w:t><w:fldChar w:fldCharType="end"/></w:r></w:p>
      <w:p><w:r><w:t>After the field</w:t></w:r></w:p>
    "#;
    let out = render(body, "");
    assert!(!out.typst.contains("#outline("));
    assert!(out.typst.contains("First cached title") && out.typst.contains("Second cached title"));
    assert!(out.typst.contains("After the field"));
    let note = out.diagnostics.iter().find(|d| d.code == DiagnosticCode::TocFieldCached).unwrap();
    assert_eq!(note.count, 1);
}

#[test]
fn unfinished_toc_cannot_consume_the_rest_of_the_document() {
    let body = r#"
      <w:p><w:r><w:fldChar w:fldCharType="begin"/><w:instrText>TOC \o "1-3"</w:instrText>
        <w:fldChar w:fldCharType="separate"/><w:t>Cache without an end marker</w:t></w:r></w:p>
      <w:p><w:r><w:t>Following chapter</w:t></w:r></w:p>
    "#;
    let out = render(body, "");
    assert!(!out.typst.contains("#outline("));
    assert!(out.typst.contains("Cache without an end marker") && out.typst.contains("Following chapter"));
    assert!(out.diagnostics.iter().any(|d| d.code == DiagnosticCode::TocFieldCached));
}
