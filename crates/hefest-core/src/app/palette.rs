//! Command palette state and fuzzy filtering (nucleo-matcher).

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::app::command::{COMMANDS, Command};

#[derive(Debug, Clone, PartialEq)]
pub struct PaletteItem {
    pub command: &'static Command,
    /// Char indices into `command.title` that matched the query (for highlighting).
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PaletteState {
    pub query: String,
    pub selected: usize,
    pub items: Vec<PaletteItem>,
}

impl PaletteState {
    pub fn new() -> Self {
        let mut s = Self::default();
        s.refilter();
        s
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
        self.refilter();
    }

    pub fn selected_command(&self) -> Option<&'static Command> {
        self.items.get(self.selected).map(|i| i.command)
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.items.is_empty() {
            self.selected = 0;
            return;
        }
        let len = self.items.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
    }

    /// Re-ranks commands for the current query. Matches on the title (with highlight
    /// indices) and falls back to the command id. An empty query lists every command in
    /// registry order.
    pub fn refilter(&mut self) {
        self.selected = 0;
        let query = self.query.trim();
        if query.is_empty() {
            self.items = COMMANDS
                .iter()
                .map(|command| PaletteItem {
                    command,
                    indices: Vec::new(),
                })
                .collect();
            return;
        }
        let mut matcher = Matcher::new(Config::DEFAULT);
        let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
        let mut buf = Vec::new();
        let mut scored: Vec<(u32, usize, PaletteItem)> = COMMANDS
            .iter()
            .enumerate()
            .filter_map(|(order, command)| {
                let mut indices = Vec::new();
                let title = Utf32Str::new(command.title, &mut buf);
                if let Some(score) = pattern.indices(title, &mut matcher, &mut indices) {
                    indices.sort_unstable();
                    indices.dedup();
                    return Some((score, order, PaletteItem { command, indices }));
                }
                let id = Utf32Str::new(command.id, &mut buf);
                pattern.score(id, &mut matcher).map(|score| {
                    (
                        score,
                        order,
                        PaletteItem {
                            command,
                            indices: Vec::new(),
                        },
                    )
                })
            })
            .collect();
        // Best score first; registry order breaks ties so results are stable.
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        self.items = scored.into_iter().map(|(_, _, item)| item).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_lists_everything() {
        let p = PaletteState::new();
        assert_eq!(p.items.len(), COMMANDS.len());
        assert_eq!(p.selected_command().map(|c| c.id), Some("app.quit"));
    }

    #[test]
    fn fuzzy_query_ranks_matches() {
        let mut p = PaletteState::new();
        p.set_query("splt rght".into());
        assert_eq!(p.selected_command().map(|c| c.id), Some("pane.split_right"));
        assert!(!p.items[0].indices.is_empty());
    }

    #[test]
    fn matches_command_ids_too() {
        let mut p = PaletteState::new();
        p.set_query("layout.save".into());
        assert_eq!(p.selected_command().map(|c| c.id), Some("layout.save"));
    }

    #[test]
    fn no_match_is_empty_and_selection_wraps() {
        let mut p = PaletteState::new();
        p.set_query("zzzzqqqq".into());
        assert!(p.items.is_empty());
        assert!(p.selected_command().is_none());
        p.move_selection(1);
        assert_eq!(p.selected, 0);

        let mut p = PaletteState::new();
        p.move_selection(-1);
        assert_eq!(p.selected, COMMANDS.len() - 1);
        p.move_selection(1);
        assert_eq!(p.selected, 0);
    }
}
