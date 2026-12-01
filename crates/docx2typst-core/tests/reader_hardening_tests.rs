mod common;

use common::W_NS;
use docx2typst_core::{DiagnosticCode, Options, convert};
use std::io::{Cursor, Write};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_RELS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn build_zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Minimal valid 1x1 PNG header + payload sufficient for sniffing and extraction.
const TINY_PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
    b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
    0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
];

#[test]
fn many_footnotes_and_endnotes_parse_linearly_and_skip_separators() {
    let fn_count = 400usize;
    let en_count = 150usize;

    let mut body = String::new();
    let mut fn_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:footnotes xmlns:w="{W_NS}" xmlns:r="{R_NS}"
            xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
            xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:t>SEP_SHOULD_NOT_APPEAR</w:t></w:r></w:p></w:footnote>
          <w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:t>CONT_SHOULD_NOT_APPEAR</w:t></w:r></w:p></w:footnote>"#
    );
    for i in 1..=fn_count {
        body.push_str(&format!(
            r#"<w:p><w:r><w:t>Body {i}</w:t></w:r><w:r><w:footnoteReference w:id="{i}"/></w:r></w:p>"#
        ));
        if i == 1 {
            // Footnote 1 also embeds an image via footnotes.xml.rels
            fn_xml.push_str(
                r#"<w:footnote w:id="1"><w:p><w:r><w:t>Footnote 1 text</w:t></w:r>
                <w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/>
                <a:graphic><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
                <pic:blipFill><a:blip r:embed="rIdFnImg"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
                </wp:inline></w:drawing></w:r></w:p></w:footnote>"#,
            );
        } else {
            fn_xml.push_str(&format!(
                r#"<w:footnote w:id="{i}"><w:p><w:r><w:t>Footnote body {i}</w:t></w:r></w:p></w:footnote>"#
            ));
        }
    }
    fn_xml.push_str("</w:footnotes>");

    let mut en_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:endnotes xmlns:w="{W_NS}">
          <w:endnote w:type="separator" w:id="-1"><w:p><w:r><w:t>EN_SEP</w:t></w:r></w:p></w:endnote>"#
    );
    for i in 1..=en_count {
        body.push_str(&format!(
            r#"<w:p><w:r><w:t>End {i}</w:t></w:r><w:r><w:endnoteReference w:id="{i}"/></w:r></w:p>"#
        ));
        en_xml.push_str(&format!(
            r#"<w:endnote w:id="{i}"><w:p><w:r><w:t>Endnote body {i}</w:t></w:r></w:p></w:endnote>"#
        ));
    }
    en_xml.push_str("</w:endnotes>");

    let fn_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <Relationships xmlns="{PKG_RELS_NS}">
          <Relationship Id="rIdFnImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/fn_pic.png"/>
        </Relationships>"#
    );

    let bytes = common::minimal_doc(
        &body,
        &[
            ("word/footnotes.xml", fn_xml.as_bytes()),
            ("word/_rels/footnotes.xml.rels", fn_rels.as_bytes()),
            ("word/media/fn_pic.png", TINY_PNG),
            ("word/endnotes.xml", en_xml.as_bytes()),
        ],
    );

    let out = convert(&bytes, &Options::default()).unwrap();
    assert!(out.typst.contains("Footnote 1 text"));
    assert!(out.typst.contains("Footnote body 400"));
    assert!(out.typst.contains("Endnote body 1"));
    assert!(out.typst.contains("Endnote body 150"));
    assert!(!out.typst.contains("SEP_SHOULD_NOT_APPEAR"));
    assert!(!out.typst.contains("CONT_SHOULD_NOT_APPEAR"));
    assert_eq!(out.assets.get("fn_pic.png").map(Vec::as_slice), Some(TINY_PNG));
}

#[test]
fn resolves_non_standard_document_path_with_leading_slash_and_bom() {
    let mut pkg_rels = b"\xEF\xBB\xBF".to_vec();
    pkg_rels.extend_from_slice(
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <Relationships xmlns="{PKG_RELS_NS}">
              <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="/word/document2.xml"/>
            </Relationships>"#
        )
        .as_bytes(),
    );

    let mut doc_rels = b"\xEF\xBB\xBF".to_vec();
    doc_rels.extend_from_slice(
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <Relationships xmlns="{PKG_RELS_NS}">
              <Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="/word/custom_styles.xml"/>
              <Relationship Id="rIdFn" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="/word/footnotes2.xml"/>
            </Relationships>"#
        )
        .as_bytes(),
    );

    let doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:document xmlns:w="{W_NS}" xmlns:r="{R_NS}">
          <w:body>
            <w:p>
              <w:pPr><w:pStyle w:val="Heading1"/></w:pPr>
              <w:r><w:t>Custom Doc Path</w:t></w:r>
              <w:r><w:footnoteReference w:id="1"/></w:r>
            </w:p>
          </w:body>
        </w:document>"#
    );

    let styles_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:styles xmlns:w="{W_NS}">
          <w:style w:type="paragraph" w:styleId="Heading1">
            <w:name w:val="heading 1"/>
            <w:pPr><w:outlineLvl w:val="0"/></w:pPr>
          </w:style>
        </w:styles>"#
    );

    let fn_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:footnotes xmlns:w="{W_NS}">
          <w:footnote w:id="1"><w:p><w:r><w:t>Resolved custom footnote</w:t></w:r></w:p></w:footnote>
        </w:footnotes>"#
    );

    let bytes = build_zip(&[
        ("_rels/.rels", &pkg_rels),
        ("word/document2.xml", doc_xml.as_bytes()),
        ("word/_rels/document2.xml.rels", &doc_rels),
        ("word/custom_styles.xml", styles_xml.as_bytes()),
        ("word/footnotes2.xml", fn_xml.as_bytes()),
    ]);

    let out = convert(&bytes, &Options::default()).unwrap();
    assert!(out.typst.contains("= Custom Doc Path"), "typst:\n{}", out.typst);
    assert!(out.typst.contains("Resolved custom footnote"));
}

#[test]
fn resolves_root_level_document_and_sibling_parts() {
    let pkg_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <Relationships xmlns="{PKG_RELS_NS}">
          <Relationship Id="rId1" Type="http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument" Target="document.xml"/>
        </Relationships>"#
    );
    let doc_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <Relationships xmlns="{PKG_RELS_NS}">
          <Relationship Id="rIdH1" Type="http://purl.oclc.org/ooxml/officeDocument/relationships/header" Target="header1.xml"/>
        </Relationships>"#
    );
    let doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:document xmlns:w="{W_NS}" xmlns:r="{R_NS}">
          <w:body>
            <w:p><w:r><w:t>Root level body</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>
            <w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/></w:sectPr>
          </w:body>
        </w:document>"#
    );
    let header_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:hdr xmlns:w="{W_NS}"><w:p><w:r><w:t>Root Header</w:t></w:r></w:p></w:hdr>"#
    );
    let fn_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:footnotes xmlns:w="{W_NS}">
          <w:footnote w:id="1"><w:p><w:r><w:t>Root Footnote</w:t></w:r></w:p></w:footnote>
        </w:footnotes>"#
    );

    let bytes = build_zip(&[
        ("_rels/.rels", pkg_rels.as_bytes()),
        ("_rels/document.xml.rels", doc_rels.as_bytes()),
        ("document.xml", doc_xml.as_bytes()),
        ("header1.xml", header_xml.as_bytes()),
        ("footnotes.xml", fn_xml.as_bytes()),
    ]);

    let out = convert(&bytes, &Options::default()).unwrap();
    assert!(out.typst.contains("Root level body"));
    assert!(out.typst.contains("Root Header"));
    assert!(out.typst.contains("Root Footnote"));
}

#[test]
fn resolves_case_insensitive_document_and_media_paths() {
    let doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:document xmlns:w="{W_NS}" xmlns:r="{R_NS}"
            xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
            xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <w:body>
            <w:p><w:r><w:t>Case insensitive</w:t></w:r>
              <w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/>
              <a:graphic><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
              <pic:blipFill><a:blip r:embed="rIdImg"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
              </wp:inline></w:drawing></w:r>
            </w:p>
          </w:body>
        </w:document>"#
    );
    let doc_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <Relationships xmlns="{PKG_RELS_NS}">
          <Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/logo.png"/>
        </Relationships>"#
    );

    let bytes = build_zip(&[
        ("Word/Document.XML", doc_xml.as_bytes()),
        ("Word/_rels/Document.XML.rels", doc_rels.as_bytes()),
        ("Word/Media/LOGO.PNG", TINY_PNG),
    ]);

    let out = convert(&bytes, &Options::default()).unwrap();
    assert!(out.typst.contains("Case insensitive"));
    assert_eq!(out.assets.get("logo.png").map(Vec::as_slice), Some(TINY_PNG));
}

#[test]
fn skips_unused_large_blobs_and_deduplicates_repeated_images() {
    // 16 MB zero-filled blobs compress to ~16 KB in ZIP; selective reading must never
    // decompress unused embeddings, vbaProject, customXml, unreferenced media, or the
    // body of a referenced unsupported TIFF.
    let huge_zeros = vec![0u8; 16 * 1024 * 1024];
    let mut huge_tiff = vec![0u8; 16 * 1024 * 1024];
    huge_tiff[..4].copy_from_slice(b"II*\0");

    let doc_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <Relationships xmlns="{PKG_RELS_NS}">
          <Relationship Id="rIdPng" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/reused.png"/>
          <Relationship Id="rIdTif" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/scan.tif"/>
          <Relationship Id="rIdUnusedImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/orphaned.png"/>
          <Relationship Id="rIdOle" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/oleObject" Target="embeddings/huge.bin"/>
          <Relationship Id="rIdHdr" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/>
        </Relationships>"#
    );

    // Reference `rIdPng` TWICE (verifies move-on-extract keeps sniff prefix for 2nd ref),
    // reference `rIdTif` once (unsupported format caught from 512-byte sniff), and
    // reference `rIdHdr` across two sections (verifies story cache reuse).
    let img_xml = |rid: &str| {
        format!(
            r#"<w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/>
            <a:graphic><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
            <pic:blipFill><a:blip r:embed="{rid}"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
            </wp:inline></w:drawing></w:r>"#
        )
    };
    let body = format!(
        r#"<w:p>{p1}{p2}{tif}<w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdHdr"/></w:sectPr></w:pPr></w:p>
        <w:p><w:r><w:t>Second section</w:t></w:r></w:p>
        <w:sectPr><w:headerReference w:type="default" r:id="rIdHdr"/></w:sectPr>"#,
        p1 = img_xml("rIdPng"),
        p2 = img_xml("rIdPng"),
        tif = img_xml("rIdTif"),
    );
    let header_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:hdr xmlns:w="{W_NS}"><w:p><w:r><w:t>Shared Header</w:t></w:r></w:p></w:hdr>"#
    );

    let bytes = common::minimal_doc(
        &body,
        &[
            ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
            ("word/header1.xml", header_xml.as_bytes()),
            ("word/media/reused.png", TINY_PNG),
            ("word/media/scan.tif", &huge_tiff),
            ("word/media/orphaned.png", &huge_zeros),
            ("word/embeddings/huge.bin", &huge_zeros),
            ("word/vbaProject.bin", &huge_zeros),
            ("customXml/item1.xml", &huge_zeros),
        ],
    );

    let out = convert(&bytes, &Options::default()).unwrap();
    // Only the referenced PNG should be extracted, once, even though referenced twice.
    assert_eq!(out.assets.len(), 1);
    assert_eq!(out.assets.get("reused.png").map(Vec::as_slice), Some(TINY_PNG));
    assert_eq!(out.typst.matches("assets/reused.png").count(), 2);
    assert!(out.typst.contains("Shared Header"));
    assert!(
        out.diagnostics.iter().any(|d| {
            d.code == DiagnosticCode::ExternalOrMissingImageOmitted
                && d.detail
                    .as_deref()
                    .is_some_and(|s| s.contains("unsupported or unreadable image format (scan.tif)"))
        }),
        "expected unsupported image diagnostic for scan.tif, got: {:?}",
        out.diagnostics
    );
}

#[test]
fn skips_empty_endnotes_without_dangling_labels() {
    let body = r#"
        <w:p><w:r><w:t>First</w:t></w:r><w:r><w:endnoteReference w:id="2"/></w:r></w:p>
        <w:p><w:r><w:t>Second</w:t></w:r><w:r><w:endnoteReference w:id="3"/></w:r></w:p>
    "#;
    let en_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:endnotes xmlns:w="{W_NS}">
          <w:endnote w:type="separator" w:id="0"><w:p><w:r><w:separator/></w:r></w:p></w:endnote>
          <w:endnote w:type="continuationSeparator" w:id="1"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:endnote>
          <w:endnote w:id="2"><w:p><w:r><w:endnoteRef/></w:r><w:r><w:t>   </w:t></w:r></w:p></w:endnote>
          <w:endnote w:id="3"><w:p><w:r><w:endnoteRef/></w:r><w:r><w:t>Actual endnote</w:t></w:r></w:p></w:endnote>
        </w:endnotes>"#
    );

    let bytes = common::minimal_doc(body, &[("word/endnotes.xml", en_xml.as_bytes())]);
    let out = convert(&bytes, &Options::default()).unwrap();
    assert!(!out.typst.contains("<endnote-2>"));
    assert!(out.typst.contains("#link(<endnote-1>)[#super[1]]"));
    assert!(out.typst.contains("Actual endnote <endnote-1>"));

    // Document with ONLY an empty endnote must not emit an empty Endnotes section or broken link.
    let only_empty_body = r#"<w:p><w:r><w:t>Body</w:t></w:r><w:r><w:endnoteReference w:id="2"/></w:r></w:p>"#;
    let bytes2 = common::minimal_doc(only_empty_body, &[("word/endnotes.xml", en_xml.as_bytes())]);
    let out2 = convert(&bytes2, &Options::default()).unwrap();
    assert!(!out2.typst.contains("endnote-1"));
    assert!(!out2.typst.contains("= Endnotes"));
}
