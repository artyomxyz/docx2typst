mod common;

use common::{W_NS, minimal_doc};
use docx2typst_core::{CommentMode, DiagnosticCode, Options, convert};

#[test]
fn converts_inline_and_display_omml_to_native_typst_math() {
    let body = r#"
        <w:p>
          <w:r><w:t xml:space="preserve">Solve </w:t></w:r>
          <m:oMath>
            <m:rad><m:radPr><m:degHide m:val="1"/></m:radPr><m:deg/><m:e><m:r><m:t>2</m:t></m:r></m:e></m:rad>
            <m:r><m:t>+</m:t></m:r>
            <m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den><m:r><m:t>x</m:t></m:r></m:den></m:f>
          </m:oMath>
          <w:r><w:t xml:space="preserve"> for x.</w:t></w:r>
        </w:p>
        <w:p>
          <m:oMathPara>
            <m:oMath>
              <m:nary>
                <m:naryPr><m:chr m:val="∑"/><m:subHide m:val="0"/><m:supHide m:val="0"/></m:naryPr>
                <m:sub><m:r><m:t>i=1</m:t></m:r></m:sub>
                <m:sup><m:r><m:t>n</m:t></m:r></m:sup>
                <m:e><m:sSub><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sub><m:r><m:t>i</m:t></m:r></m:sub></m:sSub></m:e>
              </m:nary>
            </m:oMath>
          </m:oMathPara>
        </w:p>
        <w:p>
          <m:oMath><m:phant><m:e><m:r><m:t>fallback</m:t></m:r></m:e></m:phant></m:oMath>
        </w:p>
    "#;
    let bytes = minimal_doc(body, &[]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains("Solve $sqrt(2) + frac(1, x)$ for x."));
    assert!(out.typst.contains("$ sum_(i = 1)^n x_i $"));
    assert!(out.typst.contains("fallback"));
    assert_eq!(
        out.diagnostics
            .iter()
            .filter(|d| d.code == DiagnosticCode::EquationKeptAsLinearText)
            .count(),
        1
    );
}

#[test]
fn resolves_internal_bookmarks_and_hyperlink_fields_to_native_typst_links() {
    let styles = format!(
        r#"<w:styles xmlns:w="{W_NS}">
          <w:style w:type="paragraph" w:styleId="CustomSec">
            <w:name w:val="CustomSec"/>
            <w:pPr><w:outlineLvl w:val="0"/></w:pPr>
          </w:style>
        </w:styles>"#
    );
    let body = r#"
        <w:p><w:fldSimple w:instr="TOC \t &quot;CustomSec,1&quot;"/></w:p>
        <w:p>
          <w:r><w:t xml:space="preserve">Jump to </w:t></w:r>
          <w:hyperlink w:anchor="target_heading"><w:r><w:t>Heading</w:t></w:r></w:hyperlink>
          <w:r><w:t xml:space="preserve">, </w:t></w:r>
          <w:hyperlink w:anchor="SAME_PARA_B"><w:r><w:t>SamePara</w:t></w:r></w:hyperlink>
          <w:r><w:t xml:space="preserve">, </w:t></w:r>
          <w:fldSimple w:instr="HYPERLINK \l &quot;CellAnchor&quot;"><w:r><w:t>TableCell</w:t></w:r></w:fldSimple>
          <w:r><w:t xml:space="preserve">, </w:t></w:r>
          <w:hyperlink w:anchor="EmptyTarget"><w:r><w:t>EmptySpot</w:t></w:r></w:hyperlink>
          <w:r><w:t xml:space="preserve">, and </w:t></w:r>
          <w:hyperlink w:anchor="MissingBookmark"><w:r><w:t>Missing</w:t></w:r></w:hyperlink>
        </w:p>
        <w:p>
          <w:pPr><w:pStyle w:val="CustomSec"/></w:pPr>
          <w:bookmarkStart w:id="0" w:name="Target_Heading"/>
          <w:bookmarkStart w:id="1" w:name="_GoBack"/>
          <w:bookmarkStart w:id="2" w:name="UnreferencedBm"/>
          <w:r><w:t>Anchored Heading</w:t></w:r>
        </w:p>
        <w:p>
          <w:bookmarkStart w:id="3" w:name="same_para_a"/>
          <w:bookmarkStart w:id="4" w:name="same_para_b"/>
          <w:r><w:t>Paragraph with two bookmarks</w:t></w:r>
        </w:p>
        <w:p><w:bookmarkStart w:id="5" w:name="EmptyTarget"/></w:p>
        <w:tbl>
          <w:tr><w:tc><w:p>
            <w:bookmarkStart w:id="6" w:name="CellAnchor"/>
            <w:r><w:t>Target cell</w:t></w:r>
          </w:p></w:tc></w:tr>
        </w:tbl>
    "#;
    let bytes = minimal_doc(body, &[("word/styles.xml", styles.as_bytes())]);
    let out = convert(
        &bytes,
        &Options {
            comments: CommentMode::None,
            ..Default::default()
        },
    )
    .unwrap();

    // Case-insensitive match + TOC heading tag preserved cleanly with metadata anchor
    assert!(out.typst.contains("#link(<bm-target_heading>)[Heading]"), "typst:\n{}", out.typst);
    assert!(out.typst.contains("#metadata(none) <bm-target_heading>"));
    assert!(out.typst.contains("= Anchored Heading <toc-style-customsec>"));

    // Multiple bookmarks on one paragraph share one canonical label
    assert!(out.typst.contains("#link(<bm-same_para_b>)[SamePara]"));
    assert!(out.typst.contains("Paragraph with two bookmarks <bm-same_para_b>"));

    // HYPERLINK \l field targeting table cell
    assert!(out.typst.contains("#link(<bm-cellanchor>)[TableCell]"));
    assert!(out.typst.contains("[Target cell <bm-cellanchor>]"));

    // Empty paragraph target emits metadata anchor
    assert!(out.typst.contains("#link(<bm-emptytarget>)[EmptySpot]"));
    assert!(out.typst.contains("#metadata(none) <bm-emptytarget>"));

    // Unreferenced & _GoBack bookmarks must not clutter output
    assert!(!out.typst.contains("goback"));
    assert!(!out.typst.contains("unreferencedbm"));

    // Only the truly missing bookmark emits InternalOrUnsupportedLinkAsText
    let link_diags: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|d| d.code == DiagnosticCode::InternalOrUnsupportedLinkAsText)
        .collect();
    assert_eq!(link_diags.len(), 1);
    assert_eq!(link_diags[0].detail.as_deref(), Some("MissingBookmark"));
}

#[test]
fn attaches_bookmarks_to_callouts_and_list_items() {
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W_NS}">
          <w:abstractNum w:abstractNumId="1">
            <w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl>
          </w:abstractNum>
          <w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>
        </w:numbering>"#
    );
    let body = r#"
        <w:p>
          <w:hyperlink w:anchor="CalloutBm"><w:r><w:t>Callout</w:t></w:r></w:hyperlink>
          <w:r><w:t xml:space="preserve"> and </w:t></w:r>
          <w:hyperlink w:anchor="ListBm"><w:r><w:t>ListItem</w:t></w:r></w:hyperlink>
        </w:p>
        <w:p>
          <w:pPr><w:shd w:val="clear" w:fill="EEEEEE"/></w:pPr>
          <w:r><w:t>Callout 1</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:shd w:val="clear" w:fill="EEEEEE"/></w:pPr>
          <w:bookmarkStart w:id="0" w:name="CalloutBm"/>
          <w:r><w:t>Callout 2</w:t></w:r>
        </w:p>
        <w:bookmarkStart w:id="1" w:name="ListBm"/>
        <w:p>
          <w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>
          <w:r><w:t>List target</w:t></w:r>
        </w:p>
    "#;
    let bytes = minimal_doc(body, &[("word/numbering.xml", numbering.as_bytes())]);
    let out = convert(&bytes, &Options::default()).unwrap();

    assert!(out.typst.contains("#link(<bm-calloutbm>)[Callout]"), "typst:\n{}", out.typst);
    assert!(out.typst.contains("Callout 2 <bm-calloutbm>"));
    assert!(out.typst.contains("#link(<bm-listbm>)[ListItem]"));
    assert!(out.typst.contains("- List target <bm-listbm>"));
    assert!(!out.diagnostics.iter().any(|d| d.code == DiagnosticCode::InternalOrUnsupportedLinkAsText));
}

#[test]
fn preserves_bookmark_on_paragraph_with_only_omitted_metafile() {
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/map.emf"/>
    </Relationships>"#;
    let body = r#"
        <w:p><w:hyperlink w:anchor="MapBm"><w:r><w:t>See map</w:t></w:r></w:hyperlink></w:p>
        <w:p>
          <w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><a:blip r:embed="rId1"/></wp:inline></w:drawing></w:r>
          <w:bookmarkStart w:id="0" w:name="MapBm"/>
        </w:p>
    "#;
    let bytes = minimal_doc(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/media/map.emf", b"emf"),
        ],
    );
    let out = convert(&bytes, &Options::default()).unwrap();
    assert!(out.typst.contains("#link(<bm-mapbm>)[See map]"));
    assert!(out.typst.contains("#metadata(none) <bm-mapbm>"));
}
