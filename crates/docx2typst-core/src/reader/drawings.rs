//! DrawingML (`w:drawing`), legacy VML (`w:pict`), and OLE (`w:object`) extraction.
//!
//! Legacy WMF/EMF metafiles are intentionally treated as unsupported (no LibreOffice
//! dependency in pure-Rust/WASM) and emit a clear `MetafileUnsupported` diagnostic.

use roxmltree::Node;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{Border, BorderStyle, Inline, TextStyle};
use crate::reader::xml::{child_local, clean_hex_color, emu_to_pt, parse_unit_pt, r_attr};
use crate::reader::{ReaderCtx, Rels};

const METAFILE_EXTS: &[&str] = &["wmf", "emf", "wmz", "emz"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SniffedFormat {
    Raster(&'static str),
    Metafile,
    Unsupported,
}

/// Sniff actual image bytes so misnamed images (e.g., PNG bytes stored as `.gif`)
/// get the right extension for Typst, and corrupt/unsupported formats are caught cleanly.
fn sniff_image_format(bytes: &[u8]) -> SniffedFormat {
    if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return SniffedFormat::Raster("png");
    }
    if bytes.len() >= 3 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return SniffedFormat::Raster("jpg");
    }
    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return SniffedFormat::Raster("gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return SniffedFormat::Raster("webp");
    }
    // WMF (Aldus placeable or standard header) / EMF
    if bytes.len() >= 4
        && (bytes.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
            || bytes.starts_with(&[0x01, 0x00, 0x09, 0x00])
            || (bytes.len() >= 44 && &bytes[40..44] == b" EMF"))
    {
        return SniffedFormat::Metafile;
    }
    // SVG (UTF-8 XML/markup starting with `<svg` or `<?xml` containing `<svg`)
    let prefix_len = bytes.len().min(512);
    if let Ok(head) = std::str::from_utf8(&bytes[..prefix_len]) {
        let trimmed = head.trim_start_matches('\u{feff}').trim_start();
        if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && head.contains("<svg")) {
            return SniffedFormat::Raster("svg");
        }
    }
    SniffedFormat::Unsupported
}

pub fn parse_drawing(
    node: Node<'_, '_>,
    ctx: &mut ReaderCtx,
    rels: &Rels,
    base_run: &TextStyle,
    notes: &mut Vec<Diagnostic>,
) -> Vec<Inline> {
    let mut out = Vec::new();
    let container = child_local(node, "inline").or_else(|| child_local(node, "anchor"));
    let Some(container) = container else {
        notes.push(Diagnostic::new(DiagnosticCode::DrawingWithoutSupportedContent, None));
        return out;
    };

    let floating = container.tag_name().name() == "anchor";
    if floating {
        let has_wrap = container.children().any(|c| {
            c.is_element()
                && matches!(
                    c.tag_name().name(),
                    "wrapSquare" | "wrapTight" | "wrapThrough" | "wrapTopAndBottom"
                )
        });
        if has_wrap {
            notes.push(Diagnostic::new(DiagnosticCode::FloatingWrapApproximated, None));
        }
    }

    let extent = child_local(container, "extent");
    let width = extent.and_then(|e| e.attribute("cx")).and_then(emu_to_pt).filter(|&v| v > 0.5);
    let height = extent.and_then(|e| e.attribute("cy")).and_then(emu_to_pt).filter(|&v| v > 0.5);
    let alt = child_local(container, "docPr")
        .and_then(|d| {
            d.attribute("descr")
                .and_then(sanitize_alt_text)
                .or_else(|| d.attribute("name").and_then(sanitize_alt_text))
        });

    // 1. Check for embedded raster/SVG image (`a:blip`)
    let mut found_content = false;
    for desc in container.descendants().filter(|n| n.is_element()) {
        if desc.tag_name().name() == "blip" {
            if let Some(rid) = r_attr(desc, "embed").or_else(|| r_attr(desc, "link")) {
                if let Some(inl) = extract_image_inline(ctx, rels, rid, width, height, alt.clone(), floating, notes) {
                    out.push(inl);
                }
                found_content = true;
            }
        }
    }

    // 2. Check for DrawingML textbox (`w:txbxContent`)
    for desc in container.descendants().filter(|n| n.is_element()) {
        if desc.tag_name().name() == "txbxContent" {
            let blocks = ctx.parse_container_blocks(desc, rels, base_run);
            if !blocks.is_empty() {
                let (fill, stroke) = extract_shape_paint(container, ctx);
                // Check for unsupported text rotation/direction in bodyPr
                if let Some(bpr) = container.descendants().find(|n| n.is_element() && n.tag_name().name() == "bodyPr") {
                    if bpr.attribute("rot").is_some_and(|v| v != "0")
                        || bpr.attribute("vert").is_some_and(|v| v != "horz")
                    {
                        notes.push(Diagnostic::new(
                            DiagnosticCode::TextboxRotationOrDirectionUnsupported,
                            None,
                        ));
                    }
                }
                out.push(Inline::TextBox {
                    blocks,
                    width,
                    fill,
                    stroke,
                });
                found_content = true;
            }
        }
    }

    if !found_content {
        let kind_hint = if container.descendants().any(|n| n.tag_name().name() == "chart") {
            Some("chart".to_string())
        } else if container.descendants().any(|n| n.tag_name().name() == "relIds") {
            Some("SmartArt diagram".to_string())
        } else {
            None
        };
        let diag = Diagnostic::new(DiagnosticCode::UnsupportedVectorShapeOmitted, kind_hint);
        notes.push(diag.clone());
        out.push(Inline::Unsupported(diag));
    }

    out
}

pub fn parse_pict_or_object(
    node: Node<'_, '_>,
    ctx: &mut ReaderCtx,
    rels: &Rels,
    base_run: &TextStyle,
    notes: &mut Vec<Diagnostic>,
) -> Vec<Inline> {
    let mut out = Vec::new();
    let is_object = node.tag_name().name() == "object";
    if is_object {
        notes.push(Diagnostic::new(DiagnosticCode::EmbeddedObjectPreviewOnly, None));
    }

    let mut found = false;
    for desc in node.descendants().filter(|n| n.is_element()) {
        match desc.tag_name().name() {
            "imagedata" => {
                if let Some(rid) = r_attr(desc, "id").or_else(|| desc.attribute("relid")) {
                    let (w, h) = desc
                        .parent()
                        .and_then(|p| p.attribute("style"))
                        .map(parse_vml_size)
                        .unwrap_or((None, None));
                    if let Some(inl) = extract_image_inline(ctx, rels, rid, w, h, None, false, notes) {
                        out.push(inl);
                    }
                    found = true;
                }
            }
            "txbxContent" => {
                let blocks = ctx.parse_container_blocks(desc, rels, base_run);
                if !blocks.is_empty() {
                    let (w, _) = desc
                        .ancestors()
                        .find_map(|a| a.attribute("style").map(parse_vml_size))
                        .unwrap_or((None, None));
                    out.push(Inline::TextBox {
                        blocks,
                        width: w,
                        fill: None,
                        stroke: None,
                    });
                    found = true;
                }
            }
            _ => {}
        }
    }

    if !found && !is_object {
        let diag = Diagnostic::new(DiagnosticCode::UnsupportedLegacyShapeOmitted, None);
        notes.push(diag.clone());
        out.push(Inline::Unsupported(diag));
    }
    out
}

fn extract_image_inline(
    ctx: &mut ReaderCtx,
    rels: &Rels,
    rid: &str,
    width: Option<f64>,
    height: Option<f64>,
    alt: Option<String>,
    floating: bool,
    notes: &mut Vec<Diagnostic>,
) -> Option<Inline> {
    let Some(rel) = rels.get(rid) else {
        let diag = Diagnostic::new(
            DiagnosticCode::ExternalOrMissingImageOmitted,
            Some(format!("rId={rid}")),
        );
        notes.push(diag.clone());
        return Some(Inline::Unsupported(diag));
    };
    if rel.external {
        let diag = Diagnostic::new(
            DiagnosticCode::ExternalOrMissingImageOmitted,
            Some(rel.target.clone()),
        );
        notes.push(diag.clone());
        return Some(Inline::Unsupported(diag));
    }

    let zip_path = rel.resolve_zip_path();
    let filename = zip_path.rsplit('/').next().unwrap_or(&zip_path).to_string();
    let ext = zip_path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    if METAFILE_EXTS.contains(&ext.as_str()) {
        let diag = Diagnostic::new(DiagnosticCode::MetafileUnsupported, Some(filename));
        notes.push(diag.clone());
        return Some(Inline::Unsupported(diag));
    }

    let Some(bytes) = ctx.files.get(&zip_path) else {
        let diag = Diagnostic::new(DiagnosticCode::ExternalOrMissingImageOmitted, Some(zip_path));
        notes.push(diag.clone());
        return Some(Inline::Unsupported(diag));
    };

    let real_ext = match sniff_image_format(bytes) {
        SniffedFormat::Raster(e) => e,
        SniffedFormat::Metafile => {
            let diag = Diagnostic::new(DiagnosticCode::MetafileUnsupported, Some(filename));
            notes.push(diag.clone());
            return Some(Inline::Unsupported(diag));
        }
        SniffedFormat::Unsupported => {
            let diag = Diagnostic::new(
                DiagnosticCode::ExternalOrMissingImageOmitted,
                Some(format!("unsupported or unreadable image format ({filename})")),
            );
            notes.push(diag.clone());
            return Some(Inline::Unsupported(diag));
        }
    };

    let Some(asset_name) = ctx.extract_asset_with_ext(&zip_path, real_ext) else {
        let diag = Diagnostic::new(DiagnosticCode::ExternalOrMissingImageOmitted, Some(zip_path));
        notes.push(diag.clone());
        return Some(Inline::Unsupported(diag));
    };

    Some(Inline::Image {
        asset_name,
        width,
        height,
        alt,
        floating,
    })
}

fn extract_shape_paint(container: Node<'_, '_>, ctx: &ReaderCtx) -> (Option<String>, Option<Border>) {
    let Some(sp_pr) = container.descendants().find(|n| n.is_element() && n.tag_name().name() == "spPr") else {
        return (None, None);
    };
    let fill = child_local(sp_pr, "solidFill").and_then(|sf| extract_a_color(sf, ctx));
    let stroke = child_local(sp_pr, "ln").and_then(|ln| {
        if child_local(ln, "noFill").is_some() {
            return None;
        }
        let width = ln.attribute("w").and_then(emu_to_pt).unwrap_or(0.75).clamp(0.25, 8.0);
        let color = child_local(ln, "solidFill").and_then(|sf| extract_a_color(sf, ctx));
        Some(Border {
            color,
            width,
            style: BorderStyle::Solid,
        })
    });
    (fill, stroke)
}

fn extract_a_color(node: Node<'_, '_>, ctx: &ReaderCtx) -> Option<String> {
    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "srgbClr" => return child.attribute("val").and_then(clean_hex_color),
            "schemeClr" => {
                if let Some(val) = child.attribute("val") {
                    return ctx.theme.colors.get(val).cloned();
                }
            }
            _ => {}
        }
    }
    None
}

fn sanitize_alt_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    // Filter Office AI / auto-generated placeholder alt text
    if lower.contains("description automatically generated")
        || lower.contains("a picture containing")
    {
        return None;
    }
    // Filter leaked local filesystem paths (e.g. `C:\Users\...\image.jpg`, `Macintosh HD:...`)
    if trimmed.contains(":\\")
        || trimmed.starts_with("\\\\")
        || trimmed.starts_with('/')
        || lower.starts_with("macintosh hd:")
        || lower.contains("description: macintosh hd:")
        || lower.contains("\\appdata\\")
        || lower.contains("\\users\\")
        || lower.contains("\\documents and settings\\")
    {
        return None;
    }
    // Filter Word's generic auto-generated drawing names (`Picture 10`, `Graphic 2`, `image1.jpg`)
    for prefix in ["picture ", "graphic ", "image ", "object ", "chart ", "diagram ", "rectangle "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
        }
    }
    if let Some(rest) = lower.strip_prefix("image") {
        if let Some((digits, ext)) = rest.split_once('.') {
            if !digits.is_empty()
                && digits.chars().all(|c| c.is_ascii_digit())
                && matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "tif" | "tiff")
            {
                return None;
            }
        }
    }
    Some(trimmed.to_string())
}

fn parse_vml_size(style: &str) -> (Option<f64>, Option<f64>) {
    let mut w = None;
    let mut h = None;
    for part in style.split(';') {
        let Some((k, v)) = part.split_once(':') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            "width" => w = parse_unit_pt(v.trim(), 1.0).filter(|&x| x > 0.5),
            "height" => h = parse_unit_pt(v.trim(), 1.0).filter(|&x| x > 0.5),
            _ => {}
        }
    }
    (w, h)
}
