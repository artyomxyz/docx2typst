//! Integration tests for `docx2typst-core`: synthetic OOXML fixtures, idiomatic output, and inline diagnostics.

use docx2typst_core::{CommentMode, DiagnosticCode, Options, convert};

mod common;
use common::{W_NS, minimal_doc};

#[test]
fn equivalent_word_runs_produce_the_same_complete_source() {
    let bold = r#"<w:r><w:rPr><w:b/></w:rPr><w:t>WORD</w:t></w:r>"#;
    let split_bold = r#"<w:r><w:rPr><w:b/></w:rPr><w:t>WO</w:t></w:r>
        <w:r><w:rPr><w:b/><w:i w:val="0"/><w:color w:val="000000"/></w:rPr><w:t>RD</w:t></w:r>"#;
    let expected = include_str!("fixtures/equivalent-runs.typ");
    for runs in [bold, split_bold] {
        let body = format!(
            r#"<w:p>{runs}</w:p>
               <w:p><w:r><w:t>Plain</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>Italic</w:t></w:r></w:p>"#
        );
        let output = convert(&minimal_doc(&body, &[]), &Options::default()).unwrap();
        assert_eq!(output.typst, expected);
    }
}

#[test]
fn converts_headings_inline_styles_and_clean_page_setup() {
    let styles = format!(
        r#"<w:styles xmlns:w="{W_NS}">
          <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Georgia"/><w:sz w:val="22"/><w:lang w:val="en-US"/></w:rPr></w:rPrDefault></w:docDefaults>
          <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
        </w:styles>"#
    );
    let body = r#"
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Quarterly Report</w:t></w:r></w:p>
        <w:p>
          <w:r><w:t xml:space="preserve">Revenue grew </w:t></w:r>
          <w:r><w:rPr><w:b/></w:rPr><w:t>24%</w:t></w:r>
          <w:r><w:t xml:space="preserve"> with </w:t></w:r>
          <w:r><w:rPr><w:i/></w:rPr><w:t>strong</w:t></w:r>
          <w:r><w:t xml:space="preserve"> margins.</w:t></w:r>
        </w:p>
    "#;
    let bytes = minimal_doc(body, &[("word/styles.xml", styles.as_bytes())]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains("paper: \"us-letter\""));
    assert!(out.typst.contains("margin: 72pt"));
    assert!(out.typst.contains("#set text(font: \"Georgia\", size: 11pt, lang: \"en\")"));
    assert!(out.typst.contains("= Quarterly Report"));
    assert!(out.typst.contains("Revenue grew *24%* with _strong_ margins."));
    // Ensure clean output has zero Word-emulation runtime shims
    assert!(!out.typst.contains("top-edge:"));
    assert!(!out.typst.contains("word-justify"));
    assert!(!out.typst.contains("first-page-margin"));
}

#[test]
fn shares_heading_typography_and_preserves_local_overrides() {
    let styles = format!(
        r#"<w:styles xmlns:w="{W_NS}">
            <w:style w:type="paragraph" w:styleId="Heading1">
              <w:pPr><w:outlineLvl w:val="0"/></w:pPr>
              <w:rPr><w:sz w:val="36"/><w:color w:val="305A70"/></w:rPr>
            </w:style>
           </w:styles>"#
    );
    let body = r#"
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Budget</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr>
             <w:r><w:t xml:space="preserve">Revised </w:t></w:r>
             <w:r><w:rPr><w:color w:val="AA0000"/></w:rPr><w:t>costs</w:t></w:r></w:p>
        <w:p><w:pPr><w:outlineLvl w:val="1"/></w:pPr>
             <w:r><w:rPr><w:sz w:val="28"/></w:rPr><w:t>Sources</w:t></w:r></w:p>
        <w:p><w:pPr><w:outlineLvl w:val="2"/></w:pPr><w:r><w:t>Notes</w:t></w:r></w:p>"#;
    let bytes = minimal_doc(body, &[("word/styles.xml", styles.as_bytes())]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert_eq!(out.typst.matches("#show heading.where").count(), 2);
    assert!(out.typst.contains(r##"#show heading.where(level: 1): set text(size: 18pt, fill: rgb("#305A70"))"##));
    assert!(out.typst.contains("#show heading.where(level: 2): set text(size: 14pt)"));
    assert!(out.typst.contains("\n= Budget\n"));
    assert!(out.typst.contains(r##"= Revised #text(fill: rgb("#AA0000"))[costs]"##));
    assert!(out.typst.contains("\n== Sources\n"));
    assert!(out.typst.contains("\n=== Notes\n"));

    let no_rules = Options { emit_typography: false, ..Options::default() };
    let out = convert(&bytes, &no_rules).unwrap();
    assert!(!out.typst.contains("#show heading.where"));
    assert!(out.typst.contains("\n= Budget\n"));
    assert!(out.typst.contains("\n== #text(size: 14pt)[Sources]\n"));
}

#[test]
fn keeps_conflicting_heading_sizes_local() {
    let body = r#"
        <w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr>
            <w:r><w:rPr><w:sz w:val="36"/><w:color w:val="305A70"/></w:rPr><w:t>Budget</w:t></w:r></w:p>
        <w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr>
            <w:r><w:rPr><w:sz w:val="32"/><w:color w:val="305A70"/></w:rPr><w:t>Details</w:t></w:r></w:p>"#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();
    assert!(out.typst.contains(r##"#show heading.where(level: 1): set text(fill: rgb("#305A70"))"##));
    assert!(out.typst.contains("\n= #text(size: 18pt)[Budget]\n"));
    assert!(out.typst.contains("\n= #text(size: 16pt)[Details]\n"));
}

#[test]
fn headings_use_the_typography_actually_emitted_in_the_preamble() {
    let styles = format!(
        r#"<w:styles xmlns:w="{W_NS}">
            <w:docDefaults><w:rPrDefault><w:rPr>
                <w:rFonts w:ascii="Georgia"/><w:sz w:val="22"/><w:b w:val="0"/><w:i/>
            </w:rPr></w:rPrDefault></w:docDefaults>
            <w:style w:type="paragraph" w:styleId="Heading1">
                <w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:sz w:val="36"/></w:rPr>
            </w:style>
        </w:styles>"#
    );
    let body = r#"
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Budget</w:t></w:r></w:p>
        <w:p><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:r><w:t>Notes</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:rFonts w:ascii="Arial"/><w:sz w:val="36"/></w:rPr>
            <w:t>The dominant body typography differs from the Word defaults.</w:t></w:r></w:p>"#;
    let bytes = minimal_doc(body, &[("word/styles.xml", styles.as_bytes())]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains(r#"#set text(font: "Arial", size: 18pt)"#));
    assert!(out.typst.contains(r#"#show heading.where(level: 1): set text(font: "Georgia", size: 18pt, weight: "regular", style: "italic")"#));
    assert!(out.typst.contains(r#"#show heading.where(level: 2): set text(font: "Georgia", weight: "regular", style: "italic")"#));
    assert!(out.typst.contains("\n= Budget\n"));
    assert!(out.typst.contains("\n== Notes\n"));
}

#[test]
fn uses_native_heading_weight_and_retains_explicit_weight_and_style() {
    let styles = format!(
        r#"<w:styles xmlns:w="{W_NS}">
            <w:style w:type="paragraph" w:styleId="H1">
                <w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b w:val="0"/><w:i/></w:rPr>
            </w:style>
            <w:style w:type="paragraph" w:styleId="H2">
                <w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/></w:rPr>
            </w:style>
        </w:styles>"#
    );
    let body = r#"
        <w:p><w:pPr><w:pStyle w:val="H1"/></w:pPr>
            <w:r><w:t xml:space="preserve">Budget </w:t></w:r>
            <w:r><w:rPr><w:b/><w:i w:val="0"/></w:rPr><w:t>draft</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="H2"/></w:pPr>
            <w:r><w:t>Notes</w:t></w:r></w:p>"#;
    let out = convert(&minimal_doc(body, &[("word/styles.xml", styles.as_bytes())]), &Options::default()).unwrap();
    assert_eq!(out.typst.matches("#show heading.where").count(), 1);
    assert!(out.typst.contains(r#"#show heading.where(level: 1): set text(weight: "regular", style: "italic")"#));
    assert!(out.typst.contains(r#"= Budget #text(style: "normal", weight: "bold")[draft]"#));
    assert!(out.typst.contains("\n== Notes\n"));
}

#[test]
fn converts_nested_bullet_and_numbered_lists() {
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W_NS}">
          <w:abstractNum w:abstractNumId="1">
            <w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="&#xF0B7;"/></w:lvl>
            <w:lvl w:ilvl="1"><w:numFmt w:val="bullet"/><w:lvlText w:val="o"/></w:lvl>
          </w:abstractNum>
          <w:abstractNum w:abstractNumId="2">
            <w:lvl w:ilvl="0"><w:start w:val="3"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
          </w:abstractNum>
          <w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>
          <w:num w:numId="2"><w:abstractNumId w:val="2"/></w:num>
        </w:numbering>"#
    );
    let body = r#"
        <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Top bullet</w:t></w:r></w:p>
        <w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Nested bullet</w:t></w:r></w:p>
        <w:p><w:r><w:t>Separator</w:t></w:r></w:p>
        <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>Third item</w:t></w:r></w:p>
        <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>Fourth item</w:t></w:r></w:p>
    "#;
    let bytes = minimal_doc(body, &[("word/numbering.xml", numbering.as_bytes())]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains("- Top bullet\n  - Nested bullet"));
    assert!(out.typst.contains("3. Third item\n+ Fourth item"));
}

#[test]
fn converts_tables_with_header_colspan_rowspan_and_shading() {
    let body = r#"
        <w:tbl>
          <w:tblPr>
            <w:tblBorders>
              <w:top w:val="single" w:sz="4" w:color="000000"/>
              <w:bottom w:val="single" w:sz="4" w:color="000000"/>
              <w:left w:val="single" w:sz="4" w:color="000000"/>
              <w:right w:val="single" w:sz="4" w:color="000000"/>
              <w:insideH w:val="single" w:sz="4" w:color="000000"/>
              <w:insideV w:val="single" w:sz="4" w:color="000000"/>
            </w:tblBorders>
          </w:tblPr>
          <w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="4000"/></w:tblGrid>
          <w:tr>
            <w:trPr><w:tblHeader/></w:trPr>
            <w:tc><w:tcPr><w:gridSpan w:val="2"/><w:shd w:val="clear" w:fill="EEEEEE"/></w:tcPr><w:p><w:r><w:t>Summary</w:t></w:r></w:p></w:tc>
          </w:tr>
          <w:tr>
            <w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>Group A</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>Row 1</w:t></w:r></w:p></w:tc>
          </w:tr>
          <w:tr>
            <w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc>
            <w:tc><w:p><w:r><w:t>Row 2</w:t></w:r></w:p></w:tc>
          </w:tr>
        </w:tbl>
    "#;
    let bytes = minimal_doc(body, &[]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains("#table("));
    assert!(out.typst.contains("table.header("));
    assert!(out.typst.contains("colspan: 2, fill: rgb(\"#EEEEEE\")"));
    assert!(out.typst.contains("rowspan: 2"));
    assert!(out.typst.contains("[Row 2]"));
}

#[test]
fn emits_inline_warnings_and_options_for_metafiles_equations_and_toc() {
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/diagram.emf"/>
    </Relationships>"#;
    let body = r#"
        <w:p>
          <w:r><w:fldChar w:fldCharType="begin"/></w:r>
          <w:r><w:instrText> TOC \b "NamedBookmark" </w:instrText></w:r>
          <w:r><w:fldChar w:fldCharType="separate"/></w:r>
          <w:r><w:t>1. Intro .... 1</w:t></w:r>
          <w:r><w:fldChar w:fldCharType="end"/></w:r>
        </w:p>
        <w:p>
          <m:oMath><m:phant><m:e><m:r><m:t>E=mc</m:t></m:r><m:sSup><m:e><m:r><m:t></m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:e></m:phant></m:oMath>
        </w:p>
        <w:p>
          <w:r><w:drawing><wp:anchor><wp:wrapSquare/><wp:extent cx="914400" cy="914400"/><a:blip r:embed="rId1"/></wp:anchor></w:drawing></w:r>
        </w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/media/diagram.emf", b"fake-emf-bytes"),
        ],
    );

    // Inline mode emits actionable comments directly above affected blocks
    let out = convert(&bytes, &Options::default()).unwrap();
    let codes: Vec<DiagnosticCode> = out.diagnostics.iter().map(|d| d.code).collect();
    assert!(codes.contains(&DiagnosticCode::TocFieldCached));
    assert!(codes.contains(&DiagnosticCode::EquationKeptAsLinearText));
    assert!(codes.contains(&DiagnosticCode::MetafileUnsupported));
    assert!(codes.contains(&DiagnosticCode::FloatingWrapApproximated));
    assert!(out.typst.contains("// [docx]"));
    assert!(out.typst.contains("Intro .... 1"));
    assert!(out.typst.contains("diagram.emf"));
    assert!(out.typst.contains("Convert the WMF/EMF file externally to SVG or PNG"));
    assert!(out.assets.is_empty(), "EMF metafile should not be emitted as an image asset");

    // CommentMode::None suppresses inline/summary comments while keeping structured diagnostics
    let quiet = convert(
        &bytes,
        &Options {
            comments: CommentMode::None,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!quiet.typst.contains("// [docx]"));
    assert_eq!(quiet.diagnostics.len(), out.diagnostics.len());
}

#[test]
fn ordinary_prose_and_line_markers_have_distinct_markup() {
    let styles = format!(r#"<w:styles xmlns:w="{W_NS}">
        <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>
            <w:rPr><w:color w:val="305A70"/><w:sz w:val="36"/></w:rPr>
        </w:style></w:styles>"#);
    let body = r#"
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Budget</w:t></w:r></w:p>
        <w:p><w:r><w:t>Total = labor + materials - discount / units</w:t></w:r></w:p>
        <w:p><w:r><w:t>2026. Annual report</w:t><w:br/><w:t>+ literal plus</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Subtotal</w:t></w:r>
             <w:r><w:t xml:space="preserve"> = 12. Amount due</w:t></w:r></w:p>
        <w:p><w:r><w:t xml:space="preserve">See </w:t></w:r>
             <w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>1. Appendix</w:t></w:r></w:p>
    "#;
    let docx = minimal_doc(body, &[("word/styles.xml", styles.as_bytes())]);
    let output = convert(&docx, &Options::default()).unwrap();
    assert_eq!(output.typst, include_str!("fixtures/report.typ"));
}

#[test]
fn escapes_typst_special_characters_safely() {
    let body = r#"<w:p><w:r><w:t>Price is $50 #1 *bold* &lt;tag&gt; @ref [box] // comment https://example.com</w:t></w:r></w:p>"#;
    let bytes = minimal_doc(body, &[]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains(r"\$50"));
    assert!(out.typst.contains(r"\#1"));
    assert!(out.typst.contains(r"\*bold\*"));
    assert!(out.typst.contains(r"\<tag\>"));
    assert!(out.typst.contains(r"\@ref"));
    assert!(out.typst.contains(r"\[box\]"));
    assert!(out.typst.contains(r"\/"));
}

#[test]
fn handles_real_world_typst_syntax_edge_cases() {
    let body = r#"
        <w:p>
          <w:pPr><w:jc w:val="center"/></w:pPr>
          <w:r><w:t>Centered with trailing break</w:t><w:br/></w:r>
        </w:p>
        <w:p>
          <w:r><w:rPr><w:b/></w:rPr><w:t>/ Leading slash item</w:t></w:r>
        </w:p>
        <w:p>
          <w:r><w:tab/></w:r><w:r><w:t>(a)</w:t></w:r>
          <w:r><w:tab/><w:tab/></w:r><w:r><w:t>coalesced</w:t></w:r>
        </w:p>
        <w:p>
          <w:r><w:rPr><w:b/></w:rPr><w:t>/wrapped-in-slashes/</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:jc w:val="both"/></w:pPr>
          <w:r><w:t>Before break</w:t><w:br w:type="page"/><w:t>After break</w:t></w:r>
        </w:p>
    "#;
    let bytes = minimal_doc(body, &[]);
    let out = convert(&bytes, &Options::default()).unwrap();

    // Trailing <w:br/> must not leave `\]` before closing bracket
    assert!(!out.typst.contains(r"\]"));
    // Bold text touching `/` must use `#strong[...]` so `*/` or `/*` is never formed
    assert!(out.typst.contains("#strong[/wrapped-in-slashes/]"));
    assert!(!out.typst.contains("*/"));
    assert!(!out.typst.contains("/*"));
    // Leading `/ ` must be escaped so Typst doesn't parse a term list
    assert!(out.typst.contains(r"\/ Leading slash item"));
    // `#h(...)` before `(a)` must be terminated with `;`
    assert!(out.typst.contains("#h(2em);(a)"));
    // Consecutive tabs coalesce cleanly
    assert!(out.typst.contains("#h(4em)coalesced"));
    // Page break hoisted out of `#par(justify: true)[...]`
    assert!(out.typst.contains("#par(justify: true)[Before break]\n\n#pagebreak()\n\n#par(justify: true)[After break]"));
}

#[test]
fn sniffs_misnamed_png_stored_as_gif_and_normalizes_ragged_tables() {
    let png = include_bytes!("fixtures/assets/logo.png");
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/logo.gif"/>
    </Relationships>"#;
    let body = r#"
        <w:p>
          <w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/><a:blip r:embed="rId1"/></wp:inline></w:drawing></w:r>
        </w:p>
        <w:tbl>
          <w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>
          <w:tr>
            <w:tc><w:tcPr><w:gridSpan w:val="5"/></w:tcPr><w:p><w:r><w:t>Wide</w:t></w:r></w:p></w:tc>
          </w:tr>
          <w:tr>
            <w:tc><w:p><w:r><w:t>Only one cell</w:t></w:r></w:p></w:tc>
          </w:tr>
        </w:tbl>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/media/logo.gif", png),
        ],
    );
    let out = convert(&bytes, &Options::default()).unwrap();

    assert_eq!(out.assets["logo.png"].as_slice(), png);
    assert_eq!(out.typst, include_str!("fixtures/image-and-table.typ"));
}

#[test]
fn places_layout_breaks_in_their_surrounding_flow() {
    let numbering = format!(r#"<w:numbering xmlns:w="{W_NS}">
      <w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum>
      <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
    </w:numbering>"#);
    let bytes = minimal_doc(
        r#"
        <w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r>
          <w:t>Left</w:t><w:br w:type="column"/><w:t>Right</w:t>
          <w:br w:type="page"/><w:t>Next</w:t>
        </w:r></w:p>
        <w:p><w:r><w:br w:type="column"/></w:r></w:p>
        <w:p><w:pPr><w:sectPr><w:cols w:num="2"/></w:sectPr></w:pPr></w:p>
        <w:p><w:r><w:t>Body</w:t><w:br w:type="column"/><w:t>Next page</w:t></w:r></w:p>
        <w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:r>
          <w:br w:type="page"/><w:t>Heading</w:t><w:br w:type="page"/><w:t>continued</w:t>
        </w:r></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Cell</w:t><w:br w:type="column"/><w:t>continued</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        <w:p><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr>
          <w:r><w:t>Item</w:t><w:br w:type="page"/><w:t>continued</w:t></w:r></w:p>
        <w:p><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr><w:pageBreakBefore/></w:pPr>
          <w:r><w:t>Next item</w:t></w:r></w:p>
        "#,
        &[("word/numbering.xml", numbering.as_bytes())],
    );
    let out = convert(&bytes, &Options { comments: CommentMode::None, ..Options::default() }).unwrap();
    assert!(out.typst.contains("#align(center)[Left]\n\n  #colbreak()\n\n  #align(center)[Right]\n\n  #colbreak()\n\n  #align(center)[Next]"));
    assert_eq!(out.typst.matches("#colbreak()").count(), 3);
    assert!(out.typst.contains("Body\n\n#pagebreak()\n\nNext page"));
    assert!(out.typst.contains("#pagebreak()\n\n= Heading#linebreak()continued"));
    assert!(out.typst.contains("[Cell#linebreak()continued]"));
    assert!(out.typst.contains("+ Item#linebreak()continued\n\n#pagebreak()\n\n2. Next item"));
    let occurrences = |code| out.diagnostics.iter().find(|d| d.code == code).unwrap().count;
    assert_eq!(occurrences(DiagnosticCode::PageBreakInColumnsAsColumnBreak), 1);
    assert_eq!(occurrences(DiagnosticCode::LayoutBreakInContainerAsLineBreak), 3);
}
