//! The items of one conversation, and which of them a client has not seen.

use super::model::{Body, Item, Progress};
use std::collections::{BTreeMap, BTreeSet};

/// About how many bytes of items one answer carries. Far below what a frame may
/// hold, so that a long history does not stand in the way of everything else.
const PAGE: usize = 512 * 1024;

/// Every change has a number, and an item the number of its last change. A client
/// that says how far it has got is sent what changed after that, once, however many
/// times it did.
#[derive(Default)]
pub struct Log {
    items: Vec<(Item, u64)>,
    rev: u64,
    /// Changed since they were last written down.
    unsaved: BTreeSet<u64>,
}

impl Log {
    /// From what was written down, in that order: the last of an item is the item.
    pub fn of(written: Vec<Item>) -> Log {
        let mut all: BTreeMap<u64, Item> = BTreeMap::new();
        for item in written {
            all.insert(item.id, item);
        }
        // An id is a place, so one that was lost leaves something in its own.
        let count = all.keys().next_back().map_or(0, |last| last + 1).min(2 * all.len() as u64 + 1000);
        let items: Vec<_> = (0..count).map(|id| {
            let lost = || Item { id, parent: None, body: Body::Note { text: "Something here could not be read back.".into() } };
            (all.remove(&id).unwrap_or_else(lost), id + 1)
        }).collect();
        // Never 0, which is where a client that has seen nothing is.
        Log { rev: items.len() as u64 + 1, items, unsaved: BTreeSet::new() }
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Something beside the items changed.
    pub fn touch(&mut self) {
        self.rev += 1;
    }

    pub fn push(&mut self, parent: Option<u64>, body: Body) -> u64 {
        self.rev += 1;
        // Their place, and they are never removed.
        let id = self.items.len() as u64;
        self.items.push((Item { id, parent, body }, self.rev));
        self.unsaved.insert(id);
        id
    }

    pub fn change(&mut self, id: u64, change: impl FnOnce(&mut Body)) {
        if let Some((item, rev)) = self.items.get_mut(id as usize) {
            change(&mut item.body);
            self.rev += 1;
            *rev = self.rev;
            self.unsaved.insert(id);
        }
    }

    pub fn body(&self, id: u64) -> Option<&Body> {
        self.items.get(id as usize).map(|(item, _)| &item.body)
    }

    pub fn last(&self) -> Option<&Body> {
        self.items.last().map(|(item, _)| &item.body)
    }

    pub fn all(&self) -> impl DoubleEndedIterator<Item = &Item> {
        self.items.iter().map(|(item, _)| item)
    }

    /// What changed after `since`, oldest change first, and how far that gets.
    pub fn after(&self, since: u64) -> (Vec<&Item>, u64) {
        let mut changed: Vec<_> = self.items.iter().filter(|(_, rev)| *rev > since).collect();
        changed.sort_by_key(|(_, rev)| *rev);
        let (mut page, mut size) = (Vec::new(), 0);
        for (item, rev) in &changed {
            if size > PAGE {
                // Short of the next one, so that it is asked for.
                return (page, rev - 1);
            }
            size += serde_json::to_string(item).map_or(0, |s| s.len());
            page.push(item);
        }
        (page, self.rev)
    }

    pub fn take_unsaved(&mut self) -> Vec<&Item> {
        let unsaved = std::mem::take(&mut self.unsaved);
        unsaved.iter().filter_map(|&id| self.items.get(id as usize)).map(|(item, _)| item).collect()
    }

    /// Nothing runs any more. With `tools_only`, subagents may go on by themselves.
    pub fn cut_off(&mut self, tools_only: bool) {
        for id in 0..self.items.len() as u64 {
            let open = match self.body(id) {
                Some(Body::Tool { progress: Progress::Running, .. }) => {
                    // A subagent's tool runs for as long as the subagent does.
                    !tools_only || self.items[id as usize].0.parent.is_none()
                }
                Some(Body::Subagent { progress: Progress::Running, .. }) => !tools_only,
                _ => false,
            };
            if open {
                self.change(id, |body| {
                    if let Body::Tool { progress, .. } | Body::Subagent { progress, .. } = body {
                        *progress = Progress::Failed;
                    }
                });
            }
        }
    }

    pub fn subagent_running(&self) -> bool {
        self.items.iter().any(|(i, _)| matches!(i.body, Body::Subagent { progress: Progress::Running, .. }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(text: &str) -> Body {
        Body::Note { text: text.into() }
    }

    #[test]
    fn a_client_is_sent_each_change_once_and_only_the_last_of_them() {
        let mut log = Log::default();
        let a = log.push(None, note("a"));
        log.push(None, note("b"));
        let seen = log.after(0).1;
        assert!(log.after(seen).0.is_empty());
        log.change(a, |b| *b = note("a1"));
        log.change(a, |b| *b = note("a2"));
        let (items, rev) = log.after(seen);
        assert_eq!(items.iter().map(|i| &i.body).collect::<Vec<_>>(), [&note("a2")]);
        assert_eq!(rev, log.rev());
    }

    #[test]
    fn a_long_history_comes_in_pages_that_lose_nothing() {
        let mut log = Log::default();
        for i in 0..40 {
            log.push(None, note(&format!("{i}{}", "x".repeat(50_000))));
        }
        let (mut since, mut got, mut pages) = (0, Vec::new(), 0);
        while since < log.rev() {
            let (items, rev) = log.after(since);
            assert!(rev > since);
            got.extend(items.iter().map(|i| i.id));
            (since, pages) = (rev, pages + 1);
        }
        assert_eq!(got, (0..40).collect::<Vec<_>>());
        assert!(pages > 2);
    }

    #[test]
    fn a_turn_that_ended_leaves_a_background_subagent_running() {
        let mut log = Log::default();
        let tool = || Body::Tool { tool: "Bash".into(), input: Default::default(), progress: Progress::Running, output: None };
        let main = log.push(None, tool());
        let agent = log.push(None, Body::Subagent {
            title: "t".into(), agent_type: "Explore".into(), progress: Progress::Running, now: None, tokens: 0,
        });
        let its = log.push(Some(agent), tool());
        let running = |log: &Log, id| matches!(log.body(id), Some(Body::Tool { progress: Progress::Running, .. }));
        log.cut_off(true);
        assert!(!running(&log, main) && running(&log, its) && log.subagent_running());
        log.cut_off(false);
        assert!(!running(&log, its) && !log.subagent_running());
    }
}
