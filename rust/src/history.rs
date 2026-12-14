//! Global undo and redo for the board.
//!
//! History watches the document instead of instrumenting every edit: at quiet moments
//! (no button held, no key pressed recently) it compares the board with the last
//! committed state and records a step when they differ. That covers edits made by the
//! canvas, dialogs, imports, links and agent bridge alike, coalesces a whole drag into one
//! step and groups bursts of typing or nudging. Stacking order alone never records a step.
use super::*;

/// Most steps kept in each direction.
pub(crate) const LIMIT: usize = 120;

#[derive(Clone, Default, PartialEq, Debug)]
pub(crate) struct Snap {
    pub(crate) items: Vec<Item>,
    pub(crate) links: Vec<(u64, u64)>,
}
impl Snap {
    pub(crate) fn of(book: &Book) -> Self {
        Self {
            items: book.items.clone(),
            links: book.links.clone(),
        }
    }
    /// Same items and links, ignoring stacking order.
    pub(crate) fn same(&self, book: &Book) -> bool {
        if self.items.len() != book.items.len() || self.links != book.links {
            return false;
        }
        // Common case: nothing changed and nothing was restacked.
        if self.items == book.items {
            return true;
        }
        let ids: HashMap<u64, &Item> = self.items.iter().map(|o| (o.id, o)).collect();
        book.items.iter().all(|o| ids.get(&o.id).is_some_and(|v| *v == o))
    }
}
#[derive(Default)]
pub(crate) struct History {
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    base: Option<Snap>,
    scope: (String, String),
}
impl History {
    /// Forget everything and start from the current board (new project, first frame).
    pub(crate) fn reset(&mut self, book: &Book) {
        self.undo.clear();
        self.redo.clear();
        self.base = Some(Snap::of(book));
        self.scope = (book.library.group.clone(), book.library.project.clone());
    }
    /// Record a step if the board changed since the last commit. Returns true when it did.
    pub(crate) fn commit(&mut self, book: &Book) -> bool {
        let scope = (book.library.group.clone(), book.library.project.clone());
        if self.base.is_none() || scope != self.scope {
            self.reset(book);
            return false;
        }
        if self.base.as_ref().is_some_and(|b| b.same(book)) {
            return false;
        }
        let old = self.base.replace(Snap::of(book)).unwrap();
        self.undo.push(old);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }
    /// True while the board differs from the last commit.
    pub(crate) fn pending(&self, book: &Book) -> bool {
        self.base.as_ref().is_some_and(|b| !b.same(book))
    }
    /// Step back. Returns the state to restore; the caller applies it and calls [`Self::settle`].
    pub(crate) fn undo(&mut self, book: &Book) -> Option<Snap> {
        self.commit(book);
        let target = self.undo.pop()?;
        self.redo.push(Snap::of(book));
        Some(target)
    }
    pub(crate) fn redo(&mut self, book: &Book) -> Option<Snap> {
        self.commit(book);
        let target = self.redo.pop()?;
        self.undo.push(Snap::of(book));
        Some(target)
    }
    /// Adopt the board as restored (it can differ from the snapshot, e.g. live terminals kept).
    pub(crate) fn settle(&mut self, book: &Book) {
        self.base = Some(Snap::of(book));
    }
}

/// Apply a snapshot to the board. Live terminals are never removed by undo or redo (their
/// processes keep running); surviving items keep their current stacking order.
pub(crate) fn apply(book: &mut Book, snap: Snap, live: &dyn Fn(u64) -> bool) {
    let mut wanted: HashMap<u64, Item> = snap.items.iter().map(|o| (o.id, o.clone())).collect();
    let mut items = vec![];
    for o in &book.items {
        if let Some(v) = wanted.remove(&o.id) {
            items.push(v);
        } else if o.kind < SKETCH && live(o.id) {
            items.push(o.clone());
        }
    }
    for o in snap.items {
        if wanted.contains_key(&o.id) {
            wanted.remove(&o.id);
            items.push(o);
        }
    }
    let ids: std::collections::HashSet<u64> = items.iter().map(|o| o.id).collect();
    book.links = snap
        .links
        .into_iter()
        .filter(|(a, b)| ids.contains(a) && ids.contains(b))
        .collect();
    book.items = items;
    let top = book.items.iter().map(|o| o.id + 1).max().unwrap_or(0);
    book.next = book.next.max(top);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn book() -> Book {
        let mut b = Book {
            library: Library::default(),
            items: vec![],
            links: vec![],
            next: 1,
            folder: String::new(),
        };
        b.items.push(Item::new(1, RECT, 0., 0., String::new()));
        b.items.push(Item::new(2, NOTE, 300., 0., String::new()));
        b.next = 3;
        b
    }
    #[test]
    fn undo_redo_roundtrip() {
        let mut b = book();
        let mut h = History::default();
        assert!(!h.commit(&b), "first commit only sets the baseline");
        b.items[0].x = 50.;
        assert!(h.pending(&b));
        assert!(h.commit(&b));
        b.items.push(Item::new(3, ELLIPSE, 0., 0., String::new()));
        b.links.push((1, 3));
        assert!(h.commit(&b));
        assert!(!h.undo.is_empty() && h.redo.is_empty());

        let s = h.undo(&b).unwrap();
        apply(&mut b, s, &|_| false);
        h.settle(&b);
        assert_eq!(b.items.len(), 2);
        assert!(b.links.is_empty());
        assert_eq!(b.next, 3, "ids are never reused");
        let s = h.undo(&b).unwrap();
        apply(&mut b, s, &|_| false);
        h.settle(&b);
        assert_eq!(b.items[0].x, 0.);
        assert!(h.undo(&b).is_none());

        let s = h.redo(&b).unwrap();
        apply(&mut b, s, &|_| false);
        h.settle(&b);
        assert_eq!(b.items[0].x, 50.);
        let s = h.redo(&b).unwrap();
        apply(&mut b, s, &|_| false);
        h.settle(&b);
        assert_eq!(b.items.len(), 3);
        assert_eq!(b.links, vec![(1, 3)]);
        // A new edit clears redo.
        let s = h.undo(&b).unwrap();
        apply(&mut b, s, &|_| false);
        h.settle(&b);
        b.items[1].body = "typed".into();
        h.commit(&b);
        assert!(h.redo.is_empty());
    }
    #[test]
    fn stacking_alone_is_not_a_step_and_is_preserved() {
        let mut b = book();
        let mut h = History::default();
        h.commit(&b);
        b.items.swap(0, 1);
        assert!(!h.commit(&b));
        b.items[0].y = 9.;
        h.commit(&b);
        let s = h.undo(&b).unwrap();
        apply(&mut b, s, &|_| false);
        assert_eq!(b.items[0].id, 2, "current order kept");
        assert_eq!(b.items[0].y, 0.);
    }
    #[test]
    fn live_terminals_survive_undo() {
        let mut b = book();
        let mut h = History::default();
        h.commit(&b);
        b.items.push(Item::new(7, 0, 0., 0., String::new()));
        b.next = 8;
        h.commit(&b);
        let s = h.undo(&b).unwrap();
        apply(&mut b, s, &|id| id == 7);
        assert!(b.items.iter().any(|o| o.id == 7));
        assert_eq!(b.next, 8);
    }
    #[test]
    fn switching_projects_resets() {
        let mut b = book();
        let mut h = History::default();
        h.commit(&b);
        b.items[0].x = 4.;
        h.commit(&b);
        b.library.project = "Other".into();
        b.items.clear();
        assert!(!h.commit(&b));
        assert!(h.undo.is_empty());
    }
    #[test]
    fn bounded() {
        let mut b = book();
        let mut h = History::default();
        h.commit(&b);
        for i in 0..LIMIT + 30 {
            b.items[0].x = i as f32 + 1.;
            h.commit(&b);
        }
        assert_eq!(h.undo.len(), LIMIT);
    }
}
