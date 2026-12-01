//! Pure in-memory OOXML (`.docx`) reader.

pub mod drawings;
pub mod numbering;
pub mod omml;
mod scripts;
pub mod sections;
pub mod styles;
pub mod tables;
mod toc;
mod toc_instruction;
pub mod xml;

use roxmltree::Node;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Cursor, Read};
use zip::ZipArchive;

/// Cap single-entry pre-allocation so a corrupt/crafted ZIP declaring a huge
/// uncompressed size cannot trigger an immediate OOM before decompression.
const MAX_ZIP_PREALLOC: usize = 64 * 1024 * 1024;
/// Number of header bytes needed to sniff any supported image format (matches `drawings.rs`).
const IMAGE_SNIFF_BYTES: usize = 512;
const METAFILE_EXTS: &[&str] = &["wmf", "emf", "wmz", "emz"];

use crate::ConvertError;
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{
    Block, Document, EndnoteEntry, Inline, PageSetup, Paragraph, ParagraphRole, RunningStories,
    Section, TextStyle, TocSpec,
};
use crate::reader::drawings::{parse_drawing, parse_pict_or_object};
use crate::reader::numbering::{ListCounters, Numbering};
use crate::reader::scripts::{clean_prose_nbsp, push_run_text, western_style};
use crate::reader::sections::{SectionRefs, parse_sect_pr};
use crate::reader::styles::{
    StyleSheet, apply_direct_run_properties, apply_style_run_properties, parse_ppr,
};
use crate::reader::tables::parse_table;
use crate::reader::toc::{TocFields, append_paragraph, flow_nodes};
use crate::reader::xml::{
    Theme, child_local, child_w, extract_omml_text, map_symbol_char, r_attr, w_attr, w_bool,
};

#[derive(Debug, Clone)]
pub struct RelTarget {
    pub target: String,
    pub external: bool,
    pub base_dir: String,
    pub rel_type: String,
}

impl RelTarget {
    pub fn resolve_zip_path(&self) -> String {
        let normalized_target = self.target.replace('\\', "/");
        if normalized_target.starts_with('/') {
            return normalize_zip_path(&normalized_target);
        }
        let mut parts: Vec<&str> = self
            .base_dir
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        for seg in normalized_target.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                other => parts.push(other),
            }
        }
        parts.join("/")
    }

    fn type_matches(&self, suffix: &str) -> bool {
        self.rel_type
            .rsplit('/')
            .next()
            .is_some_and(|seg| seg.eq_ignore_ascii_case(suffix))
    }
}

pub type Rels = HashMap<String, RelTarget>;

fn normalize_zip_path(raw: &str) -> String {
    let slash = raw.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in slash.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Compute `(rels_path, base_dir)` for an OOXML part path.
/// Examples:
/// - `"word/document.xml"` -> `("word/_rels/document.xml.rels", "word")`
/// - `"document.xml"` -> `("_rels/document.xml.rels", "")`
fn rels_path_for(part_path: &str) -> (String, String) {
    let norm = normalize_zip_path(part_path);
    match norm.rsplit_once('/') {
        Some((dir, file)) => (format!("{dir}/_rels/{file}.rels"), dir.to_string()),
        None => (format!("_rels/{norm}.rels"), String::new()),
    }
}

fn bytes_to_xml_string(mut bytes: Vec<u8>) -> String {
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        bytes.drain(..3);
    }
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

/// Mirrors `drawings::sniff_image_format` so unsupported/metafile blobs (e.g. huge `.tif`,
/// `.bmp`, `.mp4`, or misnamed `.emf`) are detected from their first 512 bytes without
/// decompressing the remainder of the ZIP entry.
fn is_supported_image_header(bytes: &[u8]) -> bool {
    if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return true;
    }
    if bytes.len() >= 3 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return true;
    }
    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return true;
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return true;
    }
    if bytes.len() >= 4
        && (bytes.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
            || bytes.starts_with(&[0x01, 0x00, 0x09, 0x00])
            || (bytes.len() >= 44 && &bytes[40..44] == b" EMF"))
    {
        return false;
    }
    let prefix_len = bytes.len().min(IMAGE_SNIFF_BYTES);
    if let Ok(head) = std::str::from_utf8(&bytes[..prefix_len]) {
        let trimmed = head.trim_start_matches('\u{feff}').trim_start();
        if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && head.contains("<svg")) {
            return true;
        }
    }
    false
}

/// Lazy, selective ZIP directory index. Scans central-directory headers without
/// decompressing any entries, then decompresses only parts actually needed.
struct ZipDirectory<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    exact: HashMap<String, usize>,
    lower: HashMap<String, String>,
}

impl<'a> ZipDirectory<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, ConvertError> {
        let cursor = Cursor::new(bytes);
        let archive = ZipArchive::new(cursor).map_err(|e| ConvertError::InvalidZip(e.to_string()))?;
        let len = archive.len();
        let mut exact = HashMap::with_capacity(len);
        let mut lower = HashMap::with_capacity(len);
        for i in 0..len {
            let Some(raw_name) = archive.name_for_index(i) else {
                continue;
            };
            if raw_name.ends_with('/') || raw_name.ends_with('\\') {
                continue;
            }
            let norm = normalize_zip_path(raw_name);
            if norm.is_empty() {
                continue;
            }
            lower.entry(norm.to_ascii_lowercase()).or_insert_with(|| norm.clone());
            exact.entry(norm).or_insert(i);
        }
        Ok(Self { archive, exact, lower })
    }

    fn resolve(&self, path: &str) -> Option<(String, usize)> {
        let norm = normalize_zip_path(path);
        if let Some(&idx) = self.exact.get(&norm) {
            return Some((norm, idx));
        }
        let canonical = self.lower.get(&norm.to_ascii_lowercase())?;
        let idx = *self.exact.get(canonical)?;
        Some((canonical.clone(), idx))
    }

    fn read_bytes(&mut self, path: &str) -> Option<(String, Vec<u8>)> {
        let (canonical, idx) = self.resolve(path)?;
        let mut entry = self.archive.by_index(idx).ok()?;
        // +32 avoids `read_to_end` triggering a 2x Vec reallocation on the final EOF probe.
        let prealloc = (entry.size() as usize).saturating_add(32).min(MAX_ZIP_PREALLOC);
        let mut buf = Vec::with_capacity(prealloc);
        entry.read_to_end(&mut buf).ok()?;
        Some((canonical, buf))
    }

    fn read_xml_string(&mut self, path: &str) -> Option<(String, String)> {
        let (canonical, bytes) = self.read_bytes(path)?;
        Some((canonical, bytes_to_xml_string(bytes)))
    }

    fn parse_rels(&mut self, path: &str, base_dir: &str) -> Rels {
        let Some((_, xml)) = self.read_xml_string(path) else {
            return HashMap::new();
        };
        parse_rels_str(&xml, base_dir)
    }

    /// Read a referenced media part selectively:
    /// - Skips metafile extensions (`wmf`/`emf`/`wmz`/`emz`) with 0 bytes decompressed.
    /// - Streams only the first 512 bytes first; if the header is not a supported raster/SVG
    ///   image (e.g. a huge `.tif`, `.bmp`, `.mp4`, or misnamed `.emf`), stops decompressing
    ///   immediately and returns just the 512-byte header so `drawings.rs` still produces the
    ///   exact diagnostic without allocating megabytes of unused data.
    fn read_image_if_supported(&mut self, path: &str) -> Option<Vec<u8>> {
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if METAFILE_EXTS.contains(&ext.as_str()) {
            return None;
        }
        let (_, idx) = self.resolve(path)?;
        let mut entry = self.archive.by_index(idx).ok()?;
        let mut buf = Vec::with_capacity(IMAGE_SNIFF_BYTES);
        entry
            .by_ref()
            .take(IMAGE_SNIFF_BYTES as u64)
            .read_to_end(&mut buf)
            .ok()?;
        if !is_supported_image_header(&buf) {
            return Some(buf);
        }
        if buf.len() == IMAGE_SNIFF_BYTES {
            let target_cap = (entry.size() as usize).saturating_add(32).min(MAX_ZIP_PREALLOC);
            if target_cap > buf.len() {
                buf.reserve_exact(target_cap - buf.len());
            }
            entry.read_to_end(&mut buf).ok()?;
        }
        Some(buf)
    }
}

/// Shared in-memory archive & style context used during DOCX parsing.
pub struct ReaderCtx {
    pub files: HashMap<String, Vec<u8>>,
    pub theme: Theme,
    pub styles: StyleSheet,
    pub numbering: Numbering,
    pub counters: ListCounters,
    pub assets: BTreeMap<String, Vec<u8>>,
    asset_map: HashMap<String, String>,
    pub footnotes_xml: Option<String>,
    pub footnotes_rels: Rels,
    footnotes_cache: Option<HashMap<String, Vec<Block>>>,
    pub endnotes_xml: Option<String>,
    pub endnotes_rels: Rels,
    endnotes_cache: Option<HashMap<String, Vec<Block>>>,
    story_xmls: HashMap<String, String>,
    story_rels: HashMap<String, Rels>,
    story_cache: HashMap<String, Option<Vec<Block>>>,
    pub collected_endnotes: Vec<EndnoteEntry>,
    pub doc_diagnostics: Vec<Diagnostic>,
}

impl ReaderCtx {
    pub fn extract_asset_with_ext(&mut self, zip_path: &str, force_ext: &str) -> Option<String> {
        if let Some(existing) = self.asset_map.get(zip_path) {
            return Some(existing.clone());
        }
        // Move the full buffer out of `self.files` into `self.assets` without cloning,
        // leaving only a tiny header prefix in `self.files` so repeated references to the
        // same image in `drawings.rs` can still sniff its format before hitting `asset_map`.
        let bytes = self.files.remove(zip_path)?;
        let sniff_prefix = bytes[..bytes.len().min(IMAGE_SNIFF_BYTES)].to_vec();
        self.files.insert(zip_path.to_string(), sniff_prefix);
        let raw_name = zip_path
            .rsplit('/')
            .next()
            .unwrap_or("asset")
            .replace(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')), "_");
        let stem = raw_name
            .rsplit_once('.')
            .map(|(s, _)| s)
            .unwrap_or(&raw_name);
        let base_name = format!("{stem}.{force_ext}");
        let mut candidate = base_name.clone();
        let mut suffix = 2usize;
        while self.assets.contains_key(&candidate) {
            candidate = format!("{stem}_{suffix}.{force_ext}");
            suffix += 1;
        }
        self.assets.insert(candidate.clone(), bytes);
        self.asset_map.insert(zip_path.to_string(), candidate.clone());
        Some(candidate)
    }

    /// Parse all flow blocks (`w:p`, `w:tbl`, `w:sdt`) inside a container (cell, textbox, header, footer, note).
    pub fn parse_container_blocks(
        &mut self,
        container: Node<'_, '_>,
        rels: &Rels,
        inherited_run: &TextStyle,
    ) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut pending_bookmarks: Vec<String> = Vec::new();
        let nodes = flow_nodes(container);
        let tocs = TocFields::scan(&nodes);
        for child in nodes {
            match child.tag_name().name() {
                "bookmarkStart" => {
                    if let Some(name) = extract_bookmark_name(child) {
                        pending_bookmarks.push(name);
                    }
                }
                "p" => {
                    self.append_flow_paragraph(
                        child,
                        rels,
                        inherited_run,
                        &tocs,
                        &mut pending_bookmarks,
                        &mut blocks,
                    );
                }
                "tbl" => {
                    let mut table = parse_table(child, self, rels, inherited_run);
                    attach_pending_bookmarks_to_table(&mut table, &mut pending_bookmarks);
                    blocks.push(Block::Table(table));
                }
                "altChunk" => {
                    let mut p = Paragraph::default();
                    let diag = Diagnostic::new(DiagnosticCode::EmbeddedDocumentOmitted, None);
                    p.notes.push(diag.clone());
                    p.inlines.push(Inline::Unsupported(diag));
                    p.bookmarks.append(&mut pending_bookmarks);
                    blocks.push(Block::Paragraph(p));
                }
                _ => {}
            }
        }
        blocks
    }

    fn append_flow_paragraph<'a>(
        &mut self,
        node: Node<'a, 'a>,
        rels: &Rels,
        inherited_run: &TextStyle,
        tocs: &TocFields,
        pending_bookmarks: &mut Vec<String>,
        blocks: &mut Vec<Block>,
    ) -> Option<Node<'a, 'a>> {
        let mut notes = Vec::new();
        let ppr_node = child_w(node, "pPr");
        let sect_pr = ppr_node.and_then(|p| child_w(p, "sectPr"));
        if tocs.consumes_paragraph(node) {
            pending_bookmarks.clear();
            return sect_pr;
        }
        let parsed_ppr = ppr_node.map(|p| parse_ppr(p, &self.theme, &mut notes));

        let style_id = parsed_ppr.as_ref().and_then(|p| p.style_id.as_deref());
        let resolved = self.styles.resolve_paragraph_style_over(style_id, inherited_run, &mut notes);
        let style_name = resolved.name.or_else(|| style_id.map(str::to_owned));

        let mut p_style = resolved.p_pr;
        let r_style = resolved.r_pr;

        let mut heading_level = resolved.outline_level;
        let mut num_id = resolved.num_id;
        let mut ilvl = resolved.ilvl.unwrap_or(0);

        if let Some(pp) = parsed_ppr {
            pp.apply_to(&mut p_style);
            if let Some(ol) = pp.outline_level {
                heading_level = Some(ol);
            }
            if let Some(nid) = pp.num_id {
                num_id = Some(nid);
            }
            if let Some(lv) = pp.ilvl {
                ilvl = lv;
            }
            // Note: Per ECMA-376 §17.3.1.29, `<w:pPr><w:rPr>` applies only to the paragraph
            // mark glyph (`¶`) and numbering marker, never to text `<w:r>` runs in the paragraph.
            let _ = pp.p_rpr;
        }

        if p_style.rtl {
            notes.push(Diagnostic::new(DiagnosticCode::RtlLayoutApproximated, None));
        }

        let list = num_id
            .as_deref()
            .and_then(|nid| self.numbering.resolve(nid, ilvl, &mut self.counters, &mut notes));

        let mut bookmarks = std::mem::take(pending_bookmarks);
        let mut field_state = FieldParser { stack: Vec::new(), tocs };
        let mut inlines = self.parse_inline_children(
            node,
            rels,
            &r_style,
            &mut notes,
            &mut field_state,
            &mut bookmarks,
        );
        clean_prose_nbsp(&mut inlines);

        let had_heading = heading_level.is_some();
        if had_heading && !inlines_have_non_whitespace_text(&inlines) {
            heading_level = None;
        }
        let role = if resolved.role == ParagraphRole::Title && had_heading {
            ParagraphRole::Normal
        } else {
            resolved.role
        };

        let para = Paragraph {
            inlines,
            style: p_style,
            text_style: western_style(r_style),
            heading_level,
            role,
            list,
            style_name,
            is_toc_title: false,
            bookmarks,
            notes,
        };
        append_paragraph(blocks, para, tocs.live_field_touches(node));
        sect_pr
    }

    fn parse_inline_children(
        &mut self,
        parent: Node<'_, '_>,
        rels: &Rels,
        base_run: &TextStyle,
        notes: &mut Vec<Diagnostic>,
        field: &mut FieldParser<'_>,
        bookmarks: &mut Vec<String>,
    ) -> Vec<Inline> {
        let mut out = Vec::new();
        for child in parent.children().filter(|n| n.is_element()) {
            if field.tocs.handle(child, notes, &mut out) {
                continue;
            }
            match child.tag_name().name() {
                "pPr" | "del" | "moveFrom" | "bookmarkEnd" | "proofErr"
                | "commentRangeStart" | "commentRangeEnd" | "commentReference" => {}
                "bookmarkStart" => {
                    if let Some(name) = extract_bookmark_name(child) {
                        bookmarks.push(name);
                    }
                }
                "r" => {
                    self.parse_run(child, rels, base_run, notes, field, &mut out);
                }
                "hyperlink" => {
                    let target = r_attr(child, "id")
                        .and_then(|rid| rels.get(rid))
                        .filter(|r| {
                            let t = r.target.trim();
                            !t.is_empty()
                                && (r.external || t.starts_with("http") || t.starts_with("mailto:"))
                        })
                        .map(|r| r.target.trim().to_string());
                    let children = self.parse_inline_children(child, rels, base_run, notes, field, bookmarks);
                    if let Some(url) = target {
                        if !children.is_empty() {
                            out.push(Inline::Link { target: url, children });
                        }
                    } else if let Some(anchor) = w_attr(child, "anchor")
                        .map(str::trim)
                        .filter(|a| !a.is_empty())
                    {
                        if !children.is_empty() {
                            out.push(Inline::InternalLink {
                                anchor: anchor.to_string(),
                                children,
                            });
                        }
                    } else {
                        out.extend(children);
                    }
                }
                "fldSimple" => {
                    let instr = w_attr(child, "instr").unwrap_or("");
                    if let Some(spec) = TocSpec::from_instruction(instr) {
                        out.push(Inline::TableOfContents(spec));
                        continue;
                    }
                    let children = self.parse_inline_children(child, rels, base_run, notes, field, bookmarks);
                    emit_field_result(instr, children, notes, &mut out);
                }
                "ins" | "smartTag" | "customXml" | "moveTo" => {
                    let nested = self.parse_inline_children(child, rels, base_run, notes, field, bookmarks);
                    out.extend(nested);
                }
                "sdt" => {
                    // Check for Word 2010+ checkbox content control (`w14:checkbox`)
                    if let Some(cb) = child.descendants().find(|n| n.is_element() && n.tag_name().name() == "checkbox") {
                        let checked = cb
                            .descendants()
                            .find(|n| n.is_element() && n.tag_name().name() == "checked")
                            .and_then(|c| w_attr(c, "val"))
                            .is_some_and(|v| v == "1" || v == "true");
                        out.push(Inline::Checkbox { checked });
                    } else if let Some(content) = child_w(child, "sdtContent") {
                        let nested = self.parse_inline_children(content, rels, base_run, notes, field, bookmarks);
                        out.extend(nested);
                    }
                }
                "oMath" | "oMathPara" => {
                    if let Some((body, display)) = omml::omml_to_typst_math_expr(child) {
                        out.push(Inline::Math { body, display });
                    } else {
                        let txt = extract_omml_text(child);
                        if !txt.is_empty() {
                            notes.push(Diagnostic::new(DiagnosticCode::EquationKeptAsLinearText, None));
                            out.push(Inline::Text {
                                text: txt,
                                style: base_run.clone(),
                            });
                        }
                    }
                }
                "AlternateContent" => {
                    let chosen = child_local(child, "Choice").or_else(|| child_local(child, "Fallback"));
                    if let Some(branch) = chosen {
                        let nested = self.parse_inline_children(branch, rels, base_run, notes, field, bookmarks);
                        out.extend(nested);
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn parse_run(
        &mut self,
        node: Node<'_, '_>,
        rels: &Rels,
        base_run: &TextStyle,
        notes: &mut Vec<Diagnostic>,
        field: &mut FieldParser<'_>,
        out: &mut Vec<Inline>,
    ) {
        let mut run_style = base_run.clone();
        if let Some(rpr) = child_w(node, "rPr") {
            if let Some(r_style_id) = child_w(rpr, "rStyle").and_then(|n| w_attr(n, "val")) {
                let char_style = self.styles.resolve_character_style(r_style_id, notes);
                apply_style_run_properties(&mut run_style, &char_style);
            }
            apply_direct_run_properties(&mut run_style, rpr, &self.theme, notes);
        }

        // Check for complex field state transitions inside this run
        for child in node.children().filter(|n| n.is_element()) {
            if field.tocs.handle(child, notes, out) {
                continue;
            }
            match child.tag_name().name() {
                "rPr" => {}
                "fldChar" => {
                    let kind = w_attr(child, "fldCharType").unwrap_or("");
                    match kind {
                        "begin" => {
                            let checkbox = child.descendants().find(|n| n.is_element() && n.tag_name().name() == "checkBox");
                            if let Some(cb) = checkbox {
                                let checked = child_w(cb, "checked")
                                    .or_else(|| child_w(cb, "default"))
                                    .is_some_and(w_bool);
                                field.begin_checkbox(checked);
                            } else {
                                field.begin();
                            }
                        }
                        "separate" => field.separate(),
                        "end" => {
                            if let Some((instr, result_inlines, checkbox)) = field.end() {
                                if let Some(checked) = checkbox {
                                    out.push(Inline::Checkbox { checked });
                                } else {
                                    emit_field_result(&instr, result_inlines, notes, out);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                "instrText" => {
                    if let Some(txt) = child.text() {
                        field.push_instr(txt);
                    }
                }
                _ => {
                    if run_style.vanish || field.in_instruction() {
                        continue;
                    }
                    let mut produced = Vec::new();
                    self.parse_run_leaf(child, rels, &run_style, notes, &mut produced);
                    if field.in_result() {
                        field.push_result(produced);
                    } else {
                        out.extend(produced);
                    }
                }
            }
        }
    }

    fn parse_run_leaf(
        &mut self,
        child: Node<'_, '_>,
        rels: &Rels,
        run_style: &TextStyle,
        notes: &mut Vec<Diagnostic>,
        out: &mut Vec<Inline>,
    ) {
        match child.tag_name().name() {
            "t" => {
                if let Some(text) = child.text() {
                    push_run_text(text, run_style, notes, out);
                }
            }
            "sym" => {
                let font = w_attr(child, "font").unwrap_or("");
                if let Some(ch) = w_attr(child, "char")
                    .and_then(|s| u32::from_str_radix(s, 16).ok())
                    .and_then(char::from_u32)
                {
                    let rep = map_symbol_char(font, ch).unwrap_or(ch);
                    notes.push(Diagnostic::new(
                        DiagnosticCode::SymbolFontCharacterApproximated,
                        if font.is_empty() { None } else { Some(font.to_string()) },
                    ));
                    out.push(Inline::Text {
                        text: rep.to_string(),
                        style: run_style.clone(),
                    });
                }
            }
            "tab" | "ptab" => out.push(Inline::Tab),
            "cr" => out.push(Inline::LineBreak),
            "noBreakHyphen" => out.push(Inline::Text {
                text: "\u{2011}".to_string(),
                style: run_style.clone(),
            }),
            "softHyphen" => {}
            "br" => match w_attr(child, "type") {
                Some("page") => out.push(Inline::PageBreak),
                Some("column") => out.push(Inline::ColumnBreak),
                _ => out.push(Inline::LineBreak),
            },
            "drawing" => {
                out.extend(parse_drawing(child, self, rels, run_style, notes));
            }
            "pict" | "object" => {
                out.extend(parse_pict_or_object(child, self, rels, run_style, notes));
            }
            "AlternateContent" => {
                // Prefer Choice (DrawingML) when available, else Fallback (VML)
                let chosen = child_local(child, "Choice").or_else(|| child_local(child, "Fallback"));
                if let Some(branch) = chosen {
                    for sub in branch.children().filter(|n| n.is_element()) {
                        self.parse_run_leaf(sub, rels, run_style, notes, out);
                    }
                }
            }
            "footnoteReference" => {
                if let Some(id) = w_attr(child, "id") {
                    if let Some(blocks) = self.load_note_blocks(id, false) {
                        let custom_mark = w_attr(child, "customMarkFollows")
                            .is_some_and(|v| v == "1" || v == "true")
                            .then(|| id.to_string());
                        out.push(Inline::Footnote {
                            blocks,
                            custom_mark,
                        });
                    }
                }
            }
            "endnoteReference" => {
                if let Some(id) = w_attr(child, "id") {
                    if let Some(blocks) = self.load_note_blocks(id, true) {
                        if blocks_have_visible_content(&blocks) {
                            let number = self.collected_endnotes.len() + 1;
                            self.collected_endnotes.push(EndnoteEntry {
                                id: id.to_string(),
                                number,
                                custom_mark: None,
                                blocks,
                            });
                            out.push(Inline::EndnoteRef {
                                number,
                                custom_mark: None,
                            });
                        }
                    }
                }
            }
            "pgNum" => out.push(Inline::PageNumber),
            _ => {}
        }
    }

    fn load_note_blocks(&mut self, id: &str, is_endnote: bool) -> Option<Vec<Block>> {
        let already_loaded = if is_endnote {
            self.endnotes_cache.is_some()
        } else {
            self.footnotes_cache.is_some()
        };
        if !already_loaded {
            // Initialize cache before parsing so any malformed recursive note reference
            // cannot re-enter parsing infinitely.
            if is_endnote {
                self.endnotes_cache = Some(HashMap::new());
            } else {
                self.footnotes_cache = Some(HashMap::new());
            }
            let xml = if is_endnote {
                self.endnotes_xml.take()
            } else {
                self.footnotes_xml.take()
            };
            let rels = if is_endnote {
                std::mem::take(&mut self.endnotes_rels)
            } else {
                std::mem::take(&mut self.footnotes_rels)
            };
            if let Some(xml) = xml {
                if let Ok(doc) = roxmltree::Document::parse(&xml) {
                    let tag = if is_endnote { "endnote" } else { "footnote" };
                    let default_run = self.styles.doc_default_run.clone();
                    let mut parsed_notes = HashMap::new();
                    for n in doc.root_element().children().filter(|n| n.is_element() && n.tag_name().name() == tag) {
                        if matches!(w_attr(n, "type"), Some("separator" | "continuationSeparator")) {
                            continue;
                        }
                        if let Some(note_id) = w_attr(n, "id") {
                            let blocks = self.parse_container_blocks(n, &rels, &default_run);
                            parsed_notes.insert(note_id.to_string(), blocks);
                        }
                    }
                    if is_endnote {
                        self.endnotes_cache = Some(parsed_notes);
                    } else {
                        self.footnotes_cache = Some(parsed_notes);
                    }
                }
            }
        }
        let cache = if is_endnote {
            self.endnotes_cache.as_ref()?
        } else {
            self.footnotes_cache.as_ref()?
        };
        cache.get(id).cloned()
    }

    fn load_story_blocks(&mut self, rid: &str, doc_rels: &Rels, default_run: &TextStyle) -> Option<Vec<Block>> {
        let rel = doc_rels.get(rid)?;
        let zip_path = rel.resolve_zip_path();
        if let Some(cached) = self.story_cache.get(&zip_path) {
            return cached.clone();
        }
        let xml = self.story_xmls.remove(&zip_path)?;
        let story_rels = self.story_rels.remove(&zip_path).unwrap_or_default();
        let blocks = roxmltree::Document::parse(&xml)
            .ok()
            .map(|parsed| self.parse_container_blocks(parsed.root_element(), &story_rels, default_run));
        self.story_cache.insert(zip_path, blocks.clone());
        blocks
    }
}

#[derive(Default)]
struct FieldFrame {
    instr: String,
    in_result: bool,
    result: Vec<Inline>,
    checkbox: Option<bool>,
}

struct FieldParser<'a> {
    stack: Vec<FieldFrame>,
    tocs: &'a TocFields,
}

impl FieldParser<'_> {
    fn begin(&mut self) {
        self.stack.push(FieldFrame::default());
    }

    fn begin_checkbox(&mut self, checked: bool) {
        self.stack.push(FieldFrame {
            checkbox: Some(checked),
            ..Default::default()
        });
    }

    fn separate(&mut self) {
        if let Some(top) = self.stack.last_mut() {
            top.in_result = true;
        }
    }

    fn end(&mut self) -> Option<(String, Vec<Inline>, Option<bool>)> {
        let top = self.stack.pop()?;
        if let Some(parent) = self.stack.last_mut() {
            if parent.in_result {
                parent.result.extend(top.result);
                return None;
            }
        }
        Some((top.instr, top.result, top.checkbox))
    }

    fn push_instr(&mut self, s: &str) {
        if let Some(top) = self.stack.last_mut() {
            if !top.in_result {
                top.instr.push_str(s);
            }
        }
    }

    fn in_instruction(&self) -> bool {
        self.stack.last().is_some_and(|f| !f.in_result)
    }

    fn in_result(&self) -> bool {
        self.stack.last().is_some_and(|f| f.in_result)
    }

    fn push_result(&mut self, items: Vec<Inline>) {
        if let Some(top) = self.stack.last_mut() {
            top.result.extend(items);
        }
    }
}

fn emit_field_result(
    instr: &str,
    cached: Vec<Inline>,
    notes: &mut Vec<Diagnostic>,
    out: &mut Vec<Inline>,
) {
    let trimmed = instr.trim();
    if toc::is_toc_instruction(trimmed) {
        notes.push(toc::cached_diagnostic(trimmed));
        out.extend(cached);
        return;
    }
    let keyword = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();

    match keyword.as_str() {
        "PAGE" => out.push(Inline::PageNumber),
        "NUMPAGES" => out.push(Inline::TotalPages),
        "HYPERLINK" => {
            if let Some(arg) = extract_quoted_arg(trimmed) {
                let is_local = has_hyperlink_local_switch(trimmed);
                if !is_local
                    && (arg.starts_with("http://")
                        || arg.starts_with("https://")
                        || arg.starts_with("mailto:"))
                {
                    if !cached.is_empty() {
                        out.push(Inline::Link {
                            target: arg,
                            children: cached,
                        });
                        return;
                    }
                } else if is_local && !arg.trim().is_empty() {
                    if !cached.is_empty() {
                        out.push(Inline::InternalLink {
                            anchor: arg.trim().to_string(),
                            children: cached,
                        });
                        return;
                    }
                } else {
                    notes.push(Diagnostic::new(
                        DiagnosticCode::InternalOrUnsupportedLinkAsText,
                        Some(arg),
                    ));
                }
            }
            out.extend(cached);
        }
        "MACROBUTTON" => {
            notes.push(Diagnostic::new(DiagnosticCode::MacroButtonAsText, None));
            if !cached.is_empty() {
                out.extend(cached);
            } else {
                // MACROBUTTON MacroName Display Text
                let parts: Vec<&str> = trimmed.splitn(3, char::is_whitespace).collect();
                if let Some(label) = parts.get(2) {
                    out.push(Inline::Text {
                        text: label.trim().to_string(),
                        style: TextStyle::default(),
                    });
                }
            }
        }
        "" => out.extend(cached),
        other => {
            if !cached.is_empty() {
                notes.push(Diagnostic::new(
                    DiagnosticCode::FieldCachedResult,
                    Some(other.to_string()),
                ));
                out.extend(cached);
            }
        }
    }
}

fn extract_quoted_arg(instr: &str) -> Option<String> {
    let start = instr.find('"')? + 1;
    let rest = &instr[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn has_hyperlink_local_switch(instr: &str) -> bool {
    instr.split_whitespace().any(|tok| tok == r"\l")
}

fn extract_bookmark_name(node: Node<'_, '_>) -> Option<String> {
    w_attr(node, "name")
        .map(str::trim)
        .filter(|n| !n.is_empty() && *n != "_GoBack")
        .map(str::to_string)
}

fn attach_pending_bookmarks_to_table(table: &mut crate::model::Table, pending: &mut Vec<String>) {
    if pending.is_empty() {
        return;
    }
    for row in &mut table.rows {
        for cell in &mut row.cells {
            for block in &mut cell.blocks {
                if let Block::Paragraph(p) = block {
                    p.bookmarks.append(pending);
                    return;
                }
            }
        }
    }
}

fn inlines_have_non_whitespace_text(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inl| match inl {
        Inline::Text { text, .. } => !text.trim().is_empty(),
        Inline::Math { body, .. } => !body.trim().is_empty(),
        Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
            inlines_have_non_whitespace_text(children)
        }
        Inline::PageNumber | Inline::TotalPages => true,
        Inline::LineBreak
        | Inline::PageBreak
        | Inline::ColumnBreak
        | Inline::Tab
        | Inline::Image { .. }
        | Inline::Footnote { .. }
        | Inline::EndnoteRef { .. }
        | Inline::TableOfContents(_)
        | Inline::Checkbox { .. }
        | Inline::TextBox { .. }
        | Inline::Unsupported(_) => false,
    })
}

fn inlines_have_visible_content(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inl| match inl {
        Inline::Text { text, .. } => !text.trim().is_empty(),
        Inline::Math { body, .. } => !body.trim().is_empty(),
        Inline::LineBreak | Inline::Tab | Inline::Unsupported(_) => false,
        Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
            inlines_have_visible_content(children)
        }
        Inline::Footnote { blocks, .. } | Inline::TextBox { blocks, .. } => {
            blocks_have_visible_content(blocks)
        }
        Inline::PageBreak
        | Inline::ColumnBreak
        | Inline::Image { .. }
        | Inline::EndnoteRef { .. }
        | Inline::PageNumber
        | Inline::TotalPages
        | Inline::TableOfContents(_)
        | Inline::Checkbox { .. } => true,
    })
}

fn blocks_have_visible_content(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| match b {
        Block::Paragraph(p) => p.list.is_some() || inlines_have_visible_content(&p.inlines),
        Block::Table(t) => !t.rows.is_empty(),
    })
}

fn parse_rels_str(xml: &str, base_dir: &str) -> Rels {
    let mut map = HashMap::new();
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return map;
    };
    for rel in doc
        .root_element()
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "Relationship")
    {
        let Some(id) = rel.attribute("Id") else { continue };
        let Some(target) = rel.attribute("Target") else { continue };
        let external = rel.attribute("TargetMode") == Some("External");
        let rel_type = rel.attribute("Type").unwrap_or("").to_string();
        map.insert(
            id.to_string(),
            RelTarget {
                target: target.to_string(),
                external,
                base_dir: base_dir.to_string(),
                rel_type,
            },
        );
    }
    map
}

fn resolve_main_document_path(dir: &ZipDirectory<'_>, pkg_rels: &Rels) -> Option<String> {
    let mut office_targets: Vec<String> = pkg_rels
        .values()
        .filter(|r| !r.external && r.type_matches("officeDocument"))
        .map(RelTarget::resolve_zip_path)
        .collect();
    office_targets.sort();
    for target in office_targets {
        if let Some((canonical, _)) = dir.resolve(&target) {
            return Some(canonical);
        }
    }
    dir.resolve("word/document.xml").map(|(canonical, _)| canonical)
}

fn resolve_core_properties_path(dir: &ZipDirectory<'_>, pkg_rels: &Rels) -> Option<String> {
    let mut targets: Vec<String> = pkg_rels
        .values()
        .filter(|r| !r.external && r.type_matches("core-properties"))
        .map(RelTarget::resolve_zip_path)
        .collect();
    targets.sort();
    for target in targets {
        if let Some((canonical, _)) = dir.resolve(&target) {
            return Some(canonical);
        }
    }
    dir.resolve("docProps/core.xml").map(|(canonical, _)| canonical)
}

#[derive(Default)]
struct CoreProperties {
    title: Option<String>,
    authors: Vec<String>,
    keywords: Vec<String>,
}

fn parse_core_properties(xml: &str) -> CoreProperties {
    let mut out = CoreProperties::default();
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return out;
    };
    for child in doc.root_element().children().filter(|n| n.is_element()) {
        let text: String = child
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        match child.tag_name().name() {
            "title" => {
                if out.title.is_none() {
                    out.title = Some(trimmed.to_string());
                }
            }
            "creator" => {
                for author in trimmed.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                    out.authors.push(author.to_string());
                }
            }
            "keywords" => {
                for kw in trimmed.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
                    out.keywords.push(kw.to_string());
                }
            }
            _ => {}
        }
    }
    out
}

fn resolve_doc_part(
    dir: &ZipDirectory<'_>,
    doc_rels: &Rels,
    doc_base_dir: &str,
    rel_suffix: &str,
    default_rel_path: &str,
) -> Option<String> {
    let mut rel_targets: Vec<String> = doc_rels
        .values()
        .filter(|r| !r.external && r.type_matches(rel_suffix))
        .map(RelTarget::resolve_zip_path)
        .collect();
    rel_targets.sort();
    for target in rel_targets {
        if let Some((canonical, _)) = dir.resolve(&target) {
            return Some(canonical);
        }
    }
    let sibling = if doc_base_dir.is_empty() {
        default_rel_path.to_string()
    } else {
        format!("{doc_base_dir}/{default_rel_path}")
    };
    if let Some((canonical, _)) = dir.resolve(&sibling) {
        return Some(canonical);
    }
    if doc_base_dir != "word" {
        if let Some((canonical, _)) = dir.resolve(&format!("word/{default_rel_path}")) {
            return Some(canonical);
        }
    }
    None
}

#[derive(Default)]
struct PartScan {
    story_rids: HashSet<String>,
    image_rids: HashSet<String>,
    has_footnotes: bool,
    has_endnotes: bool,
}

fn scan_xml_references(doc: &roxmltree::Document<'_>, out: &mut PartScan) {
    for node in doc.descendants().filter(|n| n.is_element()) {
        match node.tag_name().name() {
            "headerReference" | "footerReference" => {
                if let Some(rid) = r_attr(node, "id") {
                    out.story_rids.insert(rid.to_string());
                }
            }
            "blip" => {
                if let Some(rid) = r_attr(node, "embed").or_else(|| r_attr(node, "link")) {
                    out.image_rids.insert(rid.to_string());
                }
            }
            "imagedata" => {
                if let Some(rid) = r_attr(node, "id").or_else(|| node.attribute("relid")) {
                    out.image_rids.insert(rid.to_string());
                }
            }
            "footnoteReference" => out.has_footnotes = true,
            "endnoteReference" => out.has_endnotes = true,
            _ => {}
        }
    }
}

fn load_referenced_images(
    dir: &mut ZipDirectory<'_>,
    rels: &Rels,
    rids: &HashSet<String>,
    files: &mut HashMap<String, Vec<u8>>,
) {
    for rid in rids {
        let Some(rel) = rels.get(rid) else { continue };
        if rel.external {
            continue;
        }
        let zip_path = rel.resolve_zip_path();
        if files.contains_key(&zip_path) {
            continue;
        }
        if let Some(bytes) = dir.read_image_if_supported(&zip_path) {
            files.insert(zip_path, bytes);
        }
    }
}

fn load_note_part_images(
    dir: &mut ZipDirectory<'_>,
    rels: &Rels,
    xml: &str,
    files: &mut HashMap<String, Vec<u8>>,
) {
    for (rid, rel) in rels {
        if rel.external {
            continue;
        }
        let is_image_rel = rel.type_matches("image")
            || rel.type_matches("hdphoto")
            || (rel.rel_type.is_empty() && !rel.target.to_ascii_lowercase().ends_with(".xml"));
        if !is_image_rel || !xml.contains(rid.as_str()) {
            continue;
        }
        let zip_path = rel.resolve_zip_path();
        if files.contains_key(&zip_path) {
            continue;
        }
        if let Some(bytes) = dir.read_image_if_supported(&zip_path) {
            files.insert(zip_path, bytes);
        }
    }
}

pub fn read_docx(bytes: &[u8]) -> Result<Document, ConvertError> {
    let mut dir = ZipDirectory::new(bytes)?;
    let pkg_rels = dir.parse_rels("_rels/.rels", "");
    let doc_path =
        resolve_main_document_path(&dir, &pkg_rels).ok_or(ConvertError::MissingDocumentXml)?;
    let core_props = resolve_core_properties_path(&dir, &pkg_rels)
        .and_then(|p| dir.read_xml_string(&p))
        .map(|(_, xml)| parse_core_properties(&xml))
        .unwrap_or_default();
    let (canonical_doc_path, doc_xml) = dir
        .read_xml_string(&doc_path)
        .ok_or(ConvertError::MissingDocumentXml)?;
    let (doc_rels_path, doc_base_dir) = rels_path_for(&canonical_doc_path);
    let doc_rels = dir.parse_rels(&doc_rels_path, &doc_base_dir);

    let theme = resolve_doc_part(&dir, &doc_rels, &doc_base_dir, "theme", "theme/theme1.xml")
        .and_then(|p| dir.read_xml_string(&p))
        .map(|(_, s)| Theme::parse(&s))
        .unwrap_or_default();
    let mut styles = resolve_doc_part(&dir, &doc_rels, &doc_base_dir, "styles", "styles.xml")
        .and_then(|p| dir.read_xml_string(&p))
        .map(|(_, s)| StyleSheet::parse(&s, &theme))
        .unwrap_or_default();
    let doc_diagnostics = std::mem::take(&mut styles.diagnostics);
    let numbering = resolve_doc_part(&dir, &doc_rels, &doc_base_dir, "numbering", "numbering.xml")
        .and_then(|p| dir.read_xml_string(&p))
        .map(|(_, s)| Numbering::parse(&s))
        .unwrap_or_default();

    // Parse settings part
    let mut compatibility_mode = 15u32;
    let mut even_and_odd_headers = false;
    let mut mirror_margins = false;
    if let Some((_, settings_xml)) =
        resolve_doc_part(&dir, &doc_rels, &doc_base_dir, "settings", "settings.xml")
            .and_then(|p| dir.read_xml_string(&p))
    {
        if let Ok(sdoc) = roxmltree::Document::parse(&settings_xml) {
            for node in sdoc.descendants().filter(|n| n.is_element()) {
                match node.tag_name().name() {
                    "compatSetting" if w_attr(node, "name") == Some("compatibilityMode") => {
                        if let Some(v) = w_attr(node, "val").and_then(|s| s.parse::<u32>().ok()) {
                            compatibility_mode = v;
                        }
                    }
                    "evenAndOddHeaders" => even_and_odd_headers = w_bool(node),
                    "mirrorMargins" => mirror_margins = w_bool(node),
                    _ => {}
                }
            }
        }
    }

    let parsed_doc = roxmltree::Document::parse(&doc_xml)
        .map_err(|e| ConvertError::InvalidXml(e.to_string()))?;

    // Scan document.xml once to discover which headers/footers, images, and note parts are
    // actually referenced so unused blobs (embeddings, vbaProject, customXml, unreferenced
    // media, metafiles, unsupported image formats) are never decompressed into RAM.
    let mut scan = PartScan::default();
    scan_xml_references(&parsed_doc, &mut scan);

    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    load_referenced_images(&mut dir, &doc_rels, &scan.image_rids, &mut files);

    let mut story_xmls: HashMap<String, String> = HashMap::new();
    let mut story_rels: HashMap<String, Rels> = HashMap::new();
    for rid in &scan.story_rids {
        let Some(rel) = doc_rels.get(rid) else { continue };
        if rel.external {
            continue;
        }
        let zip_path = rel.resolve_zip_path();
        if story_xmls.contains_key(&zip_path) {
            continue;
        }
        let Some((canonical_story_path, xml)) = dir.read_xml_string(&zip_path) else {
            continue;
        };
        let (s_rels_path, s_base_dir) = rels_path_for(&canonical_story_path);
        let s_rels = dir.parse_rels(&s_rels_path, &s_base_dir);
        if !s_rels.is_empty()
            || xml.contains("footnoteReference")
            || xml.contains("endnoteReference")
        {
            if let Ok(sdoc) = roxmltree::Document::parse(&xml) {
                let mut story_scan = PartScan::default();
                scan_xml_references(&sdoc, &mut story_scan);
                load_referenced_images(&mut dir, &s_rels, &story_scan.image_rids, &mut files);
                scan.has_footnotes |= story_scan.has_footnotes;
                scan.has_endnotes |= story_scan.has_endnotes;
            }
        }
        story_xmls.insert(zip_path.clone(), xml);
        story_rels.insert(zip_path, s_rels);
    }

    let (footnotes_xml, footnotes_rels) = if scan.has_footnotes {
        if let Some((canonical_fn, xml)) =
            resolve_doc_part(&dir, &doc_rels, &doc_base_dir, "footnotes", "footnotes.xml")
                .and_then(|p| dir.read_xml_string(&p))
        {
            let (fn_rels_path, fn_base_dir) = rels_path_for(&canonical_fn);
            let fn_rels = dir.parse_rels(&fn_rels_path, &fn_base_dir);
            if !fn_rels.is_empty() {
                load_note_part_images(&mut dir, &fn_rels, &xml, &mut files);
            }
            (Some(xml), fn_rels)
        } else {
            (None, HashMap::new())
        }
    } else {
        (None, HashMap::new())
    };

    let (endnotes_xml, endnotes_rels) = if scan.has_endnotes {
        if let Some((canonical_en, xml)) =
            resolve_doc_part(&dir, &doc_rels, &doc_base_dir, "endnotes", "endnotes.xml")
                .and_then(|p| dir.read_xml_string(&p))
        {
            let (en_rels_path, en_base_dir) = rels_path_for(&canonical_en);
            let en_rels = dir.parse_rels(&en_rels_path, &en_base_dir);
            if !en_rels.is_empty() {
                load_note_part_images(&mut dir, &en_rels, &xml, &mut files);
            }
            (Some(xml), en_rels)
        } else {
            (None, HashMap::new())
        }
    } else {
        (None, HashMap::new())
    };

    // Done reading from the ZIP archive; drop `dir` before building the document tree.
    drop(dir);

    let mut ctx = ReaderCtx {
        files,
        theme,
        styles,
        numbering,
        counters: ListCounters::default(),
        assets: BTreeMap::new(),
        asset_map: HashMap::new(),
        footnotes_xml,
        footnotes_rels,
        footnotes_cache: None,
        endnotes_xml,
        endnotes_rels,
        endnotes_cache: None,
        story_xmls,
        story_rels,
        story_cache: HashMap::new(),
        collected_endnotes: Vec::new(),
        doc_diagnostics,
    };

    let (paragraph_defaults, defaults) = ctx.styles.document_defaults(&mut ctx.doc_diagnostics);
    // Paragraphs apply their named (or default) style on top of document run defaults.
    let inherited_run = ctx.styles.doc_default_run.clone();

    let root = parsed_doc.root_element();

    let page_fill = child_w(root, "background").and_then(|bg| {
        ctx.theme.resolve_color(
            w_attr(bg, "color"),
            w_attr(bg, "themeColor"),
            w_attr(bg, "themeTint"),
            w_attr(bg, "themeShade"),
        )
    });

    let body = child_w(root, "body").ok_or(ConvertError::MissingDocumentXml)?;

    let mut sections: Vec<Section> = Vec::new();
    let mut pending_blocks: Vec<Block> = Vec::new();
    let mut pending_bookmarks: Vec<String> = Vec::new();
    let mut body_sect_pr = None;

    let nodes = flow_nodes(body);
    let tocs = TocFields::scan(&nodes);
    for child in nodes {
        match child.tag_name().name() {
            "bookmarkStart" => {
                if let Some(name) = extract_bookmark_name(child) {
                    pending_bookmarks.push(name);
                }
            }
            "p" => {
                if let Some(spr) = ctx.append_flow_paragraph(
                    child,
                    &doc_rels,
                    &inherited_run,
                    &tocs,
                    &mut pending_bookmarks,
                    &mut pending_blocks,
                ) {
                    let blocks = std::mem::take(&mut pending_blocks);
                    let prev = sections.last();
                    let sec = build_section(&mut ctx, blocks, Some(spr), prev, &doc_rels, &inherited_run);
                    sections.push(sec);
                }
            }
            "tbl" => {
                let mut table = parse_table(child, &mut ctx, &doc_rels, &inherited_run);
                attach_pending_bookmarks_to_table(&mut table, &mut pending_bookmarks);
                pending_blocks.push(Block::Table(table));
            }
            "altChunk" => {
                let mut p = Paragraph::default();
                let diag = Diagnostic::new(DiagnosticCode::EmbeddedDocumentOmitted, None);
                p.notes.push(diag.clone());
                p.inlines.push(Inline::Unsupported(diag));
                p.bookmarks.append(&mut pending_bookmarks);
                pending_blocks.push(Block::Paragraph(p));
            }
            "sectPr" => {
                body_sect_pr = Some(child);
            }
            _ => {}
        }
    }

    if !pending_blocks.is_empty() || sections.is_empty() || body_sect_pr.is_some() {
        let prev = sections.last();
        let sec = build_section(&mut ctx, pending_blocks, body_sect_pr, prev, &doc_rels, &inherited_run);
        sections.push(sec);
    }

    Ok(Document {
        title: core_props.title,
        authors: core_props.authors,
        keywords: core_props.keywords,
        sections,
        defaults: western_style(defaults),
        paragraph_defaults,
        assets: ctx.assets,
        compatibility_mode,
        page_fill,
        even_and_odd_headers,
        mirror_margins,
        endnotes: ctx.collected_endnotes,
        diagnostics: ctx.doc_diagnostics,
    })
}

fn build_section(
    ctx: &mut ReaderCtx,
    blocks: Vec<Block>,
    sect_pr: Option<Node<'_, '_>>,
    prev: Option<&Section>,
    doc_rels: &Rels,
    default_run: &TextStyle,
) -> Section {
    let mut notes = Vec::new();
    let (page, refs) = sect_pr
        .map(|s| parse_sect_pr(s, &ctx.theme, &mut notes))
        .unwrap_or_else(|| (PageSetup::default(), SectionRefs::default()));

    let resolve_story = |ctx: &mut ReaderCtx, rid: Option<&str>, inherited: Option<&Vec<Block>>| -> Option<Vec<Block>> {
        if let Some(id) = rid {
            ctx.load_story_blocks(id, doc_rels, default_run)
        } else {
            inherited.cloned()
        }
    };

    let headers = RunningStories {
        default: resolve_story(ctx, refs.header_default.as_deref(), prev.and_then(|p| p.headers.default.as_ref())),
        first: resolve_story(ctx, refs.header_first.as_deref(), prev.and_then(|p| p.headers.first.as_ref())),
        even: resolve_story(ctx, refs.header_even.as_deref(), prev.and_then(|p| p.headers.even.as_ref())),
    };
    let footers = RunningStories {
        default: resolve_story(ctx, refs.footer_default.as_deref(), prev.and_then(|p| p.footers.default.as_ref())),
        first: resolve_story(ctx, refs.footer_first.as_deref(), prev.and_then(|p| p.footers.first.as_ref())),
        even: resolve_story(ctx, refs.footer_even.as_deref(), prev.and_then(|p| p.footers.even.as_ref())),
    };

    Section {
        page,
        blocks,
        headers,
        footers,
        notes,
    }
}
