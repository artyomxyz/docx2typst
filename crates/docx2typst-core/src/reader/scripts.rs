//! Resolve Word's per-script font and language slots after style inheritance.

use unicode_script::{Script, UnicodeScript};

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{Inline, ScriptFont, ScriptTypography, TextStyle};
use crate::reader::xml::map_symbol_char;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Ascii,
    HighAnsi,
    EastAsian(Script),
    Complex(Script),
}

impl Slot {
    /// Classify strong characters by Unicode Script. Neutral characters and
    /// combining marks borrow their surrounding script to keep spans intact.
    fn for_character(ch: char, east_asian_hint: bool) -> Option<Self> {
        if ch.is_ascii_alphanumeric() {
            return Some(Self::Ascii);
        }
        // Fullwidth forms and CJK punctuation frequently have Script=Common.
        let code = ch as u32;
        let script = ch.script();
        if (script == Script::Common && matches!(code, 0x2FF0..=0x303F | 0xFE10..=0xFE1F | 0xFE30..=0xFE6F | 0xFF00..=0xFFEF))
            || matches!(code, 0xFF21..=0xFF3A | 0xFF41..=0xFF5A)
            || (east_asian_hint && matches!(code, 0x2000..=0x27BF | 0xE000..=0xF8FF))
        {
            return Some(Self::EastAsian(Script::Common));
        }
        use Script::*;
        Some(match script {
            Han | Hiragana | Katakana | Bopomofo | Hangul | Yi | Tangut | Nushu
            | Khitan_Small_Script => Self::EastAsian(script),
            Arabic | Hebrew | Syriac | Thaana | Samaritan | Mandaic | Nko | Adlam
            | Hanifi_Rohingya | Yezidi | Devanagari | Bengali | Gurmukhi | Gujarati
            | Oriya | Tamil | Telugu | Kannada | Malayalam | Sinhala | Thai | Lao
            | Tibetan | Myanmar | Khmer | Mongolian | Balinese | Batak | Buginese
            | Javanese | Cham | Kayah_Li | Sundanese | Tai_Tham | Tai_Viet | Tai_Le
            | New_Tai_Lue | Lepcha | Limbu | Syloti_Nagri | Meetei_Mayek | Chakma
            | Grantha | Brahmi | Kaithi | Sharada | Tirhuta | Newa | Kawi => Self::Complex(script),
            Common | Inherited => return None,
            _ => Self::HighAnsi,
        })
    }

    fn typography<'a>(self, style: &'a TextStyle, slots: &'a ScriptTypography) -> (Option<&'a str>, Option<&'a str>) {
        let western_font = style.font.as_deref().or(slots.high_ansi_font.as_deref());
        let western_lang = style.lang.as_deref();
        match self {
            Self::Ascii => (western_font, western_lang),
            Self::HighAnsi => (slots.high_ansi_font.as_deref().or(western_font), western_lang),
            Self::EastAsian(script) | Self::Complex(script) => {
                let (font, tag) = if matches!(self, Self::EastAsian(_)) {
                    (&slots.east_asian_font, &slots.east_asian_language)
                } else {
                    (&slots.complex_font, &slots.complex_language)
                };
                let tag = tag.as_deref().or(western_lang);
                let face = font.as_ref().and_then(|font| theme_face(font, script, tag));
                (face.or(western_font), tag.and_then(|s| s.split(['-', '_']).next()))
            }
        }
    }
}

fn theme_face<'a>(font: &'a ScriptFont, script: Script, tag: Option<&str>) -> Option<&'a str> {
    let supplemental = font.supplemental.as_ref().and_then(|fonts| {
        let script_name = match script {
            Script::Hiragana | Script::Katakana => "Jpan",
            Script::Bopomofo => "Hant",
            Script::Han | Script::Common | Script::Unknown => {
                // Unified Han ideographs require a locale. Explicit complex
                // shaping can likewise apply a locale's face to ASCII digits.
                let mut subtags = tag.unwrap_or("").split(['-', '_']);
                match subtags.next() {
                    Some("zh") if subtags.any(|v| matches!(v, "hant" | "tw" | "hk" | "mo")) => "Hant",
                    Some("zh") => "Hans",
                    Some("ja") => "Jpan",
                    Some("ko") => "Hang",
                    Some("ar" | "fa" | "ur" | "ps") if script == Script::Unknown => "Arab",
                    Some("he" | "yi") if script == Script::Unknown => "Hebr",
                    Some("hi" | "mr" | "ne") if script == Script::Unknown => "Deva",
                    Some("th") if script == Script::Unknown => "Thai",
                    _ => script.short_name(),
                }
            }
            _ => script.short_name(),
        };
        fonts.get(script_name)
    });
    supplemental.map(String::as_str).or(font.face.as_deref())
}

/// The outer Typst style provides the Western baseline. Individual spans carry
/// concrete font/language values, so the writer needs no OOXML-specific logic.
pub(super) fn western_style(mut style: TextStyle) -> TextStyle {
    if let Some(slots) = style.scripts.take() {
        if style.font.is_none() {
            style.font.clone_from(&slots.high_ansi_font);
        }
    }
    style
}

pub(super) fn push_run_text(text: &str, style: &TextStyle, notes: &mut Vec<Diagnostic>, out: &mut Vec<Inline>) {
    if text.is_empty() {
        return;
    }
    let Some(slots) = &style.scripts else {
        push_span(text, style.clone(), notes, out);
        return;
    };

    let forced = slots.complex_script == Some(true) || slots.rtl == Some(true);
    if text.is_ascii() {
        let slot = if forced { Slot::Complex(Script::Unknown) } else { Slot::Ascii };
        push_span(text, span_style(style, slot.typography(style, slots)), notes, out);
        return;
    }
    let classify = |ch| {
        let slot = Slot::for_character(ch, slots.east_asian_hint == Some(true));
        if forced { slot.filter(|s| matches!(s, Slot::Complex(_))) } else { slot }
    };
    let fallback = if forced { Slot::Complex(Script::Unknown) } else { Slot::HighAnsi };
    let mut slot = text.chars().filter_map(classify)
        .find(|slot| *slot != Slot::EastAsian(Script::Common)).unwrap_or(fallback);
    let mut typography = slot.typography(style, slots);
    let mut start = 0;
    for (offset, ch) in text.char_indices() {
        let Some(next_slot) = classify(ch) else { continue };
        if next_slot == Slot::EastAsian(Script::Common) && matches!(slot, Slot::EastAsian(_)) { continue; }
        if next_slot == slot { continue; }
        slot = next_slot;
        let next = slot.typography(style, slots);
        if next != typography {
            if offset > start {
                push_span(&text[start..offset], span_style(style, typography), notes, out);
            }
            start = offset;
            typography = next;
        }
    }
    push_span(&text[start..], span_style(style, typography), notes, out);
}

fn span_style(base: &TextStyle, (font, lang): (Option<&str>, Option<&str>)) -> TextStyle {
    TextStyle {
        font: font.map(str::to_owned),
        lang: lang.map(str::to_owned),
        scripts: None,
        ..base.clone()
    }
}

fn push_span(text: &str, style: TextStyle, notes: &mut Vec<Diagnostic>, out: &mut Vec<Inline>) {
    let font = style.font.as_deref().unwrap_or_default();
    let symbol_font = matches!(font.to_ascii_lowercase().as_str(), "symbol" | "wingdings" | "wingdings 2" | "wingdings 3");
    let mut mapped = String::with_capacity(text.len());
    let mut used_symbol = false;
    for ch in text.chars() {
        let private = ('\u{F000}'..='\u{F0FF}').contains(&ch);
        if symbol_font || private {
            if let Some(replacement) = map_symbol_char(font, ch) {
                mapped.push(replacement);
                used_symbol = true;
                continue;
            } else if private {
                continue;
            }
        }
        mapped.push(ch);
    }
    if used_symbol {
        notes.push(Diagnostic::new(DiagnosticCode::SymbolFontCharacterApproximated, style.font.clone()));
    }
    if !mapped.is_empty() {
        out.push(Inline::Text { text: mapped, style });
    }
}

/// Replace stray `\u{00A0}` between ordinary word characters (letter-NBSP-letter where
/// neither side is a 1-letter initial with `.`) with normal ASCII `' '`, across both
/// single runs and adjacent inline text boundaries.
pub(super) fn clean_prose_nbsp(inlines: &mut [Inline]) {
    if !contains_nbsp(inlines) {
        return;
    }
    let mut segments: Vec<Vec<&mut String>> = Vec::new();
    let mut current: Vec<&mut String> = Vec::new();
    collect_text_segments(inlines, &mut current, &mut segments);
    if !current.is_empty() {
        segments.push(current);
    }
    for seg in segments {
        if !seg.iter().any(|s| s.contains('\u{00A0}')) {
            continue;
        }
        let chars: Vec<char> = seg.iter().flat_map(|s| s.chars()).collect();
        let mut offset = 0usize;
        for s in seg {
            let len = s.chars().count();
            if s.contains('\u{00A0}') {
                let mut out = String::with_capacity(s.len());
                for (local_idx, ch) in s.chars().enumerate() {
                    let global_idx = offset + local_idx;
                    if ch == '\u{00A0}' && should_replace_nbsp(&chars, global_idx) {
                        out.push(' ');
                    } else {
                        out.push(ch);
                    }
                }
                *s = out;
            }
            offset += len;
        }
    }
}

fn contains_nbsp(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inl| match inl {
        Inline::Text { text, .. } => text.contains('\u{00A0}'),
        Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
            contains_nbsp(children)
        }
        _ => false,
    })
}

fn collect_text_segments<'a>(
    inlines: &'a mut [Inline],
    current: &mut Vec<&'a mut String>,
    segments: &mut Vec<Vec<&'a mut String>>,
) {
    for inl in inlines {
        match inl {
            Inline::Text { text, .. } => current.push(text),
            Inline::Link { children, .. } | Inline::InternalLink { children, .. } => {
                collect_text_segments(children, current, segments);
            }
            _ => {
                if !current.is_empty() {
                    segments.push(std::mem::take(current));
                }
            }
        }
    }
}

fn should_replace_nbsp(chars: &[char], idx: usize) -> bool {
    let Some(&prev) = idx.checked_sub(1).and_then(|i| chars.get(i)) else {
        return false;
    };
    let Some(&next) = chars.get(idx + 1) else {
        return false;
    };
    if !prev.is_alphabetic() || !next.is_alphabetic() {
        return false;
    }
    // Keep intentional ties before a 1-letter initial with period (e.g. "John\u{00A0}F.\u{00A0}Kennedy").
    if chars.get(idx + 2) == Some(&'.') {
        return false;
    }
    true
}
