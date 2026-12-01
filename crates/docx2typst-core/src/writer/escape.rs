//! Typst syntax escaping, length/color/stroke formatting, and standard paper detection.

use crate::model::{Alignment, Border, BorderSet, BorderStyle, NumberFormat};

/// Format a point measurement cleanly (`72.0` -> `"72pt"`, `11.5` -> `"11.5pt"`).
pub fn fmt_pt(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.abs() < 0.005 {
        return "0pt".to_string();
    }
    let s = format!("{rounded:.2}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}pt")
}

/// Format a page margin in points, snapping values within `0.15pt` of clean `0.5cm`
/// increments (`1cm`..=`5cm`, e.g. `70.85pt`/`70.9pt` -> `2.5cm`) for human readability
/// while keeping exact `pt` values like `72pt` (`1in`) intact.
pub fn fmt_margin_dim(pt: f64) -> String {
    const PT_PER_HALF_CM: f64 = 72.0 / 5.08;
    for half_cms in 2..=10 {
        let target_pt = f64::from(half_cms) * PT_PER_HALF_CM;
        if (pt - target_pt).abs() <= 0.15 {
            return if half_cms % 2 == 0 {
                format!("{}cm", half_cms / 2)
            } else {
                format!("{}.5cm", half_cms / 2)
            };
        }
    }
    fmt_pt(pt)
}

/// Format a Typst string literal (`"..."`) with proper escaping.
pub fn quote_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Escape plain text for safe inclusion inside Typst markup `[...]`.
pub fn escape_typst(s: &str) -> String {
    escape_typst_at(s, true)
}

pub(super) fn escape_typst_at(s: &str, mut line_start: bool) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    let mut leading_digits = false;
    let mut prev_unescaped_hyphen = false;
    for (index, ch) in s.char_indices() {
        let rest = &s[index + ch.len_utf8()..];
        let word_boundary = rest.chars().next().is_none_or(char::is_whitespace);
        let escape = match ch {
            '\\' | '#' | '*' | '_' | '`' | '$' | '<' | '>' | '@' | '[' | ']' | '~' => true,
            '/' => rest.starts_with(['/', '*']) || (line_start && word_boundary),
            '-' => prev_unescaped_hyphen || (line_start && word_boundary),
            '+' => line_start && word_boundary,
            '=' => {
                line_start
                    && rest.trim_start_matches('=').chars().next().is_none_or(char::is_whitespace)
            }
            '.' => leading_digits && word_boundary,
            _ => false,
        };
        if escape {
            out.push('\\');
        }
        if !ch.is_control() || matches!(ch, '\t' | '\n') {
            out.push(ch);
            prev_unescaped_hyphen = ch == '-' && !escape;
            leading_digits = ch.is_ascii_digit() && (line_start || leading_digits);
            line_start = ch == '\n' || (line_start && ch.is_whitespace());
        }
    }
    out
}

/// Detect standard Typst paper name from page width/height in points.
pub fn detect_paper(width: f64, height: f64) -> Option<(&'static str, bool)> {
    let (short, long, flipped) = if width > height {
        (height, width, true)
    } else {
        (width, height, false)
    };
    let papers = [
        ("us-letter", 612.0, 792.0),
        ("a4", 595.28, 841.89),
        ("us-legal", 612.0, 1008.0),
        ("a5", 419.53, 595.28),
        ("a3", 841.89, 1190.55),
    ];
    for (name, pw, ph) in papers {
        if (short - pw).abs() <= 1.5 && (long - ph).abs() <= 1.5 {
            return Some((name, flipped));
        }
    }
    None
}

pub fn fmt_alignment(align: Alignment) -> &'static str {
    match align {
        Alignment::Left | Alignment::Justify => "left",
        Alignment::Center => "center",
        Alignment::Right => "right",
    }
}

pub fn fmt_border(border: &Border) -> String {
    if border.style == BorderStyle::None || border.width <= 0.0 {
        return "none".to_string();
    }
    let paint = match border.color.as_deref() {
        Some(hex) if hex != "000000" => format!("rgb(\"#{hex}\")"),
        _ => "black".to_string(),
    };
    let thick = fmt_pt(border.width);
    match border.style {
        BorderStyle::Solid | BorderStyle::Double => {
            if paint == "black" {
                thick
            } else {
                format!("{thick} + {paint}")
            }
        }
        BorderStyle::Dashed => format!("(paint: {paint}, thickness: {thick}, dash: \"dashed\")"),
        BorderStyle::Dotted => format!("(paint: {paint}, thickness: {thick}, dash: \"dotted\")"),
        BorderStyle::None => "none".to_string(),
    }
}

pub fn fmt_border_set_stroke(set: &BorderSet) -> Option<String> {
    if !set.has_any() {
        return None;
    }
    let sides = [
        ("top", set.top.as_ref()),
        ("bottom", set.bottom.as_ref()),
        ("left", set.left.as_ref()),
        ("right", set.right.as_ref()),
    ];
    let rendered: Vec<(&str, String)> = sides
        .iter()
        .map(|(k, b)| (*k, b.map(fmt_border).unwrap_or_else(|| "none".to_string())))
        .collect();
    if rendered.iter().all(|(_, v)| v == &rendered[0].1) {
        return Some(rendered[0].1.clone());
    }
    let parts: Vec<String> = rendered
        .into_iter()
        .filter(|(_, v)| v != "none")
        .map(|(k, v)| format!("{k}: {v}"))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(format!("({})", parts.join(", ")))
    }
}

/// Format a cell's border set when overriding a table-level hoisted stroke, emitting
/// explicit `none` on unset sides so the table-level stroke does not bleed through.
pub fn fmt_border_set_stroke_explicit_sides(set: &BorderSet) -> String {
    let side = |b: Option<&Border>| b.map(fmt_border).unwrap_or_else(|| "none".to_string());
    let top = side(set.top.as_ref());
    let bottom = side(set.bottom.as_ref());
    let left = side(set.left.as_ref());
    let right = side(set.right.as_ref());
    if top == bottom && left == right {
        if top == left {
            return top;
        }
        return format!("(x: {left}, y: {top})");
    }
    format!("(top: {top}, bottom: {bottom}, left: {left}, right: {right})")
}

pub fn fmt_number_format(fmt: NumberFormat) -> &'static str {
    match fmt {
        NumberFormat::LowerRoman => "i",
        NumberFormat::UpperRoman => "I",
        NumberFormat::LowerLetter => "a",
        NumberFormat::UpperLetter => "A",
        _ => "1",
    }
}

/// Indent every non-empty line in `text` by `spaces` spaces.
pub fn indent_lines(text: &str, spaces: usize) -> String {
    let pad = " ".repeat(spaces);
    text.lines()
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("{pad}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn has_unescaped_comment(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut escaped = false;
    for i in 0..bytes.len() {
        if escaped {
            escaped = false;
            continue;
        }
        if bytes[i] == b'\\' {
            escaped = true;
            continue;
        }
        if bytes[i] == b'/' && matches!(bytes.get(i + 1), Some(b'/' | b'*')) {
            return true;
        }
    }
    false
}

/// Wrap `inner` in Typst content brackets `[...]`, using a multi-line block whenever
/// `inner` contains newlines or unescaped comments, or ends with an unescaped `\`, so neither a
/// trailing `//` comment nor a trailing `\` line break can ever swallow or escape `]`.
pub fn wrap_content(inner: &str) -> String {
    if inner.is_empty() {
        return "[]".to_string();
    }
    let trailing_bs = inner.chars().rev().take_while(|&c| c == '\\').count();
    if inner.contains('\n')
        || has_unescaped_comment(inner)
        || trailing_bs % 2 == 1
    {
        format!("[\n{}\n]", indent_lines(inner, 2))
    } else {
        format!("[{inner}]")
    }
}
