//! Give repeated text arguments a local name when it shortens a running header or footer.

use std::collections::BTreeMap;
use std::mem;

use crate::model::{Block, TextStyle};
use crate::options::Options;
use super::RenderState;
use super::blocks::{FlowContext, render_blocks_in};

#[derive(Default)]
pub(super) enum StoryText {
    #[default]
    Inline,
    Count(BTreeMap<String, usize>),
    Named { name: &'static str, args: String },
}

impl StoryText {
    pub fn wrap(&mut self, args: String, content: &str) -> String {
        if let Self::Named { name, args: shared } = self {
            if *shared == args {
                return format!("#{name}[{content}]");
            }
        }
        let wrapped = format!("#text({args})[{content}]");
        if let Self::Count(counts) = self {
            *counts.entry(args).or_default() += 1;
        }
        wrapped
    }
}

pub(super) fn render_story(
    blocks: &[Block],
    defaults: &TextStyle,
    options: &Options,
    state: &mut RenderState<'_>,
    name: &'static str,
) -> String {
    let saved_diag_before = state.diagnostics.clone();
    state.story_text = StoryText::Count(BTreeMap::new());
    let expanded = render_blocks_in(blocks, defaults, options, state, FlowContext::Nested);
    let StoryText::Count(counts) = mem::take(&mut state.story_text) else {
        return expanded;
    };

    // Measure the actual calls after run coalescing, including text inside links.
    // A short style can cost more to name than it saves.
    let candidate = counts.into_iter().filter_map(|(args, count)| {
        let per_use = format!("#text({args})").len().checked_sub(name.len() + 1)?;
        let declaration = format!("#let {name} = text.with({args})\n");
        let saved = (per_use * count).checked_sub(declaration.len())?;
        (saved > 0).then_some((saved, args, declaration))
    }).max_by_key(|(saved, _, _)| *saved);
    let Some((_, args, declaration)) = candidate else { return expanded };

    // Render only generated calls with the chosen name. Rewind diagnostics to the
    // pre-story snapshot so diagnostic counts and inline comment budgets match pass 1.
    *state.diagnostics = saved_diag_before;
    state.story_text = StoryText::Named { name, args };
    let compact = render_blocks_in(blocks, defaults, options, state, FlowContext::Nested);
    state.story_text = StoryText::Inline;
    format!("{declaration}{compact}")
}
