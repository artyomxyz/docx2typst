//! Map Word's paragraph-style and heading-level TOC selectors to live Typst outlines.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::model::{Block, Document, Inline, NumberFormat, Paragraph, TextStyle, TocSpec};
use super::escape::{fmt_number_format, indent_lines, quote_str, wrap_content};
use super::headings::HeadingStyles;
use super::visit;

/// A figure can participate in a native outline even when its Word paragraph
/// is ordinary prose or an enum item. Its body appears just once in the source.
const TOC_ITEM: &str = r#"#let toc-item(tag, body, level: 0, prefix: []) = {
  show figure: none
  [#figure(kind: "toc-level-" + str(level), supplement: none, numbering: none,
    caption: prefix + body, [])#tag]
  body
}"#;

struct Target {
    tag: String,
    level: Option<u8>,
    native_heading: bool,
}

#[derive(Default)]
pub(super) struct Outlines {
    style_tags: BTreeMap<String, String>,
    normalize_sizes: Vec<TocSpec>,
    // Paragraphs are borrowed from the same immutable Document throughout rendering.
    targets: HashMap<*const Paragraph, Target>,
}

impl Outlines {
    pub fn collect(
        doc: &Document,
        emit_page_setup: bool,
        defaults: &TextStyle,
        headings: Option<&HeadingStyles>,
    ) -> Self {
        let mut specs = Vec::new();
        visit::document_blocks(doc, emit_page_setup, |b| {
            if let Block::Paragraph(p) = b {
                visit::inlines(&p.inlines, &mut |i| {
                    if let Inline::TableOfContents(spec) = i {
                        if !specs.contains(spec) { specs.push(spec.clone()); }
                    }
                });
            }
        });
        let mut result = Self::default();
        if specs.is_empty() { return result; }

        let mut used = BTreeSet::new();
        for (name, _) in specs.iter().flat_map(|spec| &spec.styles) {
            let key = name.to_lowercase();
            result.style_tags.entry(key.clone()).or_insert_with(|| {
                let words: Vec<_> = key.split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|word| !word.is_empty()).collect();
                let base = format!("toc-style-{}", words.join("-"));
                let mut tag = base.clone();
                let mut n = 1;
                while !used.insert(tag.clone()) {
                    n += 1;
                    tag = format!("{base}-{n}");
                }
                tag
            });
        }
        visit::document_flows(doc, false, |b, in_body| {
            let Block::Paragraph(p) = b else { return };
            if !in_body || p.is_toc_title { return; }
            let native_heading = p.heading_level.is_some() && p.list.is_none();
            let style_tag = p.style_name.as_ref().and_then(|name| result.style_tags.get(&name.to_lowercase()));
            let level = p.heading_level;
            let needs_proxy = !native_heading && level.is_some_and(|level| {
                specs.iter().any(|spec| within(spec.levels, level))
            });
            if !native_heading && style_tag.is_none() && !needs_proxy { return; }
            let is_selected = |spec: &TocSpec| {
                level.is_some_and(|level| within(spec.levels, level))
                    || spec.styles.iter().any(|(name, _)| {
                        p.style_name.as_ref().is_some_and(|style| name.to_lowercase() == style.to_lowercase())
                    })
            };
            // Typst copies explicit text sizes inside a heading into the outline.
            // Only scope a size override if a selected entry would inherit one.
            if specs.iter().any(is_selected) {
                let base_size = if native_heading {
                    headings.map_or(p.text_style.size, |h| h.base(p).size)
                } else {
                    defaults.size
                };
                let mut needs_size = false;
                visit::inlines(&p.inlines, &mut |inline| {
                    if let Inline::Text { style, .. } = inline {
                        needs_size |= style.size.is_some_and(|size| {
                            base_size.is_none_or(|s| (s - size).abs() > 0.1)
                                && defaults.size.is_none_or(|s| (s - size).abs() > 0.1)
                        });
                    }
                });
                if needs_size {
                    for spec in specs.iter().filter(|spec| is_selected(spec)) {
                        if !result.normalize_sizes.contains(spec) { result.normalize_sizes.push(spec.clone()); }
                    }
                }
            }
            if style_tag.is_some() || needs_proxy {
                let tag = style_tag.cloned().unwrap_or_else(|| format!("toc-level-{}", level.unwrap_or(0)));
                result.targets.insert(p, Target { tag, level, native_heading });
            }
        });
        result
    }

    pub fn helper(&self) -> Option<&'static str> {
        self.targets.values().any(|t| !t.native_heading).then_some(TOC_ITEM)
    }

    pub fn heading_tag(&self, p: &Paragraph) -> Option<&str> {
        self.targets.get(&(p as *const _)).map(|t| t.tag.as_str())
    }

    pub fn mark_item(&self, p: &Paragraph, body: &str) -> String {
        let Some(target) = self.targets.get(&(p as *const _)) else { return body.to_owned() };
        let mut args = format!("<{}>", target.tag);
        if let Some(level) = target.level {
            args.push_str(&format!(", level: {level}"));
        }
        if let Some(info) = &p.list {
            match info.format {
                NumberFormat::None => {}
                NumberFormat::Bullet => args.push_str(&format!(
                    ", prefix: {}", quote_str(&format!("{} ", info.bullet_char.as_deref().unwrap_or("•")))
                )),
                _ => args.push_str(&format!(", prefix: [#numbering(\"{}.\", {}) ]", fmt_number_format(info.format), info.counter)),
            }
        }
        format!("#toc-item({args}){}", wrap_content(body))
    }

    pub fn render(&self, spec: &TocSpec) -> String {
        let mut selectors = Vec::new();
        let mut adjustments = Vec::new();
        let proxy_levels: BTreeSet<_> = self.targets.values().filter(|t| !t.native_heading)
            .filter_map(|t| t.level).filter(|&level| within(spec.levels, level)).collect();
        if spec.styles.is_empty() && proxy_levels.is_empty() {
            if let Some((1, last)) = spec.levels {
                return self.scope(spec, format!("#outline(title: none, depth: {last})"), &[]);
            }
        }
        if let Some((first, last)) = spec.levels {
            selectors.extend((first..=last).map(|level| format!("heading.where(level: {level})")));
        }
        for (name, level) in &spec.styles {
            let Some(tag) = self.style_tags.get(&name.to_lowercase()) else { continue };
            selectors.push(format!("<{tag}>"));
            if self.targets.values().any(|t| t.tag == *tag
                && (if t.native_heading { t.level.unwrap_or(1).min(9) } else { 1 }) != *level)
            {
                adjustments.push((format!("el.at(\"label\", default: none) == <{tag}>"), *level));
            }
        }
        for level in proxy_levels {
            let kind = format!("toc-level-{level}");
            selectors.push(format!("figure.where(kind: \"{kind}\")"));
            if level != 1 {
                adjustments.push((format!("el.at(\"kind\", default: none) == \"{kind}\""), level));
            }
        }
        let Some((first, rest)) = selectors.split_first() else { return "#outline(title: none)".into() };
        let target = if rest.is_empty() { first.clone() } else {
            format!("selector({first}).or({})", rest.join(", "))
        };
        let outline = if rest.is_empty() || target.len() < 74 {
            format!("#outline(title: none, target: {target})")
        } else {
            let items = indent_lines(&rest.join(",\n"), 4);
            format!("#outline(\n  title: none,\n  target: selector({first}).or(\n{items},\n  ),\n)")
        };
        self.scope(spec, outline, &adjustments)
    }

    fn scope(&self, spec: &TocSpec, outline: String, adjustments: &[(String, u8)]) -> String {
        let size = self.normalize_sizes.contains(spec);
        if !size && adjustments.is_empty() { return outline; }
        let mut rules = Vec::new();
        if size {
            rules.push("#let entry-size = text.size\n#show text: set text(size: entry-size)".to_string());
        }
        if !adjustments.is_empty() {
            let tests: String = adjustments.iter().map(|(test, level)| {
                format!("if {test} {{ {level} }} else ")
            }).collect();
            rules.push(format!("#show outline.entry: it => {{\n  let el = it.element\n  let level = {tests}{{ it.level }}\n  let entry = outline.entry(level, el)\n  link(el.location(), entry.indented(it.prefix(), it.inner()))\n}}"));
        }
        rules.push(outline);
        let context = if size { "#context [" } else { "#[" };
        format!("{context}\n{}\n]", indent_lines(&rules.join("\n"), 2))
    }
}

fn within(range: Option<(u8, u8)>, level: u8) -> bool {
    range.is_some_and(|(first, last)| (first..=last).contains(&level))
}
