//! Regression tests for Track A writer quality, noise reduction, and native Typst idioms.

use docx2typst_core::{CommentMode, DiagnosticCode, Options, convert};

mod common;
use common::{W_NS, minimal_doc};

#[test]
fn hoists_dominant_paragraph_justification_into_par_set_rule() {
    let body = r#"
        <w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:t>First justified paragraph.</w:t></w:r></w:p>
        <w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:t>Second justified paragraph.</w:t></w:r></w:p>
        <w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:t>Third justified paragraph.</w:t></w:r></w:p>
        <w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:t>Fourth justified paragraph.</w:t></w:r></w:p>
        <w:p><w:pPr><w:jc w:val="left"/></w:pPr><w:r><w:t>One left-aligned exception.</w:t></w:r></w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();

    assert!(out.typst.contains("#set par(justify: true)"));
    assert!(!out.typst.contains("#par(justify: true)"));
    assert!(out.typst.contains("#par(justify: false)[One left-aligned exception.]"));
}

#[test]
fn suppresses_noop_white_shading_and_white_highlight_on_white_page() {
    let body = r#"
        <w:p>
          <w:pPr><w:shd w:val="clear" w:fill="FFFFFF"/></w:pPr>
          <w:r><w:rPr><w:highlight w:val="white"/></w:rPr><w:t>Plain prose copied from browser.</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr>
            <w:shd w:val="clear" w:fill="FFFFFF"/>
            <w:pBdr><w:bottom w:val="single" w:sz="4" w:color="000000"/></w:pBdr>
          </w:pPr>
          <w:r><w:t>Bordered paragraph keeps its border.</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:shd w:val="clear" w:fill="EEEEEE"/></w:pPr>
          <w:r><w:rPr><w:highlight w:val="white"/></w:rPr><w:t>White highlight inside shaded callout stays.</w:t></w:r>
        </w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();

    assert_eq!(out.typst.matches("fill: rgb(\"#FFFFFF\")").count(), 1);
    assert!(out.typst.contains("\nPlain prose copied from browser.\n"));
    assert!(out.typst.contains("stroke: (bottom: 0.5pt)"));
    assert!(out.typst.contains("#highlight(fill: rgb(\"#FFFFFF\"))[White highlight inside shaded callout stays.]"));
}

#[test]
fn caps_repeated_inline_comments_while_preserving_exact_diagnostic_counts() {
    // 6 paragraphs each with 3 tabs -> 6 MultiStopTabApproximated occurrences in diagnostics,
    // but inline comments are capped instead of spamming 6x (12 lines).
    let row = "<w:p><w:r><w:t>A</w:t><w:tab/><w:t>B</w:t><w:tab/><w:t>C</w:t><w:tab/><w:t>D</w:t></w:r></w:p>";
    let body = row.repeat(6);
    let out = convert(&minimal_doc(&body, &[]), &Options::default()).unwrap();

    let diag = out
        .diagnostics
        .iter()
        .find(|d| d.code == DiagnosticCode::MultiStopTabApproximated)
        .expect("multi-stop-tab-approximated diagnostic should be recorded");
    assert_eq!(diag.count, 6);
    assert!(out.typst.contains("[multi-stop-tab-approximated] (6x)"));
    assert_eq!(out.typst.matches("// [docx] Custom multi-stop").count(), 1);
    assert_eq!(out.typst.matches("// Option: For aligned columns").count(), 1);
}

#[test]
fn handles_trailing_tabs_three_part_tabs_and_dot_leaders_cleanly() {
    let body = r#"
        <w:p><w:r><w:t>Trailing tabs</w:t><w:tab/><w:tab/></w:r></w:p>
        <w:p>
          <w:pPr><w:tabs><w:tab w:val="center" w:pos="4680"/><w:tab w:val="right" w:pos="9360"/></w:tabs></w:pPr>
          <w:r><w:t>Left</w:t><w:tab/><w:t>Center</w:t><w:tab/><w:t>Right</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:tabs><w:tab w:val="right" w:pos="9360" w:leader="dot"/></w:tabs></w:pPr>
          <w:r><w:t>Chapter 1</w:t><w:tab/><w:t>12</w:t></w:r>
        </w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();

    assert!(out.diagnostics.is_empty(), "got unexpected diagnostics: {:?}", out.diagnostics);
    assert!(out.typst.contains("\nTrailing tabs\n"));
    assert!(out.typst.contains("Left#h(1fr)Center#h(1fr)Right"));
    assert!(out.typst.contains("Chapter 1#box(width: 1fr, repeat[.])12"));
}

#[test]
fn avoids_false_positive_first_footer_diagnostics_and_non_first_section_context_bug() {
    let rels = br#"<Relationships>
      <Relationship Id="f1" Target="f1.xml"/>
      <Relationship Id="fdef" Target="fdef.xml"/>
    </Relationships>"#;
    let same = format!(r#"<w:ftr xmlns:w="{W_NS}"><w:p><w:r><w:t>Same Footer</w:t></w:r></w:p></w:ftr>"#);
    let body = r#"
      <w:p><w:pPr><w:sectPr>
        <w:titlePg/>
        <w:footerReference w:type="first" r:id="f1"/>
        <w:footerReference w:type="default" r:id="fdef"/>
      </w:sectPr></w:pPr><w:r><w:t>Sec 1</w:t></w:r></w:p>
      <w:p><w:pPr><w:sectPr>
        <w:titlePg/>
        <w:footerReference w:type="default" r:id="fdef"/>
      </w:sectPr></w:pPr><w:r><w:t>Sec 2</w:t></w:r></w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/_rels/document.xml.rels", rels),
            ("word/f1.xml", same.as_bytes()),
            ("word/fdef.xml", same.as_bytes()),
        ],
    );
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(!out.typst.contains("context {"));
    assert!(out.typst.contains("footer: [Same Footer]"));
    assert!(
        !out.diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::FirstFooterCommonMinimum)
    );
}

#[test]
fn hoists_table_horizontal_alignment_and_uniform_cell_strokes() {
    let border = r#"<w:tcBorders>
      <w:top w:val="single" w:sz="4" w:color="000000"/>
      <w:bottom w:val="single" w:sz="4" w:color="000000"/>
      <w:left w:val="single" w:sz="4" w:color="000000"/>
      <w:right w:val="single" w:sz="4" w:color="000000"/>
    </w:tcBorders>"#;
    let cell = |jc: &str, txt: &str| {
        format!(
            r#"<w:tc><w:tcPr>{border}<w:vAlign w:val="center"/></w:tcPr><w:p><w:pPr><w:jc w:val="{jc}"/></w:pPr><w:r><w:t>{txt}</w:t></w:r></w:p></w:tc>"#
        )
    };
    let body = format!(
        r#"<w:tbl>
          <w:tr>{}{}</w:tr>
          <w:tr>{}{}</w:tr>
        </w:tbl>"#,
        cell("center", "A"),
        cell("center", "B"),
        cell("center", "C"),
        cell("center", "D"),
    );
    let out = convert(&minimal_doc(&body, &[]), &Options::default()).unwrap();

    assert!(out.typst.contains("stroke: 0.5pt,"));
    assert!(out.typst.contains("align: center + horizon,"));
    assert!(!out.typst.contains("table.cell("));
    assert!(!out.typst.contains("#align(center)"));
}

#[test]
fn hoists_per_column_alignment_in_rectangular_tables() {
    let row = |a: &str, b: &str| {
        format!(
            r#"<w:tr>
              <w:tc><w:p><w:r><w:t>{a}</w:t></w:r></w:p></w:tc>
              <w:tc><w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>{b}</w:t></w:r></w:p></w:tc>
            </w:tr>"#
        )
    };
    let body = format!("<w:tbl>{}{}</w:tbl>", row("Item 1", "10"), row("Item 2", "20"));
    let out = convert(&minimal_doc(&body, &[]), &Options::default()).unwrap();

    assert!(out.typst.contains("align: (auto, right),"));
    assert!(!out.typst.contains("#align(right)"));
    assert!(!out.typst.contains("table.cell("));
}

#[test]
fn coalesces_runs_across_neutral_spaces_and_nests_superscripts() {
    let body = r#"
        <w:p>
          <w:r><w:rPr><w:sz w:val="20"/></w:rPr><w:t>Merbs,</w:t></w:r>
          <w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t xml:space="preserve"> </w:t></w:r>
          <w:r><w:rPr><w:sz w:val="20"/></w:rPr><w:t>Harding</w:t></w:r>
        </w:p>
        <w:p>
          <w:r><w:rPr><w:b/></w:rPr><w:t>6</w:t></w:r>
          <w:r><w:rPr><w:b/><w:vertAlign w:val="superscript"/></w:rPr><w:t>th</w:t></w:r>
          <w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve"> February</w:t></w:r>
        </w:p>
        <w:p><w:r><w:t>https://example.com and ------</w:t></w:r></w:p>
    "#;
    let out = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();

    assert!(out.typst.contains("#text(size: 10pt)[Merbs, Harding]"));
    assert!(out.typst.contains("*6#super[th] February*"));
    assert!(out.typst.contains(r"https:\//example.com"));
    assert!(!out.typst.contains(r"https\:\//"));
    assert!(out.typst.contains(r"-\--\--\-"));
}

#[test]
fn ignores_nil_between_border_and_merges_adjacent_callouts_and_normalizes_lists() {
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W_NS}">
          <w:abstractNum w:abstractNumId="1">
            <w:lvl w:ilvl="3"><w:start w:val="1"/><w:numFmt w:val="upperLetter"/><w:lvlText w:val="%4."/></w:lvl>
            <w:lvl w:ilvl="4"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%5."/></w:lvl>
          </w:abstractNum>
          <w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>
        </w:numbering>"#
    );
    let body = r#"
        <w:p>
          <w:pPr><w:pBdr><w:between w:val="nil"/></w:pBdr></w:pPr>
          <w:r><w:t>No real between border.</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:shd w:val="clear" w:fill="D9D9D9"/><w:pBdr><w:top w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/><w:left w:val="single" w:sz="4"/><w:right w:val="single" w:sz="4"/></w:pBdr></w:pPr>
          <w:r><w:t>Callout line 1</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:shd w:val="clear" w:fill="D9D9D9"/><w:pBdr><w:top w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/><w:left w:val="single" w:sz="4"/><w:right w:val="single" w:sz="4"/></w:pBdr></w:pPr>
          <w:r><w:t>Callout line 2</w:t></w:r>
        </w:p>
        <w:p><w:pPr><w:numPr><w:ilvl w:val="3"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Outer letter</w:t></w:r></w:p>
        <w:p><w:pPr><w:numPr><w:ilvl w:val="4"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Inner number</w:t></w:r></w:p>
    "#;
    let bytes = minimal_doc(body, &[("word/numbering.xml", numbering.as_bytes())]);
    let out = convert(&bytes, &Options { comments: CommentMode::Inline, ..Default::default() }).unwrap();

    assert!(
        !out.diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::ParagraphBetweenBorderApproximated)
    );
    assert_eq!(out.typst.matches("#block(width: 100%, inset: 6pt").count(), 1);
    assert!(out.typst.contains("Callout line 1\n\n  Callout line 2"));
    assert!(out.typst.contains("#set enum(numbering: \"A.1.\")"));
    assert!(out.typst.contains("  + Outer letter\n    + Inner number"));
}

#[test]
fn filters_local_file_paths_and_generic_names_from_image_alt_text() {
    let png = include_bytes!("fixtures/assets/logo.png");
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/logo.png"/>
    </Relationships>"#;
    let body = r#"
        <w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/><wp:docPr id="1" name="Picture 10" descr="C:\Users\Alice\Desktop\secret.png"/><a:blip r:embed="rId1"/></wp:inline></w:drawing></w:r></w:p>
        <w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/><wp:docPr id="2" name="Picture 11" descr="Company Logo"/><a:blip r:embed="rId1"/></wp:inline></w:drawing></w:r></w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/media/logo.png", png),
        ],
    );
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(!out.typst.contains("C:\\\\Users"));
    assert!(!out.typst.contains("Picture 10"));
    assert!(out.typst.contains("alt: \"Company Logo\""));
}
