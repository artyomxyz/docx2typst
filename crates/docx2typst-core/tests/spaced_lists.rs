use docx2typst_core::{Options, convert};

mod common;
use common::{W_NS, minimal_doc};

fn item(id: u8, level: u8, text: &str) -> String {
    format!(r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{id}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#)
}

fn render(body: &str) -> String {
    let numbering = format!(r#"<w:numbering xmlns:w="{W_NS}">
      <w:abstractNum w:abstractNumId="1">
        <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
        <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl>
      </w:abstractNum>
      <w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>
      <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
    </w:numbering>"#);
    let styles = format!(r#"<w:styles xmlns:w="{W_NS}"><w:docDefaults><w:pPrDefault>
        <w:pPr><w:spacing w:after="160"/></w:pPr></w:pPrDefault></w:docDefaults>
        <w:style w:type="paragraph" w:styleId="Numbered"><w:pPr><w:numPr>
        <w:numId w:val="1"/></w:numPr></w:pPr></w:style></w:styles>"#);
    let src = minimal_doc(body, &[
        ("word/numbering.xml", numbering.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
    ]);
    convert(&src, &Options::default()).unwrap().typst
}

#[test]
fn folds_uniform_spacers_only_between_siblings_of_one_numbering_instance() {
    let body = [
        item(1, 0, "One"), "<w:p/>".into(), item(1, 0, "Two"), "<w:p/>".into(),
        item(2, 0, "Restart"), "<w:p><w:r><w:t>Aside</w:t></w:r></w:p>".into(),
        item(1, 0, "Resume"), "<w:p/>".into(), item(1, 0, "Four"),
    ].concat();
    let typ = render(&body);
    assert_eq!(typ.matches("#set enum(spacing: 18pt)").count(), 2);
    assert!(typ.contains("  + One\n  + Two\n]\n\n#v(10pt)\n\n+ Restart\n\nAside"));
    assert!(typ.contains("  3. Resume\n  + Four\n]"));
}

#[test]
fn preserves_nested_items_and_layout_breaks_without_folding_the_spacer() {
    let body = [
        item(1, 0, "One"), item(1, 1, "Child"), item(1, 0, "Two"),
        "<w:p/>".into(), item(2, 0, "Again"),
        "<w:p/>".into(), "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>".into(),
        item(2, 0, "After break"),
    ].concat();
    let typ = render(&body);
    assert!(typ.contains("+ One\n  - Child\n+ Two\n\n#v(10pt)\n\n+ Again"));
    assert!(typ.contains("#pagebreak()\n\n2. After break"));
    assert!(!typ.contains("#set enum(spacing:"));
}

#[test]
fn leaves_automatic_numbering_in_tight_mixed_instance_runs() {
    // The grant template resumes style-based numbering after a direct restart. Its
    // per-instance absolute counters do not describe the labels inside the tight run.
    let body = [
        item(1, 0, "Earlier"), item(1, 0, "More"), item(1, 0, "Last"),
        "<w:p><w:r><w:t>New section</w:t></w:r></w:p>".into(),
        item(2, 0, "A"),
        r#"<w:p><w:pPr><w:pStyle w:val="Numbered"/></w:pPr><w:r><w:t>B</w:t></w:r></w:p>"#.into(),
    ].concat();
    assert!(render(&body).contains("New section\n\n+ A\n+ B"));
}
