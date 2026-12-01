//! OOXML XML traversal helpers, unit conversions, theme colors, borders, and symbol mapping.

use roxmltree::Node;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::model::{Border, BorderSet, BorderStyle, ScriptFont};

pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub const WP_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
pub const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
pub const WPS_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
pub const M_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
pub const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
pub const V_NS: &str = "urn:schemas-microsoft-com:vml";

/// Resolved theme scheme colors and major/minor fonts from `word/theme/theme1.xml`.
#[derive(Debug, Clone, Default)]
pub struct Theme {
    pub colors: HashMap<String, String>,
    pub major_latin: Option<String>,
    pub minor_latin: Option<String>,
    pub major_ea: Option<String>,
    pub minor_ea: Option<String>,
    pub major_cs: Option<String>,
    pub minor_cs: Option<String>,
    pub major_scripts: Arc<BTreeMap<String, String>>,
    pub minor_scripts: Arc<BTreeMap<String, String>>,
}

impl Theme {
    pub fn parse(xml: &str) -> Self {
        let mut theme = Self::default();
        let Ok(doc) = roxmltree::Document::parse(xml) else {
            return theme;
        };
        for node in doc.descendants() {
            if !node.is_element() {
                continue;
            }
            match node.tag_name().name() {
                "clrScheme" => {
                    for child in node.children().filter(|n| n.is_element()) {
                        let key = child.tag_name().name().to_string();
                        if let Some(hex) = child.children().find_map(|c| {
                            if c.tag_name().name() == "srgbClr" {
                                c.attribute("val").map(str::to_uppercase)
                            } else if c.tag_name().name() == "sysClr" {
                                c.attribute("lastClr").map(str::to_uppercase)
                            } else {
                                None
                            }
                        }) {
                            theme.colors.insert(key, hex);
                        }
                    }
                }
                "majorFont" | "minorFont" => {
                    let (latin, ea, cs, scripts) = if node.tag_name().name() == "majorFont" {
                        (&mut theme.major_latin, &mut theme.major_ea, &mut theme.major_cs, &mut theme.major_scripts)
                    } else {
                        (&mut theme.minor_latin, &mut theme.minor_ea, &mut theme.minor_cs, &mut theme.minor_scripts)
                    };
                    for child in node.children().filter(|n| n.is_element()) {
                        let Some(face) = child.attribute("typeface").and_then(normalize_font_name) else { continue };
                        match child.tag_name().name() {
                            "latin" => *latin = Some(face),
                            "ea" => *ea = Some(face),
                            "cs" => *cs = Some(face),
                            "font" => {
                                if let Some(script) = child.attribute("script") {
                                    Arc::make_mut(scripts).insert(script.to_owned(), face);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        // Standard OOXML theme color aliases used in wordprocessingml
        for (alias, target) in [
            ("text1", "dk1"),
            ("text2", "dk2"),
            ("background1", "lt1"),
            ("background2", "lt2"),
            ("dark1", "dk1"),
            ("dark2", "dk2"),
            ("light1", "lt1"),
            ("light2", "lt2"),
            ("hyperlink", "hlink"),
            ("followedHyperlink", "folHlink"),
        ] {
            if let Some(val) = theme.colors.get(target).cloned() {
                theme.colors.entry(alias.to_string()).or_insert(val);
            }
        }
        theme
    }

    pub fn resolve_theme_font(&self, theme_attr: &str) -> Option<String> {
        match theme_attr {
            "majorHAnsi" | "majorAscii" => self.major_latin.clone(),
            "minorHAnsi" | "minorAscii" => self.minor_latin.clone(),
            "majorEastAsia" => self.major_ea.clone().or_else(|| self.major_latin.clone()),
            "minorEastAsia" => self.minor_ea.clone().or_else(|| self.minor_latin.clone()),
            "majorBidi" => self.major_cs.clone().or_else(|| self.major_latin.clone()),
            "minorBidi" => self.minor_cs.clone().or_else(|| self.minor_latin.clone()),
            _ => None,
        }
    }

    pub(super) fn script_font(&self, theme_attr: Option<&str>, literal: Option<&str>) -> Option<ScriptFont> {
        let supplemental = match theme_attr {
            Some("majorEastAsia") if self.major_ea.is_none() => Some(&self.major_scripts),
            Some("minorEastAsia") if self.minor_ea.is_none() => Some(&self.minor_scripts),
            Some("majorBidi") if self.major_cs.is_none() => Some(&self.major_scripts),
            Some("minorBidi") if self.minor_cs.is_none() => Some(&self.minor_scripts),
            _ => None,
        }.filter(|fonts| !fonts.is_empty()).cloned();
        let face = theme_attr.and_then(|name| self.resolve_theme_font(name))
            .or_else(|| literal.and_then(normalize_font_name));
        (face.is_some() || supplemental.is_some()).then_some(ScriptFont { face, supplemental })
    }

    pub fn resolve_color(&self, val: Option<&str>, theme_color: Option<&str>, tint: Option<&str>, shade: Option<&str>) -> Option<String> {
        let base = if let Some(v) = val.and_then(clean_hex_color) {
            Some(v)
        } else if let Some(tc) = theme_color {
            self.colors.get(tc).cloned()
        } else {
            None
        }?;
        if let Some(t) = tint.and_then(|s| u8::from_str_radix(s, 16).ok()) {
            return Some(apply_tint(&base, t));
        }
        if let Some(s) = shade.and_then(|s| u8::from_str_radix(s, 16).ok()) {
            return Some(apply_shade(&base, s));
        }
        Some(base)
    }
}

pub fn clean_hex_color(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('#');
    if trimmed.len() == 6 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(trimmed.to_uppercase())
    } else {
        None
    }
}

fn parse_rgb(hex: &str) -> (u8, u8, u8) {
    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(0);
    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(0);
    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(0);
    (r, g, b)
}

fn apply_tint(hex: &str, tint: u8) -> String {
    let (r, g, b) = parse_rgb(hex);
    let f = f64::from(tint) / 255.0;
    let mix = |c: u8| ((f64::from(c) * f) + 255.0 * (1.0 - f)).round().clamp(0.0, 255.0) as u8;
    format!("{:02X}{:02X}{:02X}", mix(r), mix(g), mix(b))
}

fn apply_shade(hex: &str, shade: u8) -> String {
    let (r, g, b) = parse_rgb(hex);
    let f = f64::from(shade) / 255.0;
    let mix = |c: u8| (f64::from(c) * f).round().clamp(0.0, 255.0) as u8;
    format!("{:02X}{:02X}{:02X}", mix(r), mix(g), mix(b))
}

pub fn highlight_color(name: &str) -> Option<&'static str> {
    match name {
        "yellow" => Some("FFFF00"),
        "green" => Some("00FF00"),
        "cyan" => Some("00FFFF"),
        "magenta" => Some("FF00FF"),
        "blue" => Some("0000FF"),
        "red" => Some("FF0000"),
        "darkBlue" => Some("000080"),
        "darkCyan" => Some("008080"),
        "darkGreen" => Some("008000"),
        "darkMagenta" => Some("800080"),
        "darkRed" => Some("800000"),
        "darkYellow" => Some("808000"),
        "darkGray" => Some("808080"),
        "lightGray" => Some("C0C0C0"),
        "black" => Some("000000"),
        "white" => Some("FFFFFF"),
        _ => None,
    }
}

pub fn w_attr<'a>(node: Node<'a, 'a>, local: &str) -> Option<&'a str> {
    node.attribute((W_NS, local)).or_else(|| node.attribute(local))
}

pub fn r_attr<'a>(node: Node<'a, 'a>, local: &str) -> Option<&'a str> {
    node.attribute((R_NS, local)).or_else(|| node.attribute(local))
}

pub fn child_w<'a>(node: Node<'a, 'a>, local: &str) -> Option<Node<'a, 'a>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == local && n.tag_name().namespace() == Some(W_NS))
}

pub fn child_local<'a>(node: Node<'a, 'a>, local: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|n| n.is_element() && n.tag_name().name() == local)
}

/// Word OOXML boolean element: `<w:b/>` is true; `<w:b w:val="0"/>` or `"false"` is false.
pub fn w_bool(node: Node<'_, '_>) -> bool {
    match w_attr(node, "val") {
        None => true,
        Some(v) => !matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "off" | "none"),
    }
}

pub fn twips_to_pt(raw: &str) -> Option<f64> {
    parse_unit_pt(raw, 20.0)
}

pub fn half_pt_to_pt(raw: &str) -> Option<f64> {
    raw.trim().parse::<f64>().ok().map(|v| v / 2.0)
}

pub fn emu_to_pt(raw: &str) -> Option<f64> {
    raw.trim().parse::<f64>().ok().map(|v| v / 12700.0)
}

/// Parse OOXML measurements that may carry an explicit unit suffix (`pt`, `in`, `cm`, `mm`) or bare twips.
pub fn parse_unit_pt(raw: &str, bare_divisor: f64) -> Option<f64> {
    let s = raw.trim();
    if let Some(v) = s.strip_suffix("pt") {
        return v.trim().parse::<f64>().ok();
    }
    if let Some(v) = s.strip_suffix("in") {
        return v.trim().parse::<f64>().ok().map(|x| x * 72.0);
    }
    if let Some(v) = s.strip_suffix("cm") {
        return v.trim().parse::<f64>().ok().map(|x| x * 72.0 / 2.54);
    }
    if let Some(v) = s.strip_suffix("mm") {
        return v.trim().parse::<f64>().ok().map(|x| x * 72.0 / 25.4);
    }
    if let Some(v) = s.strip_suffix("dxa") {
        return v.trim().parse::<f64>().ok().map(|x| x / 20.0);
    }
    s.parse::<f64>().ok().map(|x| x / bare_divisor)
}

pub fn parse_border(node: Node<'_, '_>, theme: &Theme) -> Option<Border> {
    let style_raw = w_attr(node, "val")?;
    let style = match style_raw {
        "none" | "nil" => BorderStyle::None,
        "dotted" | "dotDash" | "dotDotDash" => BorderStyle::Dotted,
        "dashed" | "dashSmallGap" | "dashDotStroked" => BorderStyle::Dashed,
        "double" | "triple" => BorderStyle::Double,
        _ => BorderStyle::Solid,
    };
    if style == BorderStyle::None {
        return Some(Border {
            color: None,
            width: 0.0,
            style: BorderStyle::None,
        });
    }
    // w:sz is in eighths of a point, clamped to a sane display range
    let sz = w_attr(node, "sz")
        .and_then(|s| s.parse::<f64>().ok())
        .map(|v| (v / 8.0).clamp(0.25, 12.0))
        .unwrap_or(0.5);
    let color = theme.resolve_color(
        w_attr(node, "color"),
        w_attr(node, "themeColor"),
        w_attr(node, "themeTint"),
        w_attr(node, "themeShade"),
    );
    Some(Border {
        color,
        width: sz,
        style,
    })
}

pub fn parse_border_set(node: Node<'_, '_>, theme: &Theme) -> BorderSet {
    let mut set = BorderSet::default();
    for child in node.children().filter(|n| n.is_element()) {
        let Some(b) = parse_border(child, theme) else {
            continue;
        };
        match child.tag_name().name() {
            "top" => set.top = Some(b),
            "bottom" => set.bottom = Some(b),
            "left" | "start" => set.left = Some(b),
            "right" | "end" => set.right = Some(b),
            "insideH" => set.inside_h = Some(b),
            "insideV" => set.inside_v = Some(b),
            _ => {}
        }
    }
    set
}

pub fn parse_shading(node: Node<'_, '_>, theme: &Theme) -> (Option<String>, bool) {
    let val = w_attr(node, "val").unwrap_or("clear");
    let patterned = !matches!(val, "clear" | "nil" | "solid");
    let fill = if val == "solid" {
        theme
            .resolve_color(
                w_attr(node, "color"),
                w_attr(node, "themeColor"),
                w_attr(node, "themeTint"),
                w_attr(node, "themeShade"),
            )
            .or_else(|| {
                theme.resolve_color(
                    w_attr(node, "fill"),
                    w_attr(node, "themeFill"),
                    w_attr(node, "themeFillTint"),
                    w_attr(node, "themeFillShade"),
                )
            })
    } else {
        theme.resolve_color(
            w_attr(node, "fill"),
            w_attr(node, "themeFill"),
            w_attr(node, "themeFillTint"),
            w_attr(node, "themeFillShade"),
        )
    };
    (fill, patterned)
}

/// Normalize a dirty OOXML font name (duplicate `;` stacks, Word theme suffixes,
/// PostScript names, and trailing style qualifiers) into a clean family name.
pub fn normalize_font_name(raw: &str) -> Option<String> {
    raw.split(';').find_map(normalize_single_font_name)
}

fn normalize_single_font_name(seg: &str) -> Option<String> {
    let mut name = seg.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string();
    if name.is_empty() {
        return None;
    }

    // Strip Word theme font suffixes (case-insensitive).
    loop {
        let lower = name.to_ascii_lowercase();
        let stripped = [" (body)", " (headings)", " (major)", " (minor)"]
            .into_iter()
            .find(|s| lower.ends_with(s))
            .map(|s| name.len() - s.len());
        if let Some(new_len) = stripped {
            name.truncate(new_len);
            name = name.trim_end().to_string();
        } else {
            break;
        }
    }

    // Strip trailing PostScript / style qualifiers without mangling family names like
    // "Arial Black", "Times New Roman", or "Gill Sans MT" (where " MT" follows a space).
    const STYLE_SUFFIXES: &[&str] = &[
        ",bolditalic",
        ",bold italic",
        ",bold",
        ",italic",
        ",regular",
        ",oblique",
        "ps-bolditalicmt",
        "ps-boldmt",
        "ps-italicmt",
        "ps-regularmt",
        "ps-obliquemt",
        "-bolditalicmt",
        "-boldmt",
        "-italicmt",
        "-regularmt",
        "-obliquemt",
        "-bolditalic",
        "-bold",
        "-italic",
        "-regular",
        "-oblique",
    ];
    loop {
        let lower = name.to_ascii_lowercase();
        if let Some(suffix) = STYLE_SUFFIXES.iter().find(|s| lower.ends_with(*s)) {
            name.truncate(name.len() - suffix.len());
            name = name.trim_end().to_string();
            continue;
        }
        if name.ends_with("PSMT") && name.len() > 4 {
            name.truncate(name.len() - 4);
            name = name.trim_end().to_string();
            continue;
        }
        if name.ends_with("MT") && name.len() > 2 {
            let before = &name[..name.len() - 2];
            if !before.chars().last().is_some_and(char::is_whitespace) {
                name.truncate(name.len() - 2);
                name = name.trim_end().to_string();
                continue;
            }
        }
        break;
    }

    if name.is_empty() {
        return None;
    }

    let mapped = match name.to_ascii_lowercase().as_str() {
        "timesnewroman" | "timesnewromanps" => "Times New Roman",
        "couriernew" | "couriernewps" => "Courier New",
        "arialblack" => "Arial Black",
        "arialnarrow" => "Arial Narrow",
        "palatinolinotype" => "Palatino Linotype",
        "bookantiqua" => "Book Antiqua",
        "trebuchetms" => "Trebuchet MS",
        "comicsansms" => "Comic Sans MS",
        "lucidasansunicode" => "Lucida Sans Unicode",
        "lucidaconsole" => "Lucida Console",
        "tahomaps" => "Tahoma",
        _ => return Some(name),
    };
    Some(mapped.to_string())
}

/// Normalize an OOXML BCP-47 language tag (e.g. `"en-US"`, `"de-DE"`) to a 2-letter Typst ISO-639 code.
pub fn normalize_lang(raw: &str) -> Option<String> {
    let primary = raw.trim().split(['-', '_']).next()?.to_ascii_lowercase();
    if primary.len() == 2 && primary.chars().all(|c| c.is_ascii_alphabetic()) {
        Some(primary)
    } else if primary.len() == 3 && primary.chars().all(|c| c.is_ascii_alphabetic()) {
        Some(primary)
    } else {
        None
    }
}

/// Extract readable linear text from an OMML `<m:oMath>` or `<m:oMathPara>` subtree.
pub fn extract_omml_text(node: Node<'_, '_>) -> String {
    let mut out = String::new();
    collect_omml(node, &mut out);
    out.trim().to_string()
}

fn collect_omml(node: Node<'_, '_>, out: &mut String) {
    if !node.is_element() {
        return;
    }
    match node.tag_name().name() {
        "t" => {
            if let Some(txt) = node.text() {
                out.push_str(txt);
            }
        }
        "f" => {
            // Fraction: num / den
            if let Some(num) = child_local(node, "num") {
                let mut n = String::new();
                collect_omml(num, &mut n);
                let mut d = String::new();
                if let Some(den) = child_local(node, "den") {
                    collect_omml(den, &mut d);
                }
                if !n.is_empty() || !d.is_empty() {
                    out.push('(');
                    out.push_str(n.trim());
                    out.push_str(")/(");
                    out.push_str(d.trim());
                    out.push(')');
                }
            }
        }
        "sSup" => {
            if let Some(e) = child_local(node, "e") {
                collect_omml(e, out);
            }
            if let Some(sup) = child_local(node, "sup") {
                out.push('^');
                collect_omml(sup, out);
            }
        }
        "sSub" => {
            if let Some(e) = child_local(node, "e") {
                collect_omml(e, out);
            }
            if let Some(sub) = child_local(node, "sub") {
                out.push('_');
                collect_omml(sub, out);
            }
        }
        "sSubSup" => {
            if let Some(e) = child_local(node, "e") {
                collect_omml(e, out);
            }
            if let Some(sub) = child_local(node, "sub") {
                out.push('_');
                collect_omml(sub, out);
            }
            if let Some(sup) = child_local(node, "sup") {
                out.push('^');
                collect_omml(sup, out);
            }
        }
        "rad" => {
            out.push('√');
            out.push('(');
            if let Some(e) = child_local(node, "e") {
                collect_omml(e, out);
            }
            out.push(')');
        }
        "fPr" | "rPr" | "pPr" | "radPr" | "dPr" | "naryPr" | "mPr" | "sSupPr" | "sSubPr" => {}
        _ => {
            for child in node.children() {
                collect_omml(child, out);
            }
        }
    }
}

/// Map common Word Symbol/Wingdings private-use glyphs to standard Unicode characters.
pub fn map_symbol_char(font: &str, ch: char) -> Option<char> {
    let f = font.to_ascii_lowercase();
    let code = ch as u32;
    let low = if (0xF000..=0xF0FF).contains(&code) {
        code - 0xF000
    } else {
        code
    };
    if f.contains("wingdings") {
        return match low {
            0x6C | 0x9F | 0xA4 | 0xA8 => Some('●'),
            0x6E | 0xA7 => Some('▪'),
            0x6F | 0x70 | 0x71 => Some('☐'),
            0x75 | 0x76 => Some('❖'),
            0x77 => Some('◆'),
            0xA1 => Some('○'),
            0xD8 | 0xE0 | 0xE8 | 0xF0 => Some('→'),
            0xFC => Some('✓'),
            0xFD => Some('☒'),
            0xFE => Some('☑'),
            _ => None,
        };
    }
    if f == "symbol" || f == "opensymbol" {
        return match low {
            0xB7 => Some('•'),
            0x2D => Some('−'),
            0xA3 => Some('≤'),
            0xB3 => Some('≥'),
            0xB1 => Some('±'),
            0xB4 => Some('×'),
            0xB8 => Some('÷'),
            0xB9 => Some('≠'),
            0xBB => Some('≈'),
            0xB0 => Some('°'),
            0xAE => Some('→'),
            0xAC => Some('←'),
            0x61 => Some('α'),
            0x62 => Some('β'),
            0x67 => Some('γ'),
            0x64 => Some('δ'),
            0x65 => Some('ε'),
            0x6C => Some('λ'),
            0x6D => Some('μ'),
            0x70 => Some('π'),
            0x73 => Some('σ'),
            0x77 => Some('ω'),
            0x44 => Some('Δ'),
            0x53 => Some('Σ'),
            0x57 => Some('Ω'),
            _ => None,
        };
    }
    // Generic private-use bullet fallback
    if (0xF000..=0xF0FF).contains(&code) {
        return match low {
            0xB7 | 0x6C | 0x9F => Some('•'),
            0xA7 | 0x6E => Some('▪'),
            0x2D => Some('–'),
            _ => None,
        };
    }
    None
}
