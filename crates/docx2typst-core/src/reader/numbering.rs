//! OOXML `numbering.xml` parsing and document-order list counter resolution.

use roxmltree::Node;
use std::collections::HashMap;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::model::{ListInfo, NumberFormat};
use crate::reader::xml::{child_w, map_symbol_char, w_attr};

#[derive(Debug, Clone)]
pub struct LevelDef {
    pub format: NumberFormat,
    pub pattern: String,
    pub start: u32,
    pub bullet_char: Option<String>,
    pub restart_after: Option<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct AbstractNum {
    pub levels: HashMap<u8, LevelDef>,
}

#[derive(Debug, Clone)]
pub struct NumInstance {
    pub abstract_id: String,
    pub overrides: HashMap<u8, LevelOverride>,
}

#[derive(Debug, Clone, Default)]
pub struct LevelOverride {
    pub start_override: Option<u32>,
    pub level_def: Option<LevelDef>,
}

#[derive(Debug, Clone, Default)]
pub struct Numbering {
    pub abstracts: HashMap<String, AbstractNum>,
    pub instances: HashMap<String, NumInstance>,
}

impl Numbering {
    pub fn parse(xml: &str) -> Self {
        let mut out = Self::default();
        let Ok(doc) = roxmltree::Document::parse(xml) else {
            return out;
        };
        let root = doc.root_element();
        for node in root.children().filter(|n| n.is_element()) {
            match node.tag_name().name() {
                "abstractNum" => {
                    let Some(aid) = w_attr(node, "abstractNumId").map(str::to_string) else {
                        continue;
                    };
                    let mut abs = AbstractNum::default();
                    for lvl in node.children().filter(|n| n.is_element() && n.tag_name().name() == "lvl") {
                        if let Some((ilvl, def)) = parse_lvl(lvl) {
                            abs.levels.insert(ilvl, def);
                        }
                    }
                    out.abstracts.insert(aid, abs);
                }
                "num" => {
                    let Some(nid) = w_attr(node, "numId").map(str::to_string) else {
                        continue;
                    };
                    let Some(aid) = child_w(node, "abstractNumId")
                        .and_then(|n| w_attr(n, "val"))
                        .map(str::to_string)
                    else {
                        continue;
                    };
                    let mut overrides = HashMap::new();
                    for ov in node.children().filter(|n| n.is_element() && n.tag_name().name() == "lvlOverride") {
                        let Some(ilvl) = w_attr(ov, "ilvl").and_then(|s| s.parse::<u8>().ok()) else {
                            continue;
                        };
                        let start_override = child_w(ov, "startOverride")
                            .and_then(|n| w_attr(n, "val"))
                            .and_then(|s| s.parse::<u32>().ok());
                        let level_def = child_w(ov, "lvl").and_then(|l| parse_lvl(l).map(|(_, d)| d));
                        overrides.insert(
                            ilvl,
                            LevelOverride {
                                start_override,
                                level_def,
                            },
                        );
                    }
                    out.instances.insert(
                        nid,
                        NumInstance {
                            abstract_id: aid,
                            overrides,
                        },
                    );
                }
                _ => {}
            }
        }
        out
    }

    pub fn resolve(
        &self,
        num_id: &str,
        level: u8,
        counters: &mut ListCounters,
        notes: &mut Vec<Diagnostic>,
    ) -> Option<ListInfo> {
        if num_id == "0" {
            return None;
        }
        let Some(inst) = self.instances.get(num_id) else {
            notes.push(Diagnostic::new(
                DiagnosticCode::UnresolvedNumbering,
                Some(format!("numId={num_id}")),
            ));
            return None;
        };
        let ov = inst.overrides.get(&level);
        let base_def = ov
            .and_then(|o| o.level_def.as_ref())
            .or_else(|| self.abstracts.get(&inst.abstract_id)?.levels.get(&level))?;

        let start = ov.and_then(|o| o.start_override).unwrap_or(base_def.start);
        if base_def.format == NumberFormat::Other {
            notes.push(Diagnostic::new(DiagnosticCode::UnsupportedNumberFormat, None));
        }

        let counter = counters.advance(&inst.abstract_id, num_id, level, start);
        // Word uses `numFmt="none"` with empty `lvlText` to attach outline/heading levels without
        // displaying any bullet or number marker; treat it as an ordinary paragraph/heading.
        if base_def.format == NumberFormat::None && base_def.pattern.trim().is_empty() {
            return None;
        }
        Some(ListInfo {
            num_id: num_id.to_string(),
            level,
            format: base_def.format,
            pattern: base_def.pattern.clone(),
            start,
            counter,
            bullet_char: base_def.bullet_char.clone(),
        })
    }
}

fn parse_lvl(node: Node<'_, '_>) -> Option<(u8, LevelDef)> {
    let ilvl = w_attr(node, "ilvl")?.parse::<u8>().ok()?;
    let fmt_raw = child_w(node, "numFmt")
        .and_then(|n| w_attr(n, "val"))
        .unwrap_or("decimal");
    let format = match fmt_raw {
        "bullet" => NumberFormat::Bullet,
        "decimal" | "decimalZero" => NumberFormat::Decimal,
        "lowerRoman" => NumberFormat::LowerRoman,
        "upperRoman" => NumberFormat::UpperRoman,
        "lowerLetter" => NumberFormat::LowerLetter,
        "upperLetter" => NumberFormat::UpperLetter,
        "none" => NumberFormat::None,
        _ => NumberFormat::Other,
    };
    let pattern = child_w(node, "lvlText")
        .and_then(|n| w_attr(n, "val"))
        .unwrap_or("")
        .to_string();
    let start = child_w(node, "start")
        .and_then(|n| w_attr(n, "val"))
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1);
    let restart_after = child_w(node, "lvlRestart")
        .and_then(|n| w_attr(n, "val"))
        .and_then(|s| s.parse::<u8>().ok());
    let font = child_w(node, "rPr")
        .and_then(|n| child_w(n, "rFonts"))
        .and_then(|n| w_attr(n, "ascii").or_else(|| w_attr(n, "hAnsi")))
        .unwrap_or("");

    let bullet_char = if format == NumberFormat::Bullet {
        let ch = pattern.chars().next().unwrap_or('•');
        let mapped = map_symbol_char(font, ch).unwrap_or(if ch.is_control() || (0xF000..=0xF0FF).contains(&(ch as u32)) {
            '•'
        } else {
            ch
        });
        Some(mapped.to_string())
    } else {
        None
    };

    Some((
        ilvl,
        LevelDef {
            format,
            pattern,
            start,
            bullet_char,
            restart_after,
        },
    ))
}

/// Tracks list item counters across a document stream (resets deeper levels on shallower step).
#[derive(Debug, Default)]
pub struct ListCounters {
    values: HashMap<(String, u8), u32>,
}

impl ListCounters {
    pub fn advance(&mut self, abstract_id: &str, num_id: &str, level: u8, start: u32) -> u32 {
        let key_prefix = format!("{abstract_id}:{num_id}");
        // Reset deeper levels whenever a shallower level advances
        self.values.retain(|(k, l), _| k != &key_prefix || *l <= level);
        let entry = self.values.entry((key_prefix, level));
        match entry {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(start);
                start
            }
            std::collections::hash_map::Entry::Occupied(mut o) => {
                *o.get_mut() += 1;
                *o.get()
            }
        }
    }
}
