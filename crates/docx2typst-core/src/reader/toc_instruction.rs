//! Parse Word TOC field instructions whose entry selection we can reproduce.

use crate::model::TocSpec;

impl TocSpec {
    pub(super) fn from_instruction(instruction: &str) -> Option<Self> {
        let mut rest = instruction.trim();
        let keyword = take_argument(&mut rest)?;
        if !keyword.eq_ignore_ascii_case("TOC") {
            return None;
        }

        let mut levels = None;
        let mut styles = Vec::new();
        let mut outline_levels = false;
        while !rest.is_empty() {
            rest = rest.strip_prefix('\\')?;
            let switch = rest.chars().next()?.to_ascii_lowercase();
            rest = rest[switch.len_utf8()..].trim_start();
            match switch {
                'o' if levels.is_none() => {
                    levels = Some(if rest.is_empty() || rest.starts_with('\\') {
                        (1, 9)
                    } else {
                        let range = take_argument(&mut rest)?;
                        let (first, last) = range.split_once('-').unwrap_or((range, range));
                        let (first, last) = (level(first)?, level(last)?);
                        if first > last {
                            return None;
                        }
                        (first, last)
                    });
                }
                't' if styles.is_empty() => {
                    let mapping = take_argument(&mut rest)?;
                    // Word uses the locale's list separator for style/level pairs.
                    styles = style_levels(mapping, ',').or_else(|| style_levels(mapping, ';'))?;
                }
                'u' => outline_levels = true,
                'h' | 'z' => {} // Typst links entries; web-layout settings do not affect print.
                '*' if take_argument(&mut rest)?.eq_ignore_ascii_case("MERGEFORMAT") => {}
                _ => return None,
            }
        }
        if levels.is_none() && (styles.is_empty() || outline_levels) {
            levels = Some((1, 9));
        }
        Some(Self { levels, styles })
    }
}

fn take_argument<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let (value, tail) = if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split_once('"')?
    } else {
        let end = rest.find(|ch: char| ch.is_whitespace() || ch == '\\').unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        rest.split_at(end)
    };
    *rest = tail.trim_start();
    Some(value)
}

fn level(value: &str) -> Option<u8> {
    let parsed = value.trim().parse().ok()?;
    (1..=9).contains(&parsed).then_some(parsed)
}

fn style_levels(mapping: &str, separator: char) -> Option<Vec<(String, u8)>> {
    let mut pairs: Vec<(String, u8)> = Vec::new();
    let mut tokens = mapping.split(separator).map(str::trim);
    while let Some(name) = tokens.next() {
        let level = level(tokens.next()?)?;
        if name.is_empty() || pairs.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            return None;
        }
        pairs.push((name.to_owned(), level));
    }
    Some(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_level_ranges_and_localized_style_lists() {
        let spec = TocSpec::from_instruction(r#" TOC \h \o "2-4" \t "Policy title;1;Subsection;3" \z \u \* MERGEFORMAT "#).unwrap();
        assert_eq!(spec.levels, Some((2, 4)));
        assert_eq!(spec.styles, [("Policy title".into(), 1), ("Subsection".into(), 3)]);
        assert_eq!(TocSpec::from_instruction("TOC").unwrap().levels, Some((1, 9)));
    }

    #[test]
    fn declines_unsupported_or_malformed_fields_in_full() {
        for code in [r#"TOC \o "1-3" \b Part1"#, r#"TOC \f X"#, r#"TOC \c "Table""#,
            r#"TOC \o "3-1""#, r#"TOC \o "1-10""#, r#"TOC \t "Chapter,1,Orphan""#,
            r#"TOC \t "Unterminated,1"#, r#"TOC \unknown"#, "PAGEREF bookmark"] {
            assert!(TocSpec::from_instruction(code).is_none(), "{code}");
        }
    }
}
