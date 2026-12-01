use docx2typst_core::model::{Block, Document, Inline};
use docx2typst_core::reader::read_docx;
use docx2typst_core::{Options, convert};

mod common;
use common::{W_NS, minimal_doc};

fn spans(doc: &Document, index: usize) -> Vec<(&str, Option<&str>, Option<&str>)> {
    let Block::Paragraph(paragraph) = &doc.sections[0].blocks[index] else {
        panic!("expected paragraph");
    };
    paragraph.inlines.iter().map(|inline| match inline {
        Inline::Text { text, style } => (text.as_str(), style.font.as_deref(), style.lang.as_deref()),
        _ => panic!("expected text"),
    }).collect()
}

#[test]
fn a_complex_font_and_east_asian_language_do_not_override_english() {
    // Styles as used by the Commonwealth grant agreement.
    let styles = format!(r#"<w:styles xmlns:w="{W_NS}">
        <w:docDefaults><w:rPrDefault><w:rPr>
            <w:lang w:val="en-AU" w:eastAsia="en-AU" w:bidi="ar-SA"/>
        </w:rPr></w:rPrDefault></w:docDefaults>
        <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:rPr>
            <w:rFonts w:ascii="Arial" w:hAnsi="Arial"/><w:lang w:eastAsia="en-US"/>
        </w:rPr></w:style>
        <w:style w:type="paragraph" w:styleId="NormalIndent"><w:basedOn w:val="Normal"/><w:rPr>
            <w:rFonts w:cs="Angsana New"/><w:lang w:eastAsia="zh-CN" w:bidi="th-TH"/>
        </w:rPr></w:style></w:styles>"#);
    let body = r#"<w:p><w:pPr><w:pStyle w:val="NormalIndent"/></w:pPr>
        <w:r><w:t>If yes, explain why.</w:t></w:r></w:p>"#;
    let bytes = minimal_doc(body, &[("word/styles.xml", styles.as_bytes())]);
    let doc = read_docx(&bytes).unwrap();
    assert_eq!(spans(&doc, 0), [("If yes, explain why.", Some("Arial"), Some("en"))]);
    let output = convert(&bytes, &Options::default()).unwrap();
    assert!(output.typst.contains("\n\nIf yes, explain why.\n"));
    assert!(!output.typst.contains("Angsana New"));
}

#[test]
fn mixed_scripts_select_font_and_language_from_independent_slots() {
    let styles = format!(r#"<w:styles xmlns:w="{W_NS}">
        <w:docDefaults><w:rPrDefault><w:rPr>
            <w:rFonts w:ascii="Western" w:hAnsi="Extended" w:eastAsia="CJK" w:cs="Complex"/>
            <w:lang w:val="fr" w:eastAsia="ja-JP" w:bidi="ar-SA"/>
        </w:rPr></w:rPrDefault></w:docDefaults>
        <w:style w:type="character" w:styleId="Arabic"><w:rPr>
            <w:rFonts w:cs="Arabic face"/>
        </w:rPr></w:style></w:styles>"#);
    let body = r#"<w:p><w:r><w:rPr><w:rStyle w:val="Arabic"/><w:lang w:eastAsia="zh-CN"/></w:rPr>
        <w:t>Aé漢。سَلام</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:rtl/></w:rPr><w:t>ABC</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:cs/></w:rPr><w:t>123</w:t></w:r></w:p>"#;
    let doc = read_docx(&minimal_doc(body, &[("word/styles.xml", styles.as_bytes())])).unwrap();
    assert_eq!(spans(&doc, 0), [
        ("A", Some("Western"), Some("fr")),
        ("é", Some("Extended"), Some("fr")),
        ("漢。", Some("CJK"), Some("zh")),
        ("سَلام", Some("Arabic face"), Some("ar")),
    ]);
    assert_eq!(spans(&doc, 1), [("ABC", Some("Complex"), Some("ar"))]);
    assert_eq!(spans(&doc, 2), [("123", Some("Complex"), Some("ar"))]);
}

#[test]
fn theme_font_precedence_is_local_to_its_script() {
    let theme = br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements>
        <a:fontScheme><a:minorFont><a:latin typeface="Minor Latin"/><a:ea typeface="Minor CJK"/>
        <a:cs typeface="Minor Arabic"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;
    let body = r#"<w:p><w:r><w:rPr>
        <w:rFonts w:ascii="Western" w:eastAsiaTheme="minorEastAsia" w:eastAsia="Unused" w:cstheme="minorBidi"/>
        <w:lang w:val="en" w:eastAsia="ja" w:bidi="ar"/>
        </w:rPr><w:t>X日ع</w:t></w:r></w:p>"#;
    let doc = read_docx(&minimal_doc(body, &[("word/theme/theme1.xml", theme)])).unwrap();
    assert_eq!(spans(&doc, 0), [
        ("X", Some("Western"), Some("en")),
        ("日", Some("Minor CJK"), Some("ja")),
        ("ع", Some("Minor Arabic"), Some("ar")),
    ]);
}

#[test]
fn a_dominant_script_override_does_not_become_a_western_default() {
    let body = r#"<w:p><w:r><w:rPr><w:rFonts w:eastAsia="CJK"/><w:lang w:eastAsia="zh"/></w:rPr>
        <w:t>English漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢</w:t></w:r></w:p>"#;
    let output = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();
    assert!(output.typst.contains(r#"English#text(font: "CJK", lang: "zh")[漢"#), "{}", output.typst);
    assert!(!output.typst.contains("#set text("));

    let body = r#"<w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>English</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:rFonts w:eastAsia="CJK"/><w:lang w:eastAsia="zh"/></w:rPr>
        <w:t>漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢</w:t></w:r></w:p>"#;
    let output = convert(&minimal_doc(body, &[]), &Options::default()).unwrap();
    assert!(output.typst.contains("= English"));
    assert!(!output.typst.contains("#set text("));
}

#[test]
fn supplemental_theme_faces_follow_script_and_inherited_locale() {
    let theme = br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements>
        <a:fontScheme><a:majorFont><a:latin typeface="Major"/><a:ea typeface=""/>
        <a:font script="Jpan" typeface="Japanese"/><a:font script="Hant" typeface="Traditional"/>
        <a:font script="Hans" typeface="Simplified"/></a:majorFont>
        <a:minorFont><a:latin typeface="Minor"/><a:cs typeface=""/>
        <a:font script="Arab" typeface="Arabic"/><a:font script="Hebr" typeface="Hebrew"/>
        </a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;
    let styles = format!(r#"<w:styles xmlns:w="{W_NS}"><w:docDefaults><w:rPrDefault><w:rPr>
        <w:rFonts w:asciiTheme="minorAscii" w:eastAsiaTheme="majorEastAsia" w:cstheme="minorBidi"/>
        <w:lang w:val="en" w:eastAsia="zh-TW" w:bidi="ar-SA"/>
        </w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#);
    let body = r#"<w:p><w:r><w:t>W漢سא</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:lang w:eastAsia="zh-CN"/></w:rPr><w:t>漢</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:lang w:eastAsia="ja"/></w:rPr><w:t>漢。あ</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:rtl/></w:rPr><w:t>123</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:rFonts w:eastAsia="Explicit"/></w:rPr><w:t>漢</w:t></w:r></w:p>"#;
    let doc = read_docx(&minimal_doc(body, &[("word/theme/theme1.xml", theme), ("word/styles.xml", styles.as_bytes())])).unwrap();
    assert_eq!(spans(&doc, 0), [
        ("W", Some("Minor"), Some("en")),
        ("漢", Some("Traditional"), Some("zh")),
        ("س", Some("Arabic"), Some("ar")),
        ("א", Some("Hebrew"), Some("ar")),
    ]);
    assert_eq!(spans(&doc, 1), [("漢", Some("Simplified"), Some("zh"))]);
    assert_eq!(spans(&doc, 2), [("漢。あ", Some("Japanese"), Some("ja"))]);
    assert_eq!(spans(&doc, 3), [("123", Some("Arabic"), Some("ar"))]);
    assert_eq!(spans(&doc, 4), [("漢", Some("Explicit"), Some("zh"))]);
}
