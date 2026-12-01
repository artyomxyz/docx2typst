//! OMML (`m:oMath` / `m:oMathPara`) to idiomatic, compile-safe Typst math translator.

use roxmltree::Node;

use crate::reader::xml::{M_NS, child_local, w_bool};

/// Known Typst math operators/functions that can be emitted directly as bare identifiers.
const TYPST_MATH_OPS: &[&str] = &[
    "arccos", "arcsin", "arctan", "arg", "cos", "cosh", "cot", "coth", "csc", "deg", "det",
    "dim", "exp", "gcd", "hom", "inf", "ker", "lg", "lim", "liminf", "limsup", "ln", "log",
    "max", "min", "mod", "Pr", "sec", "sin", "sinh", "sup", "tan", "tanh",
];

/// Convert an `<m:oMath>` or `<m:oMathPara>` node to a Typst math body (without outer `$...$`).
///
/// Returns `None` if the expression is empty or contains an unsupported OMML construct so the
/// caller can fall back to linear text safely.
pub fn omml_to_typst_math(node: Node<'_, '_>) -> Option<String> {
    omml_to_typst_math_expr(node).map(|(body, _)| body)
}

/// Convert an `<m:oMath>` or `<m:oMathPara>` node to `(typst_math_body, is_display)`.
pub fn omml_to_typst_math_expr(node: Node<'_, '_>) -> Option<(String, bool)> {
    match node.tag_name().name() {
        "oMathPara" => {
            let mut eqs = Vec::new();
            for child in node.children().filter(|n| n.is_element()) {
                match child.tag_name().name() {
                    "oMathParaPr" | "bookmarkStart" | "bookmarkEnd" | "proofErr" => {}
                    "oMath" => {
                        let rendered = render_sequence(child, false, false)?;
                        if !rendered.is_empty() {
                            eqs.push(rendered);
                        }
                    }
                    _ => return None,
                }
            }
            if eqs.is_empty() {
                None
            } else {
                Some((eqs.join(" \\ "), true))
            }
        }
        "oMath" => {
            let rendered = render_sequence(node, false, false)?;
            if rendered.is_empty() {
                None
            } else {
                Some((rendered, false))
            }
        }
        _ => None,
    }
}

fn omml_attr<'a>(node: Node<'a, 'a>, local: &str) -> Option<&'a str> {
    node.attribute((M_NS, local)).or_else(|| node.attribute(local))
}

fn is_prop_or_metadata(name: &str) -> bool {
    name.ends_with("Pr")
        || matches!(
            name,
            "bookmarkStart" | "bookmarkEnd" | "proofErr" | "commentRangeStart"
                | "commentRangeEnd" | "commentReference" | "del" | "moveFrom"
        )
}

fn render_sequence(container: Node<'_, '_>, func_name_mode: bool, in_call: bool) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let escape_unbalanced_parens = in_call && !check_container_paren_balance(container);
    let escape_brackets = in_call;

    for child in container.children().filter(|n| n.is_element()) {
        let name = child.tag_name().name();
        if is_prop_or_metadata(name) {
            continue;
        }
        let piece = match name {
            "r" => render_run(child, func_name_mode, !escape_unbalanced_parens, escape_brackets)?,
            "ins" | "smartTag" | "customXml" | "moveTo" => {
                render_sequence(child, func_name_mode, in_call)?
            }
            _ => render_math_element(child, in_call)?,
        };
        if !piece.is_empty() {
            push_math_piece(&mut parts, &piece);
        }
    }
    Some(parts.concat().trim().to_string())
}

fn check_container_paren_balance(container: Node<'_, '_>) -> bool {
    let mut depth = 0i32;
    for child in container.children().filter(|n| n.is_element()) {
        let name = child.tag_name().name();
        if name == "r" {
            for t in child.children().filter(|n| n.is_element() && n.tag_name().name() == "t") {
                if let Some(txt) = t.text() {
                    for ch in txt.chars() {
                        if ch == '(' {
                            depth += 1;
                        } else if ch == ')' {
                            depth -= 1;
                            if depth < 0 {
                                return false;
                            }
                        }
                    }
                }
            }
        }
    }
    depth == 0
}

fn render_math_element(node: Node<'_, '_>, in_call: bool) -> Option<String> {
    match node.tag_name().name() {
        "oMath" => render_sequence(node, false, in_call),
        "f" => render_fraction(node),
        "sSub" => render_sub(node),
        "sSup" => render_sup(node),
        "sSubSup" => render_sub_sup(node),
        "sPre" => render_pre_script(node),
        "rad" => render_radical(node),
        "nary" => render_nary(node),
        "d" => render_delimiter(node),
        "m" => render_matrix(node),
        "eqArr" => render_eq_arr(node),
        "acc" => render_accent(node),
        "bar" => render_bar(node),
        "func" => render_func(node, in_call),
        "limLow" => render_lim(node, false),
        "limUpp" => render_lim(node, true),
        "box" => render_optional_child(node, "e", false, in_call),
        "groupChr" => render_group_chr(node),
        "r" => render_run(node, false, !in_call, in_call),
        _ => None,
    }
}

fn render_optional_child(
    node: Node<'_, '_>,
    tag: &str,
    func_name_mode: bool,
    in_call: bool,
) -> Option<String> {
    match child_local(node, tag) {
        Some(child) => render_sequence(child, func_name_mode, in_call),
        None => Some(String::new()),
    }
}

fn render_child_e(node: Node<'_, '_>, in_call: bool) -> Option<String> {
    render_optional_child(node, "e", false, in_call)
}

fn render_fraction(node: Node<'_, '_>) -> Option<String> {
    let f_type = child_local(node, "fPr")
        .and_then(|pr| child_local(pr, "type"))
        .and_then(|t| omml_attr(t, "val"));
    let in_call = !matches!(f_type, Some("lin"));
    let num = render_optional_child(node, "num", false, true)?;
    let den = render_optional_child(node, "den", false, true)?;
    let n = non_empty_arg(&num);
    let d = non_empty_arg(&den);
    let _ = in_call;
    match f_type {
        Some("noBar") => Some(format!("mat(delim: #none, {n}; {d})")),
        Some("lin") => Some(format!("({n}) \\/ ({d})")),
        _ => Some(format!("frac({n}, {d})")),
    }
}

fn render_sub(node: Node<'_, '_>) -> Option<String> {
    let base = render_child_e(node, true)?;
    let sub = render_optional_child(node, "sub", false, true)?;
    if sub.is_empty() {
        return Some(base);
    }
    let b = wrap_script_base(&base);
    let s = wrap_script_arg(&sub);
    Some(format!("{b}_{s}"))
}

fn render_sup(node: Node<'_, '_>) -> Option<String> {
    let base = render_child_e(node, true)?;
    let sup = render_optional_child(node, "sup", false, true)?;
    if sup.is_empty() {
        return Some(base);
    }
    let b = wrap_script_base(&base);
    let s = wrap_script_arg(&sup);
    Some(format!("{b}^{s}"))
}

fn render_sub_sup(node: Node<'_, '_>) -> Option<String> {
    let base = render_child_e(node, true)?;
    let sub = render_optional_child(node, "sub", false, true)?;
    let sup = render_optional_child(node, "sup", false, true)?;
    if sub.is_empty() && sup.is_empty() {
        return Some(base);
    }
    let mut out = wrap_script_base(&base);
    if !sub.is_empty() {
        out.push('_');
        out.push_str(&wrap_script_arg(&sub));
    }
    if !sup.is_empty() {
        out.push('^');
        out.push_str(&wrap_script_arg(&sup));
    }
    Some(out)
}

fn render_pre_script(node: Node<'_, '_>) -> Option<String> {
    let base = render_child_e(node, true)?;
    let sub = render_optional_child(node, "sub", false, true)?;
    let sup = render_optional_child(node, "sup", false, true)?;
    if sub.is_empty() && sup.is_empty() {
        return Some(base);
    }
    let b = non_empty_arg(&base);
    let mut args = vec![b];
    if !sup.is_empty() {
        args.push(format!("tl: {}", wrap_script_arg(&sup)));
    }
    if !sub.is_empty() {
        args.push(format!("bl: {}", wrap_script_arg(&sub)));
    }
    Some(format!("attach({})", args.join(", ")))
}

fn render_radical(node: Node<'_, '_>) -> Option<String> {
    let deg_hidden = child_local(node, "radPr")
        .and_then(|pr| child_local(pr, "degHide"))
        .and_then(|h| omml_attr(h, "val"))
        .is_some_and(|v| v == "1" || v == "true" || v == "on");
    let deg = if deg_hidden {
        String::new()
    } else {
        render_optional_child(node, "deg", false, true)?
    };
    let e = render_child_e(node, true)?;
    let body = non_empty_arg(&e);
    if deg.is_empty() {
        Some(format!("sqrt({body})"))
    } else {
        Some(format!("root({deg}, {body})"))
    }
}

fn render_nary(node: Node<'_, '_>) -> Option<String> {
    let pr = child_local(node, "naryPr");
    let chr = pr
        .and_then(|p| child_local(p, "chr"))
        .and_then(|c| omml_attr(c, "val"))
        .unwrap_or("∫");
    let op = match chr {
        "∑" => "sum",
        "∏" => "product",
        "∐" => "coprod",
        "∫" => "integral",
        "∬" => "integral.double",
        "∭" => "integral.triple",
        "∮" => "integral.cont",
        "⋃" => "union.big",
        "⋂" => "sect.big",
        "⋁" => "or.big",
        "⋀" => "and.big",
        _ => return None,
    };
    let sub_hide = pr
        .and_then(|p| child_local(p, "subHide"))
        .is_some_and(|h| omml_attr(h, "val").is_none_or(|v| v != "0" && v != "false"));
    let sup_hide = pr
        .and_then(|p| child_local(p, "supHide"))
        .is_some_and(|h| omml_attr(h, "val").is_none_or(|v| v != "0" && v != "false"));
    let lim_loc = pr
        .and_then(|p| child_local(p, "limLoc"))
        .and_then(|l| omml_attr(l, "val"));

    let sub = if sub_hide {
        String::new()
    } else {
        render_optional_child(node, "sub", false, true)?
    };
    let sup = if sup_hide {
        String::new()
    } else {
        render_optional_child(node, "sup", false, true)?
    };
    let e = render_child_e(node, false)?;

    let mut out = if lim_loc == Some("undOvr") && chr.starts_with(['∫', '∬', '∭', '∮']) && (!sub.is_empty() || !sup.is_empty()) {
        format!("limits({op})")
    } else if lim_loc == Some("subSup") && !chr.starts_with(['∫', '∬', '∭', '∮']) && (!sub.is_empty() || !sup.is_empty()) {
        format!("scripts({op})")
    } else {
        op.to_string()
    };
    if !sub.is_empty() {
        out.push('_');
        out.push_str(&wrap_script_arg(&sub));
    }
    if !sup.is_empty() {
        out.push('^');
        out.push_str(&wrap_script_arg(&sup));
    }
    if !e.is_empty() {
        out.push(' ');
        out.push_str(&e);
    }
    Some(out)
}

fn render_delimiter(node: Node<'_, '_>) -> Option<String> {
    let pr = child_local(node, "dPr");
    let beg = pr
        .and_then(|p| child_local(p, "begChr"))
        .and_then(|c| omml_attr(c, "val"))
        .unwrap_or("(");
    let end = pr
        .and_then(|p| child_local(p, "endChr"))
        .and_then(|c| omml_attr(c, "val"))
        .unwrap_or(")");
    let sep = pr
        .and_then(|p| child_local(p, "sepChr"))
        .and_then(|c| omml_attr(c, "val"))
        .unwrap_or("|");

    let e_nodes: Vec<Node<'_, '_>> = node
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "e")
        .collect();

    // Piecewise / system of equations: `{` with empty closing delimiter wrapping an eqArr
    if beg == "{" && end.is_empty() && e_nodes.len() == 1 {
        let eq_arr = e_nodes[0]
            .children()
            .filter(|n| n.is_element() && !is_prop_or_metadata(n.tag_name().name()))
            .collect::<Vec<_>>();
        if eq_arr.len() == 1 && eq_arr[0].tag_name().name() == "eqArr" {
            let rows = collect_eq_arr_rows(eq_arr[0], true)?;
            return Some(format!("cases({})", rows.join(", ")));
        }
    }

    let mut rendered_elems = Vec::with_capacity(e_nodes.len());
    for en in e_nodes {
        rendered_elems.push(render_sequence(en, false, true)?);
    }
    let sep_tok = format_delim_sep(sep);
    let inner = rendered_elems.join(&sep_tok);

    if beg == "(" && end == ")" {
        return Some(format!("({inner})"));
    }
    if beg == "[" && end == "]" {
        return Some(format!("[{inner}]"));
    }
    if beg == "|" && end == "|" {
        return Some(format!("lr(bar.v {inner} bar.v)"));
    }
    if beg == "‖" && end == "‖" {
        return Some(format!("lr(bar.v.double {inner} bar.v.double)"));
    }

    let left = map_lr_delim(beg)?;
    let right = map_lr_delim(end)?;
    if left.is_empty() && right.is_empty() {
        return Some(inner);
    }
    let mut lr_inner = String::new();
    if !left.is_empty() {
        lr_inner.push_str(left);
        lr_inner.push(' ');
    }
    lr_inner.push_str(&inner);
    if !right.is_empty() {
        lr_inner.push(' ');
        lr_inner.push_str(right);
    }
    Some(format!("lr({lr_inner})"))
}

fn map_lr_delim(d: &str) -> Option<&'static str> {
    match d {
        "" => Some(""),
        "(" => Some("("),
        ")" => Some(")"),
        "[" => Some("["),
        "]" => Some("]"),
        "{" => Some("\\{"),
        "}" => Some("\\}"),
        "|" => Some("bar.v"),
        "‖" => Some("bar.v.double"),
        "⟨" | "〈" => Some("chevron.l"),
        "⟩" | "〉" => Some("chevron.r"),
        "⌊" => Some("floor.l"),
        "⌋" => Some("floor.r"),
        "⌈" => Some("ceil.l"),
        "⌉" => Some("ceil.r"),
        _ => None,
    }
}

fn format_delim_sep(sep: &str) -> String {
    match sep {
        "" => " ".to_string(),
        "|" => " | ".to_string(),
        "," => " \\, ".to_string(),
        ";" => " \\; ".to_string(),
        _ => format!(" {} ", escape_math_literal(sep, false)),
    }
}

fn render_matrix(node: Node<'_, '_>) -> Option<String> {
    let mut rows = Vec::new();
    for mr in node.children().filter(|n| n.is_element() && n.tag_name().name() == "mr") {
        let mut cells = Vec::new();
        for cell in mr.children().filter(|n| n.is_element() && n.tag_name().name() == "e") {
            let rendered = render_sequence(cell, false, true)?;
            cells.push(non_empty_arg(&rendered));
        }
        if !cells.is_empty() {
            rows.push(cells.join(", "));
        }
    }
    if rows.is_empty() {
        None
    } else {
        Some(format!("mat({})", rows.join("; ")))
    }
}

fn collect_eq_arr_rows(node: Node<'_, '_>, in_call: bool) -> Option<Vec<String>> {
    let mut rows = Vec::new();
    for child in node.children().filter(|n| n.is_element()) {
        let name = child.tag_name().name();
        if is_prop_or_metadata(name) {
            continue;
        }
        if name != "e" {
            return None;
        }
        let r = render_sequence(child, false, in_call)?;
        rows.push(non_empty_arg(&r));
    }
    Some(rows)
}

fn render_eq_arr(node: Node<'_, '_>) -> Option<String> {
    let rows = collect_eq_arr_rows(node, false)?;
    if rows.is_empty() {
        None
    } else {
        Some(rows.join(" \\ "))
    }
}

fn render_accent(node: Node<'_, '_>) -> Option<String> {
    let chr = child_local(node, "accPr")
        .and_then(|p| child_local(p, "chr"))
        .and_then(|c| omml_attr(c, "val"))
        .unwrap_or("\u{0302}");
    let func = match chr {
        "\u{0302}" | "^" | "ˆ" => "hat",
        "\u{0303}" | "~" | "˜" => "tilde",
        "\u{0304}" | "\u{0305}" | "¯" | "ˉ" => "bar",
        "\u{20D7}" | "→" => "vec",
        "\u{0307}" | "\u{02D9}" | "." => "dot",
        "\u{0308}" | "¨" => "dot.double",
        "\u{030C}" | "ˇ" => "caron",
        "\u{0306}" | "˘" => "breve",
        "\u{0301}" | "´" => "acute",
        "\u{0300}" | "`" => "grave",
        "\u{20D6}" | "←" => "arrow.l",
        "\u{20E1}" | "↔" => "arrow.l.r",
        _ => return None,
    };
    let e = render_child_e(node, true)?;
    Some(format!("{func}({})", non_empty_arg(&e)))
}

fn render_bar(node: Node<'_, '_>) -> Option<String> {
    let pos = child_local(node, "barPr")
        .and_then(|p| child_local(p, "pos"))
        .and_then(|p| omml_attr(p, "val"))
        .unwrap_or("top");
    let e = render_child_e(node, true)?;
    let arg = non_empty_arg(&e);
    if pos == "bot" {
        Some(format!("underline({arg})"))
    } else {
        Some(format!("overline({arg})"))
    }
}

fn render_func(node: Node<'_, '_>, in_call: bool) -> Option<String> {
    let fname = render_optional_child(node, "fName", true, true)?;
    let e = render_child_e(node, in_call)?;
    if fname.is_empty() {
        return Some(e);
    }
    if e.is_empty() {
        return Some(fname);
    }
    Some(format!("{fname} {e}"))
}

fn render_lim(node: Node<'_, '_>, is_upper: bool) -> Option<String> {
    let base = render_child_e(node, true)?;
    let lim = render_optional_child(node, "lim", false, true)?;
    if lim.is_empty() {
        return Some(base);
    }
    let op = if base.is_empty() {
        "\"\"".to_string()
    } else if TYPST_MATH_OPS.contains(&base.as_str()) {
        format!("limits({base})")
    } else {
        format!("limits({})", wrap_script_base(&base))
    };
    let script_op = if is_upper { '^' } else { '_' };
    Some(format!("{op}{script_op}{}", wrap_script_arg(&lim)))
}

fn render_group_chr(node: Node<'_, '_>) -> Option<String> {
    let pr = child_local(node, "groupChrPr");
    let chr = pr
        .and_then(|p| child_local(p, "chr"))
        .and_then(|c| omml_attr(c, "val"))
        .unwrap_or("⏟");
    let pos = pr
        .and_then(|p| child_local(p, "pos"))
        .and_then(|p| omml_attr(p, "val"))
        .unwrap_or("bot");
    let func = match (chr, pos) {
        ("⏟" | "{" | "}", "bot") | ("⏟", _) => "underbrace",
        ("⏞" | "{" | "}", "top") | ("⏞", _) => "overbrace",
        ("⎵" | "[" | "]", "bot") | ("⎵", _) => "underbracket",
        ("⎴" | "[" | "]", "top") | ("⎴", _) => "overbracket",
        _ => return None,
    };
    let e = render_child_e(node, true)?;
    Some(format!("{func}({})", non_empty_arg(&e)))
}

fn render_run(
    node: Node<'_, '_>,
    func_name_mode: bool,
    parens_balanced: bool,
    escape_brackets: bool,
) -> Option<String> {
    let m_rpr = child_local(node, "rPr");
    let sty = m_rpr
        .and_then(|p| child_local(p, "sty"))
        .and_then(|s| omml_attr(s, "val"));
    let has_nor = m_rpr.and_then(|p| child_local(p, "nor")).is_some();
    let has_aln = m_rpr.and_then(|p| child_local(p, "aln")).is_some();

    let w_bold = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "rPr" && m_rpr != Some(*n))
        .and_then(|p| p.children().find(|n| n.is_element() && n.tag_name().name() == "b"))
        .is_some_and(w_bool);

    let is_upright = has_nor || matches!(sty, Some("p" | "b"));
    let is_bold = w_bold || matches!(sty, Some("b" | "bi"));

    let mut raw = String::new();
    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "rPr" => {}
            "t" => {
                if let Some(txt) = child.text() {
                    raw.push_str(txt);
                }
            }
            _ => return None,
        }
    }

    let cleaned: String = raw
        .chars()
        .filter(|&c| !matches!(c, '\u{2061}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}'))
        .map(|c| if c == '\u{00A0}' { ' ' } else { c })
        .collect();

    if cleaned.trim().is_empty() {
        return Some(if has_aln { "&".to_string() } else { String::new() });
    }

    let mut rendered = if func_name_mode {
        let t = cleaned.trim();
        if TYPST_MATH_OPS.contains(&t) {
            t.to_string()
        } else {
            format!("op({})", quote_math_string(t))
        }
    } else if is_upright && is_plain_prose_phrase(&cleaned) {
        quote_math_string(cleaned.trim())
    } else {
        tokenize_math_text(&cleaned, is_upright, parens_balanced, escape_brackets)
    };

    if has_aln {
        rendered = format!("& {rendered}");
    }

    if is_bold && !rendered.is_empty() && has_alphanumeric(&rendered) {
        rendered = format!("bold({rendered})");
    }

    Some(rendered)
}

fn is_plain_prose_phrase(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.contains(' ')
        && trimmed.chars().any(char::is_alphabetic)
        && !trimmed.chars().any(|c| matches!(c, '=' | '+' | '<' | '>' | '≤' | '≥' | '≠' | '×' | '÷' | '∫' | '∑'))
}

fn has_alphanumeric(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric)
}

/// Tokenize literal `<m:t>` text into Typst math tokens that are safe from identifier-merging,
/// comment syntax (`//`, `/*`), and unmatched delimiter errors.
fn tokenize_math_text(
    input: &str,
    is_upright: bool,
    parens_balanced: bool,
    escape_brackets: bool,
) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        // Identifier run: starts with alphabetic and continues with alphanumeric.
        // Typst parses consecutive XID_Continue chars as a single identifier (`x2`, `αβ`, `FPI`).
        if ch.is_alphabetic() {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i].is_alphanumeric() {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let char_count = word.chars().count();
            if char_count == 1 {
                if is_upright && ch.is_ascii_alphabetic() {
                    tokens.push(format!("upright({word})"));
                } else {
                    tokens.push(word);
                }
            } else if TYPST_MATH_OPS.contains(&word.as_str()) {
                tokens.push(word);
            } else if is_upright {
                tokens.push(quote_math_string(&word));
            } else {
                tokens.push(format!("italic({})", quote_math_string(&word)));
            }
            continue;
        }
        // Numeric literal
        if ch.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            tokens.push(chars[start..i].iter().collect());
            continue;
        }
        // Apostrophes (primes)
        if ch == '\'' {
            let start = i;
            while i < chars.len() && chars[i] == '\'' {
                i += 1;
            }
            tokens.push(chars[start..i].iter().collect());
            continue;
        }

        // Single symbol / operator / punctuation
        let tok = match ch {
            '(' => if parens_balanced { "(".to_string() } else { "\\(".to_string() },
            ')' => if parens_balanced { ")".to_string() } else { "\\)".to_string() },
            '[' | ']' | '{' | '}' => {
                if escape_brackets {
                    format!("\\{ch}")
                } else {
                    ch.to_string()
                }
            }
            '#' | '$' | '\\' | '"' | '_' | '^' | '&' | '~' | '/' | '*' | ';' | ',' | '√' | '∛'
            | '∜' => {
                format!("\\{ch}")
            }
            '−' => "-".to_string(),
            '×' => "times".to_string(),
            '÷' => "div".to_string(),
            '≤' => "<=".to_string(),
            '≥' => ">=".to_string(),
            '≠' => "!=".to_string(),
            '≈' => "approx".to_string(),
            '≡' => "equiv".to_string(),
            '±' => "plus.minus".to_string(),
            '∓' => "minus.plus".to_string(),
            '∞' => "infinity".to_string(),
            '→' => "->".to_string(),
            '←' => "<-".to_string(),
            '↔' => "<->".to_string(),
            '⇒' => "=>".to_string(),
            other => other.to_string(),
        };
        tokens.push(tok);
        i += 1;
    }

    let mut out = Vec::with_capacity(tokens.len());
    for tok in tokens {
        push_math_piece(&mut out, &tok);
    }
    out.concat()
}

fn push_math_piece(out: &mut Vec<String>, piece: &str) {
    if piece.is_empty() {
        return;
    }
    if let Some(prev) = out.last() {
        if needs_space_between(prev, piece) {
            out.push(" ".to_string());
        }
    }
    out.push(piece.to_string());
}

fn needs_space_between(prev: &str, next: &str) -> bool {
    let Some(p) = prev.chars().last() else { return false };
    let Some(n) = next.chars().next() else { return false };
    if p.is_whitespace() || n.is_whitespace() {
        return false;
    }
    if n == '\'' {
        return false;
    }
    if matches!(p, '(' | '\\') || matches!(n, ')' | '\\') {
        return false;
    }
    if prev == "," {
        return true;
    }
    if next == "," {
        return false;
    }
    let prev_op = prev.split_whitespace().last().is_some_and(is_spaced_op);
    let next_op = next.split_whitespace().next().is_some_and(is_spaced_op);
    if (p.is_alphanumeric() && n.is_alphanumeric())
        || prev_op
        || next_op
        || (p.is_alphanumeric() && n == '"')
        || (p == '"' && n.is_alphanumeric())
        || (p == ')' && n.is_alphanumeric())
    {
        return true;
    }
    false
}

fn is_spaced_op(tok: &str) -> bool {
    matches!(
        tok,
        "=" | "+" | "-" | "<=" | ">=" | "!=" | "<" | ">" | "approx" | "equiv" | "times" | "div"
            | "plus.minus" | "minus.plus" | "->" | "<-" | "<->" | "=>" | "&"
    )
}

fn escape_math_literal(s: &str, parens_balanced: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '(' if !parens_balanced => out.push_str("\\("),
            ')' if !parens_balanced => out.push_str("\\)"),
            '[' | ']' | '{' | '}' | '#' | '$' | '\\' | '"' | '_' | '^' | '&' | '~' | '/' | '*'
            | ';' | ',' | '√' | '∛' | '∜' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    out
}

fn quote_math_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn non_empty_arg(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        "\"\"".to_string()
    } else {
        t.to_string()
    }
}

fn is_simple_math_atom(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    if t.chars().count() == 1 && !matches!(t, "(" | ")" | "[" | "]" | "{" | "}" | "\\" | "#") {
        return true;
    }
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        return true;
    }
    if (t.starts_with('(') && t.ends_with(')')) || is_single_call(t) {
        return true;
    }
    false
}

fn is_single_call(s: &str) -> bool {
    let Some(open) = s.find('(') else {
        return false;
    };
    let head = &s[..open];
    if head.is_empty() || !head.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') {
        return false;
    }
    let mut depth = 0i32;
    for (idx, ch) in s[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return open + idx == s.len() - 1;
                }
            }
            _ => {}
        }
    }
    false
}

fn wrap_script_base(base: &str) -> String {
    let t = base.trim();
    if t.is_empty() {
        return "\"\"".to_string();
    }
    if is_simple_math_atom(t) || TYPST_MATH_OPS.contains(&t) {
        t.to_string()
    } else {
        format!("({t})")
    }
}

fn wrap_script_arg(arg: &str) -> String {
    let t = arg.trim();
    if is_simple_math_atom(t) {
        t.to_string()
    } else {
        format!("({t})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::xml::M_NS;

    fn parse_omml(xml: &str) -> Option<String> {
        let wrapped = format!(
            r#"<root xmlns:m="{M_NS}" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{xml}</root>"#
        );
        let doc = roxmltree::Document::parse(&wrapped).unwrap();
        let node = doc.root_element().first_element_child().unwrap();
        omml_to_typst_math(node)
    }

    #[test]
    fn converts_fraction_scripts_and_radicals() {
        let frac = parse_omml(
            r#"<m:oMath>
                <m:r><m:t>m=</m:t></m:r>
                <m:f>
                  <m:num><m:r><m:t>Ar(1+r)</m:t></m:r><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:r><m:t>n</m:t></m:r></m:sup></m:sSup></m:num>
                  <m:den><m:sSub><m:e><m:r><m:t>U</m:t></m:r></m:e><m:sub><m:r><m:t>res</m:t></m:r></m:sub></m:sSub><m:r><m:t>−1</m:t></m:r></m:den>
                </m:f>
              </m:oMath>"#,
        )
        .unwrap();
        assert_eq!(
            frac,
            r#"m = frac(italic("Ar")(1 + r) x^n, U_italic("res") - 1)"#
        );

        let rad = parse_omml(
            r#"<m:oMath>
                <m:rad><m:radPr><m:degHide m:val="1"/></m:radPr><m:deg/><m:e><m:r><m:t>2</m:t></m:r></m:e></m:rad>
                <m:r><m:t>+</m:t></m:r>
                <m:rad><m:deg><m:r><m:t>3</m:t></m:r></m:deg><m:e><m:r><m:t>x</m:t></m:r></m:e></m:rad>
              </m:oMath>"#,
        )
        .unwrap();
        assert_eq!(rad, "sqrt(2) + root(3, x)");
    }

    #[test]
    fn converts_nary_matrix_cases_and_limits() {
        let nary = parse_omml(
            r#"<m:oMath>
                <m:nary>
                  <m:naryPr><m:chr m:val="∑"/><m:subHide m:val="0"/><m:supHide m:val="0"/></m:naryPr>
                  <m:sub><m:r><m:t>i=1</m:t></m:r></m:sub>
                  <m:sup><m:r><m:t>n</m:t></m:r></m:sup>
                  <m:e><m:sSub><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sub><m:r><m:t>i</m:t></m:r></m:sub></m:sSub></m:e>
                </m:nary>
              </m:oMath>"#,
        )
        .unwrap();
        assert_eq!(nary, "sum_(i = 1)^n x_i");

        let mat = parse_omml(
            r#"<m:oMath><m:m>
                <m:mr><m:e><m:r><m:t>1</m:t></m:r></m:e><m:e><m:r><m:t>2</m:t></m:r></m:e></m:mr>
                <m:mr><m:e><m:r><m:t>3</m:t></m:r></m:e><m:e><m:r><m:t>4</m:t></m:r></m:e></m:mr>
              </m:m></m:oMath>"#,
        )
        .unwrap();
        assert_eq!(mat, "mat(1, 2; 3, 4)");

        let cases = parse_omml(
            r#"<m:oMath><m:d>
                <m:dPr><m:begChr m:val="{"/><m:endChr m:val=""/></m:dPr>
                <m:e><m:eqArr>
                  <m:e><m:r><m:t>0,5</m:t></m:r></m:e>
                  <m:e><m:r><m:t>1,5</m:t></m:r></m:e>
                </m:eqArr></m:e>
              </m:d></m:oMath>"#,
        )
        .unwrap();
        assert_eq!(cases, r"cases(0\,5, 1\,5)");
    }

    #[test]
    fn converts_accents_bars_funcs_pre_and_group_chr() {
        let expr = parse_omml(
            r#"<m:oMath>
                <m:acc><m:accPr><m:chr m:val="̂"/></m:accPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:acc>
                <m:r><m:t>+</m:t></m:r>
                <m:bar><m:barPr><m:pos m:val="top"/></m:barPr><m:e><m:r><m:t>a+b</m:t></m:r></m:e></m:bar>
                <m:r><m:t>+</m:t></m:r>
                <m:func><m:fName><m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>sin</m:t></m:r></m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func>
                <m:r><m:t>+</m:t></m:r>
                <m:limLow><m:e><m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>lim</m:t></m:r></m:e><m:lim><m:r><m:t>n→∞</m:t></m:r></m:lim></m:limLow>
                <m:r><m:t>+</m:t></m:r>
                <m:sPre><m:sub><m:r><m:t>1</m:t></m:r></m:sub><m:sup><m:r><m:t>2</m:t></m:r></m:sup><m:e><m:r><m:t>X</m:t></m:r></m:e></m:sPre>
                <m:r><m:t>+</m:t></m:r>
                <m:groupChr><m:groupChrPr><m:chr m:val="⏟"/><m:pos m:val="bot"/></m:groupChrPr><m:e><m:r><m:t>n</m:t></m:r></m:e></m:groupChr>
              </m:oMath>"#,
        )
        .unwrap();
        assert_eq!(
            expr,
            "hat(x) + overline(a + b) + sin x + limits(lim)_(n -> infinity) + attach(X, tl: 2, bl: 1) + underbrace(n)"
        );
    }

    #[test]
    fn escapes_dangerous_typst_math_tokens_and_rejects_unsupported() {
        let dangerous = parse_omml(
            r#"<m:oMath><m:f>
                <m:num><m:r><m:t>a // b #foo $x [0,1)</m:t></m:r></m:num>
                <m:den><m:r><m:t>0,05 * c</m:t></m:r></m:den>
              </m:f></m:oMath>"#,
        )
        .unwrap();
        assert!(dangerous.contains(r"\/"));
        assert!(dangerous.contains(r"\#"));
        assert!(dangerous.contains(r"\$"));
        assert!(dangerous.contains(r"\["));
        assert!(dangerous.contains(r"\,"));
        assert!(dangerous.contains(r"\)"));

        assert_eq!(
            parse_omml(r#"<m:oMath><m:phant><m:e><m:r><m:t>x</m:t></m:r></m:e></m:phant></m:oMath>"#),
            None
        );

        let bare_radicals = parse_omml(r#"<m:oMath><m:r><m:t>√ ∛ ∜</m:t></m:r></m:oMath>"#).unwrap();
        assert_eq!(bare_radicals, r"\√\∛\∜");
    }
}
