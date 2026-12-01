//! OOXML `styles.xml` parsing, inheritance cascade resolution, and property merging.

use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{
    Alignment, BorderSet, CellMargins, LineSpacing, ParagraphRole, ParagraphStyle, ScriptTypography,
    TabAlign, TabLeader, TabStop, TextStyle, VerticalScript,
};
pub use crate::reader::xml::normalize_font_name;
use crate::reader::xml::{
    Theme, child_w, half_pt_to_pt, highlight_color, normalize_lang, parse_border_set,
    parse_shading, twips_to_pt, w_attr, w_bool,
};

/// Word distinguishes absent paragraph switches from an explicit `w:val="0"`.
/// Retain their declarations during the cascade, then expose resolved bools in the IR.
#[derive(Debug, Clone, Copy, Default)]
pub struct ParagraphSwitches {
    keep_next: Option<bool>,
    keep_lines: Option<bool>,
    page_break_before: Option<bool>,
    contextual_spacing: Option<bool>,
    rtl: Option<bool>,
}

impl ParagraphSwitches {
    fn apply(self, style: &mut ParagraphStyle) {
        style.keep_next = self.keep_next.unwrap_or(style.keep_next);
        style.keep_lines = self.keep_lines.unwrap_or(style.keep_lines);
        style.page_break_before = self.page_break_before.unwrap_or(style.page_break_before);
        style.contextual_spacing = self.contextual_spacing.unwrap_or(style.contextual_spacing);
        style.rtl = self.rtl.unwrap_or(style.rtl);
    }
}

#[derive(Debug, Clone, Default)]
pub struct StyleDef {
    pub id: String,
    pub name: Option<String>,
    pub kind: String, // "paragraph", "character", "table"
    pub based_on: Option<String>,
    pub is_default: bool,
    pub p_pr: ParagraphStyle,
    pub paragraph_switches: ParagraphSwitches,
    pub r_pr: TextStyle,
    pub outline_level: Option<u8>,
    pub num_id: Option<String>,
    pub ilvl: Option<u8>,
    pub tbl_borders: Option<BorderSet>,
    pub tbl_cell_margins: Option<CellMargins>,
}

#[derive(Debug, Clone, Default)]
pub struct StyleSheet {
    pub doc_default_par: ParagraphStyle,
    pub doc_default_run: TextStyle,
    pub styles: HashMap<String, StyleDef>,
    pub default_paragraph_style: Option<String>,
    pub default_table_style: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
}

impl StyleSheet {
    pub fn parse(xml: &str, theme: &Theme) -> Self {
        let mut sheet = Self::default();
        let Ok(doc) = roxmltree::Document::parse(xml) else {
            return sheet;
        };
        let root = doc.root_element();

        if let Some(defaults) = child_w(root, "docDefaults") {
            if let Some(rpr) = child_w(defaults, "rPrDefault").and_then(|n| child_w(n, "rPr")) {
                sheet.doc_default_run = parse_rpr(rpr, theme, &mut sheet.diagnostics);
            }
            if let Some(ppr) = child_w(defaults, "pPrDefault").and_then(|n| child_w(n, "pPr")) {
                let parsed = parse_ppr(ppr, theme, &mut sheet.diagnostics);
                sheet.doc_default_par = parsed.style;
            }
        }

        for node in root.children().filter(|n| n.is_element() && n.tag_name().name() == "style") {
            let Some(id) = w_attr(node, "styleId").map(str::to_string) else {
                continue;
            };
            let kind = w_attr(node, "type").unwrap_or("paragraph").to_string();
            let is_default = w_attr(node, "default")
                .is_some_and(|v| matches!(v, "1" | "true" | "on"));
            let name = child_w(node, "name").and_then(|n| w_attr(n, "val")).map(str::to_string);
            let based_on = child_w(node, "basedOn")
                .and_then(|n| w_attr(n, "val"))
                .map(str::to_string);

            let mut def = StyleDef {
                id: id.clone(),
                name,
                kind: kind.clone(),
                based_on,
                is_default,
                ..Default::default()
            };

            if let Some(ppr) = child_w(node, "pPr") {
                let parsed = parse_ppr(ppr, theme, &mut sheet.diagnostics);
                def.p_pr = parsed.style;
                def.paragraph_switches = parsed.switches;
                def.outline_level = parsed.outline_level;
                def.num_id = parsed.num_id;
                def.ilvl = parsed.ilvl;
            }
            if let Some(rpr) = child_w(node, "rPr") {
                def.r_pr = parse_rpr(rpr, theme, &mut sheet.diagnostics);
            }
            if let Some(tbl_pr) = child_w(node, "tblPr") {
                if let Some(b) = child_w(tbl_pr, "tblBorders") {
                    def.tbl_borders = Some(parse_border_set(b, theme));
                }
                if let Some(m) = child_w(tbl_pr, "tblCellMar") {
                    def.tbl_cell_margins = Some(parse_cell_margins(m));
                }
            }

            if is_default && kind == "paragraph" && sheet.default_paragraph_style.is_none() {
                sheet.default_paragraph_style = Some(id.clone());
            }
            if is_default && kind == "table" && sheet.default_table_style.is_none() {
                sheet.default_table_style = Some(id.clone());
            }

            sheet.styles.insert(id, def);
        }

        sheet
    }

    /// Resolve the inheritance chain (root-most ancestor first) with cycle protection.
    pub fn chain(&self, style_id: &str, diagnostics: &mut Vec<Diagnostic>) -> Vec<&StyleDef> {
        let mut chain = Vec::new();
        let mut visited = HashSet::new();
        let mut current = Some(style_id);
        while let Some(id) = current {
            if !visited.insert(id) {
                diagnostics.push(Diagnostic::new(
                    DiagnosticCode::CyclicStyleInheritance,
                    Some(format!("styleId={id}")),
                ));
                break;
            }
            if let Some(def) = self.styles.get(id) {
                chain.push(def);
                current = def.based_on.as_deref();
            } else {
                break;
            }
        }
        chain.reverse();
        chain
    }

    pub fn resolve_paragraph_style(
        &self,
        style_id: Option<&str>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> ResolvedParagraphStyle {
        self.resolve_paragraph_style_over(style_id, &self.doc_default_run, diagnostics)
    }

    pub(super) fn resolve_paragraph_style_over(
        &self,
        style_id: Option<&str>,
        inherited_run: &TextStyle,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> ResolvedParagraphStyle {
        let mut out = ResolvedParagraphStyle {
            p_pr: self.doc_default_par.clone(),
            r_pr: inherited_run.clone(),
            ..Default::default()
        };
        let mut role_opt = None;
        let target = style_id.or(self.default_paragraph_style.as_deref());
        if let Some(id) = target {
            for def in self.chain(id, diagnostics) {
                merge_par_style(&mut out.p_pr, &def.p_pr);
                def.paragraph_switches.apply(&mut out.p_pr);
                apply_style_run_properties(&mut out.r_pr, &def.r_pr);
                if def.outline_level.is_some() {
                    out.outline_level = def.outline_level;
                }
                if def.num_id.is_some() {
                    out.num_id = def.num_id.clone();
                }
                if def.ilvl.is_some() {
                    out.ilvl = def.ilvl;
                }
                if def.name.is_some() {
                    out.name = def.name.clone();
                }
                if let Some(role) = infer_paragraph_role(&def.id, def.name.as_deref()) {
                    role_opt = Some(role);
                }
            }
            // Fallback heading detection by standard Word style name/id
            if out.outline_level.is_none() {
                out.outline_level = infer_heading_level(id, out.name.as_deref());
            }
            if role_opt.is_none() {
                role_opt = infer_paragraph_role(id, out.name.as_deref());
            }
        }
        out.role = role_opt.unwrap_or(ParagraphRole::Normal);
        out
    }

    pub fn resolve_character_style(
        &self,
        style_id: &str,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> TextStyle {
        let mut out = TextStyle::default();
        for def in self.chain(style_id, diagnostics) {
            apply_style_run_properties(&mut out, &def.r_pr);
        }
        out
    }

    pub fn resolve_table_style(
        &self,
        style_id: Option<&str>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> (Option<BorderSet>, Option<CellMargins>, TextStyle) {
        let mut borders = None;
        let mut margins = None;
        let mut run = TextStyle::default();
        let target = style_id.or(self.default_table_style.as_deref());
        if let Some(id) = target {
            for def in self.chain(id, diagnostics) {
                if let Some(b) = &def.tbl_borders {
                    borders = Some(merge_borders(borders.as_ref(), b));
                }
                if let Some(m) = def.tbl_cell_margins {
                    margins = Some(m);
                }
                apply_style_run_properties(&mut run, &def.r_pr);
            }
        }
        (borders, margins, run)
    }

    pub fn document_defaults(&self, diagnostics: &mut Vec<Diagnostic>) -> (ParagraphStyle, TextStyle) {
        let resolved = self.resolve_paragraph_style(None, diagnostics);
        (resolved.p_pr, resolved.r_pr)
    }
}

#[derive(Debug, Clone, Default)]
pub struct ResolvedParagraphStyle {
    pub p_pr: ParagraphStyle,
    pub r_pr: TextStyle,
    pub outline_level: Option<u8>,
    pub role: ParagraphRole,
    pub num_id: Option<String>,
    pub ilvl: Option<u8>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedPPr {
    pub style: ParagraphStyle,
    pub switches: ParagraphSwitches,
    pub style_id: Option<String>,
    pub outline_level: Option<u8>,
    pub num_id: Option<String>,
    pub ilvl: Option<u8>,
    pub has_frame_pr: bool,
    pub p_rpr: Option<TextStyle>,
}

impl ParsedPPr {
    pub(super) fn apply_to(&self, base: &mut ParagraphStyle) {
        merge_par_style(base, &self.style);
        self.switches.apply(base);
    }
}

pub fn parse_ppr(node: Node<'_, '_>, theme: &Theme, diagnostics: &mut Vec<Diagnostic>) -> ParsedPPr {
    let mut out = ParsedPPr::default();
    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "pStyle" => {
                out.style_id = w_attr(child, "val").map(str::to_string);
            }
            "jc" => {
                out.style.align = match w_attr(child, "val") {
                    Some("center") => Some(Alignment::Center),
                    Some("right" | "end") => Some(Alignment::Right),
                    Some("both" | "distribute") => Some(Alignment::Justify),
                    Some("left" | "start") => Some(Alignment::Left),
                    _ => None,
                };
            }
            "spacing" => {
                if let Some(b) = w_attr(child, "before").and_then(twips_to_pt) {
                    out.style.before = Some(b);
                } else if w_attr(child, "beforeAutospacing").is_some_and(|v| v == "1" || v == "true") {
                    out.style.before = Some(10.0);
                }
                if let Some(a) = w_attr(child, "after").and_then(twips_to_pt) {
                    out.style.after = Some(a);
                } else if w_attr(child, "afterAutospacing").is_some_and(|v| v == "1" || v == "true") {
                    out.style.after = Some(10.0);
                }
                if let Some(line_raw) = w_attr(child, "line").and_then(|s| s.parse::<f64>().ok()) {
                    let rule = w_attr(child, "lineRule").unwrap_or("auto");
                    out.style.line_spacing = match rule {
                        "exact" => Some(LineSpacing::Exact((line_raw / 2.0).round() as u32)),
                        "atLeast" => Some(LineSpacing::AtLeast((line_raw / 2.0).round() as u32)),
                        _ => Some(LineSpacing::Multiple(line_raw.round().max(1.0) as u32)),
                    };
                }
            }
            "ind" => {
                if let Some(l) = w_attr(child, "left")
                    .or_else(|| w_attr(child, "start"))
                    .and_then(twips_to_pt)
                {
                    out.style.left_indent = Some(l);
                }
                if let Some(r) = w_attr(child, "right")
                    .or_else(|| w_attr(child, "end"))
                    .and_then(twips_to_pt)
                {
                    out.style.right_indent = Some(r);
                }
                if let Some(fl) = w_attr(child, "firstLine").and_then(twips_to_pt) {
                    out.style.first_line_indent = Some(fl);
                    out.style.hanging_indent = Some(0.0);
                } else if let Some(h) = w_attr(child, "hanging").and_then(twips_to_pt) {
                    out.style.hanging_indent = Some(h);
                    out.style.first_line_indent = Some(0.0);
                }
            }
            "keepNext" => out.switches.keep_next = Some(w_bool(child)),
            "keepLines" => out.switches.keep_lines = Some(w_bool(child)),
            "pageBreakBefore" => out.switches.page_break_before = Some(w_bool(child)),
            "contextualSpacing" => out.switches.contextual_spacing = Some(w_bool(child)),
            "bidi" => out.switches.rtl = Some(w_bool(child)),
            "outlineLvl" => {
                if let Some(lvl) = w_attr(child, "val").and_then(|s| s.parse::<u8>().ok()) {
                    if lvl < 9 {
                        out.outline_level = Some(lvl + 1);
                    }
                }
            }
            "numPr" => {
                if let Some(nid) = child_w(child, "numId").and_then(|n| w_attr(n, "val")) {
                    out.num_id = Some(nid.to_string());
                }
                if let Some(lvl) = child_w(child, "ilvl")
                    .and_then(|n| w_attr(n, "val"))
                    .and_then(|s| s.parse::<u8>().ok())
                {
                    out.ilvl = Some(lvl);
                }
            }
            "shd" => {
                let (fill, _) = parse_shading(child, theme);
                if fill.is_some() {
                    out.style.shading = fill;
                }
            }
            "pBdr" => {
                let set = parse_border_set(child, theme);
                if set.has_any() {
                    out.style.borders = Some(set);
                }
                if let Some(between) = child_w(child, "between") {
                    if crate::reader::xml::parse_border(between, theme).is_some_and(|b| {
                        b.style != crate::model::BorderStyle::None && b.width > 0.0
                    }) {
                        diagnostics.push(Diagnostic::new(
                            DiagnosticCode::ParagraphBetweenBorderApproximated,
                            None,
                        ));
                    }
                }
            }
            "tabs" => {
                for tab in child.children().filter(|n| n.is_element() && n.tag_name().name() == "tab") {
                    let Some(pos) = w_attr(tab, "pos").and_then(twips_to_pt) else {
                        continue;
                    };
                    let align = match w_attr(tab, "val") {
                        Some("right" | "end") => TabAlign::Right,
                        Some("center") => TabAlign::Center,
                        Some("decimal") => TabAlign::Decimal,
                        Some("clear") => TabAlign::Clear,
                        Some("bar") => TabAlign::Bar,
                        _ => TabAlign::Left,
                    };
                    let leader = match w_attr(tab, "leader") {
                        Some("dot") => TabLeader::Dot,
                        Some("hyphen") => TabLeader::Hyphen,
                        Some("underscore" | "heavy") => TabLeader::Underscore,
                        _ => TabLeader::None,
                    };
                    out.style.tabs.push(TabStop {
                        position: pos,
                        align,
                        leader,
                    });
                }
            }
            "framePr" => {
                out.has_frame_pr = true;
                diagnostics.push(Diagnostic::new(DiagnosticCode::ParagraphFrameInFlow, None));
            }
            "rPr" => {
                out.p_rpr = Some(parse_rpr(child, theme, diagnostics));
            }
            _ => {}
        }
    }
    out.switches.apply(&mut out.style);
    out
}

pub fn parse_rpr(node: Node<'_, '_>, theme: &Theme, diagnostics: &mut Vec<Diagnostic>) -> TextStyle {
    let mut style = TextStyle::default();
    apply_direct_run_properties(&mut style, node, theme, diagnostics);
    style
}

pub(super) fn apply_direct_run_properties(
    base: &mut TextStyle,
    node: Node<'_, '_>,
    theme: &Theme,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut s = TextStyle::default();
    let mut scripts = ScriptTypography::default();
    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "rFonts" => {
                let font = |slot: &str, theme_slot: &str| {
                    w_attr(child, theme_slot)
                        .and_then(|name| theme.resolve_theme_font(name))
                        .or_else(|| w_attr(child, slot).and_then(normalize_font_name))
                };
                s.font = font("ascii", "asciiTheme");
                scripts.high_ansi_font = font("hAnsi", "hAnsiTheme");
                scripts.east_asian_font = theme.script_font(w_attr(child, "eastAsiaTheme"), w_attr(child, "eastAsia"));
                scripts.complex_font = theme.script_font(w_attr(child, "cstheme"), w_attr(child, "cs"));
                scripts.east_asian_hint = w_attr(child, "hint").map(|hint| hint == "eastAsia");
            }
            "cs" => scripts.complex_script = Some(w_bool(child)),
            "rtl" => scripts.rtl = Some(w_bool(child)),
            "sz" => {
                if let Some(pt) = w_attr(child, "val").and_then(half_pt_to_pt) {
                    if pt > 0.0 {
                        s.size = Some(pt);
                    }
                }
            }
            "b" => s.bold = Some(w_bool(child)),
            "i" => s.italic = Some(w_bool(child)),
            "u" => {
                let val = w_attr(child, "val").unwrap_or("single");
                s.underline = Some(val != "none");
            }
            "strike" | "dstrike" => s.strike = Some(w_bool(child)),
            "smallCaps" => s.small_caps = Some(w_bool(child)),
            "caps" => s.all_caps = Some(w_bool(child)),
            "vanish" => base.vanish = w_bool(child),
            "color" => {
                s.color = theme.resolve_color(
                    w_attr(child, "val"),
                    w_attr(child, "themeColor"),
                    w_attr(child, "themeTint"),
                    w_attr(child, "themeShade"),
                );
            }
            "highlight" => {
                if let Some(name) = w_attr(child, "val") {
                    if let Some(hex) = highlight_color(name) {
                        s.highlight = Some(hex.to_string());
                    }
                }
            }
            "shd" => {
                if s.highlight.is_none() {
                    let (fill, _) = parse_shading(child, theme);
                    if fill.is_some() {
                        s.highlight = fill;
                    }
                }
            }
            "vertAlign" => {
                s.vertical = match w_attr(child, "val") {
                    Some("superscript") => Some(VerticalScript::Superscript),
                    Some("subscript") => Some(VerticalScript::Subscript),
                    _ => None,
                };
            }
            "lang" => {
                let mut language = |slot: &str| {
                    let raw = w_attr(child, slot).filter(|v| !v.is_empty())?;
                    if let Some(primary) = normalize_lang(raw) {
                        // Word's East Asian locale distinguishes Hans and Hant
                        // in theme fonts. Typst receives the primary code later.
                        if slot == "val" { Some(primary) } else { Some(raw.trim().to_ascii_lowercase()) }
                    } else {
                        diagnostics.push(Diagnostic::new(
                            DiagnosticCode::UnsupportedLanguageTagOmitted,
                            Some(raw.to_string()),
                        ));
                        None
                    }
                };
                s.lang = language("val");
                scripts.east_asian_language = language("eastAsia");
                scripts.complex_language = language("bidi");
            }
            _ => {}
        }
    }
    if scripts != ScriptTypography::default() {
        s.scripts = Some(Arc::new(scripts));
    }
    merge_run_attributes(base, &s);
}

pub fn parse_cell_margins(node: Node<'_, '_>) -> CellMargins {
    let mut m = CellMargins::default();
    for child in node.children().filter(|n| n.is_element()) {
        let val = w_attr(child, "w").and_then(twips_to_pt);
        let Some(pt) = val else { continue };
        match child.tag_name().name() {
            "top" => m.top = pt,
            "bottom" => m.bottom = pt,
            "left" | "start" => m.left = pt,
            "right" | "end" => m.right = pt,
            _ => {}
        }
    }
    m
}

pub fn merge_par_style(base: &mut ParagraphStyle, over: &ParagraphStyle) {
    if over.align.is_some() { base.align = over.align; }
    if over.before.is_some() { base.before = over.before; }
    if over.after.is_some() { base.after = over.after; }
    if over.line_spacing.is_some() { base.line_spacing = over.line_spacing; }
    if over.left_indent.is_some() { base.left_indent = over.left_indent; }
    if over.right_indent.is_some() { base.right_indent = over.right_indent; }
    if over.first_line_indent.is_some() { base.first_line_indent = over.first_line_indent; }
    if over.hanging_indent.is_some() { base.hanging_indent = over.hanging_indent; }
    if over.keep_next { base.keep_next = true; }
    if over.keep_lines { base.keep_lines = true; }
    if over.page_break_before { base.page_break_before = true; }
    if over.contextual_spacing { base.contextual_spacing = true; }
    if over.rtl { base.rtl = true; }
    if over.shading.is_some() { base.shading = over.shading.clone(); }
    if over.borders.is_some() { base.borders = over.borders.clone(); }
    if !over.tabs.is_empty() {
        for t in &over.tabs {
            base.tabs.retain(|existing| (existing.position - t.position).abs() > 0.05);
            if t.align != TabAlign::Clear {
                base.tabs.push(t.clone());
            }
        }
    }
}

pub fn merge_text_style(base: &mut TextStyle, over: &TextStyle) {
    merge_run_attributes(base, over);
    base.vanish |= over.vanish;
}

/// In a style definition, w:vanish toggles visibility. In direct formatting its
/// specified value is absolute (ISO/IEC 29500 §17.3.2.41).
pub(super) fn apply_style_run_properties(base: &mut TextStyle, over: &TextStyle) {
    merge_run_attributes(base, over);
    base.vanish ^= over.vanish;
}

pub(super) fn merge_run_attributes(base: &mut TextStyle, over: &TextStyle) {
    if let Some(overrides) = &over.scripts {
        match &mut base.scripts {
            Some(current) => {
                let current = Arc::make_mut(current);
                if overrides.high_ansi_font.is_some() { current.high_ansi_font.clone_from(&overrides.high_ansi_font); }
                if overrides.east_asian_font.is_some() { current.east_asian_font.clone_from(&overrides.east_asian_font); }
                if overrides.complex_font.is_some() { current.complex_font.clone_from(&overrides.complex_font); }
                if overrides.east_asian_language.is_some() { current.east_asian_language.clone_from(&overrides.east_asian_language); }
                if overrides.complex_language.is_some() { current.complex_language.clone_from(&overrides.complex_language); }
                current.complex_script = overrides.complex_script.or(current.complex_script);
                current.rtl = overrides.rtl.or(current.rtl);
                current.east_asian_hint = overrides.east_asian_hint.or(current.east_asian_hint);
            }
            None => base.scripts = Some(Arc::clone(overrides)),
        }
    }
    if over.font.is_some() { base.font = over.font.clone(); }
    if over.size.is_some() { base.size = over.size; }
    if over.bold.is_some() { base.bold = over.bold; }
    if over.italic.is_some() { base.italic = over.italic; }
    if over.underline.is_some() { base.underline = over.underline; }
    if over.strike.is_some() { base.strike = over.strike; }
    if over.small_caps.is_some() { base.small_caps = over.small_caps; }
    if over.all_caps.is_some() { base.all_caps = over.all_caps; }
    if over.color.is_some() { base.color = over.color.clone(); }
    if over.highlight.is_some() { base.highlight = over.highlight.clone(); }
    if over.vertical.is_some() { base.vertical = over.vertical; }
    if over.lang.is_some() { base.lang = over.lang.clone(); }
}

pub fn merge_borders(base: Option<&BorderSet>, over: &BorderSet) -> BorderSet {
    let mut out = base.cloned().unwrap_or_default();
    if over.top.is_some() { out.top = over.top.clone(); }
    if over.bottom.is_some() { out.bottom = over.bottom.clone(); }
    if over.left.is_some() { out.left = over.left.clone(); }
    if over.right.is_some() { out.right = over.right.clone(); }
    if over.inside_h.is_some() { out.inside_h = over.inside_h.clone(); }
    if over.inside_v.is_some() { out.inside_v = over.inside_v.clone(); }
    out
}

fn infer_heading_level(id: &str, name: Option<&str>) -> Option<u8> {
    let check = |s: &str| -> Option<u8> {
        let lower = s.trim().to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("heading") {
            let digits = rest.trim().trim_start_matches([' ', '-', '_']);
            if let Ok(n) = digits.parse::<u8>() {
                if (1..=9).contains(&n) {
                    return Some(n);
                }
            }
        }
        None
    };
    check(id).or_else(|| name.and_then(check))
}

fn infer_paragraph_role(id: &str, name: Option<&str>) -> Option<ParagraphRole> {
    name.and_then(match_paragraph_role)
        .or_else(|| match_paragraph_role(id))
}

fn match_paragraph_role(raw: &str) -> Option<ParagraphRole> {
    let norm: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect();
    match norm.as_str() {
        "title" => Some(ParagraphRole::Title),
        "quote" | "intensequote" | "blocktext" | "blockquote" => Some(ParagraphRole::Quote),
        "code" | "htmlpreformatted" | "preformatted" | "sourcecode" | "verbatim" => {
            Some(ParagraphRole::Code)
        }
        "caption" | "figurecaption" | "tablecaption" | "imagecaption" => {
            Some(ParagraphRole::Caption)
        }
        _ => None,
    }
}
