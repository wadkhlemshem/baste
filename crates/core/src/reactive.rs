//! Signals: tracked values, and the scopes that read them.
//!
//! A [`Signal`] is a `Copy` handle to a value in the [`Runtime`]'s arena.
//! While a scope runs ([`Runtime::run`]), every signal it reads records the
//! scope as a subscriber. Writing a different value to a signal marks its
//! subscribers dirty; writing an equal value does nothing at all. What a
//! dirty scope then does is up to whoever owns it, which is the UI tree.
//!
//! Everything goes through an explicit `&mut Runtime`. There is no global
//! state.
//!
//! # Re-running a scope
//!
//! A scope keeps the list of what it read, in order. When it runs again, each
//! read is matched against that list: a read that comes at the same place as
//! last time, or within [`LOOKAHEAD`] entries of it, keeps its subscription
//! and costs a comparison. Only reads that are new are subscribed, and only
//! reads that were not repeated are unsubscribed. A scope that reads mostly
//! the same things in mostly the same order, which is the usual case,
//! therefore does almost no subscription work. A scope whose reads come in a
//! different order altogether (a sorted list, say) subscribes afresh.

use std::any::Any;
use std::collections::HashMap;
use std::marker::PhantomData;

/// Something that can be re-run when what it read changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScopeId {
    index: u32,
    generation: u32,
}

/// A handle to a tracked value of type `T`. Copying the handle does not copy
/// the value. A handle stops working when its signal is disposed.
pub struct Signal<T> {
    index: u32,
    generation: u32,
    marker: PhantomData<fn() -> T>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Signal<T> {}

/// Two handles are equal when they refer to the same signal.
impl<T> PartialEq for Signal<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.index, self.generation) == (other.index, other.generation)
    }
}

impl<T> Eq for Signal<T> {}

/// A handle to "which key is selected", where a reader asks about one key
/// and is only re-run when the answer for that key changes. Selecting a new
/// key re-runs the readers of the old and the new key, however many keys
/// have readers.
pub struct Selector<K> {
    index: u32,
    generation: u32,
    marker: PhantomData<fn() -> K>,
}

impl<K> Clone for Selector<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for Selector<K> {}

/// A key a [`Selector`] can select: anything that maps to 64 bits without
/// two keys sharing a value.
pub trait SelectorKey: Copy + Eq + 'static {
    fn to_bits(self) -> u64;
}

impl SelectorKey for u32 {
    fn to_bits(self) -> u64 {
        self as u64
    }
}

impl SelectorKey for u64 {
    fn to_bits(self) -> u64 {
        self
    }
}

impl SelectorKey for usize {
    fn to_bits(self) -> u64 {
        self as u64
    }
}

/// One read a scope made during a run. Each stands for one subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Read {
    /// The arena slot that was read, and its generation at the time.
    slot: u32,
    generation: u32,
    /// For a selector, the key asked about. Zero for a signal.
    key: u64,
}

/// How far ahead in a scope's previous reads to look for the current one
/// before treating it as new. Large enough to step over a spreadsheet row
/// (12 cells of 3 reads) that was removed.
const LOOKAHEAD: usize = 48;

/// What the arena stores per slot, with the value's type erased.
trait Source: Any {
    /// Undoes one subscription of `scope`.
    fn unsubscribe(&mut self, scope: ScopeId, read: Read);
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

fn remove_one(scopes: &mut Vec<ScopeId>, scope: ScopeId) {
    if let Some(at) = scopes.iter().rposition(|s| *s == scope) {
        scopes.swap_remove(at);
    }
}

struct SignalState<T> {
    value: T,
    subscribers: Vec<ScopeId>,
}

impl<T: 'static> Source for SignalState<T> {
    fn unsubscribe(&mut self, scope: ScopeId, _read: Read) {
        remove_one(&mut self.subscribers, scope);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

struct SelectorState<K> {
    selected: Option<K>,
    /// Subscribers per key, by the key's bits.
    subscribers: HashMap<u64, Vec<ScopeId>>,
}

impl<K: SelectorKey> Source for SelectorState<K> {
    fn unsubscribe(&mut self, scope: ScopeId, read: Read) {
        if let Some(scopes) = self.subscribers.get_mut(&read.key) {
            remove_one(scopes, scope);
            if scopes.is_empty() {
                self.subscribers.remove(&read.key);
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

struct Slot {
    generation: u32,
    /// `None` once disposed.
    source: Option<Box<dyn Source>>,
}

struct ScopeState {
    generation: u32,
    alive: bool,
    dirty: bool,
    /// What this scope read during its last run, in order. While it runs
    /// again, the entries before `cursor` have been matched or dropped.
    reads: Vec<Read>,
    cursor: usize,
    /// What the scope has read so far in the run in progress.
    reading: Vec<Read>,
}

/// The arena of signals and the bookkeeping of who read what.
#[derive(Default)]
pub struct Runtime {
    slots: Vec<Slot>,
    free_slots: Vec<u32>,
    scopes: Vec<ScopeState>,
    free_scopes: Vec<u32>,
    /// Scopes currently running, innermost last.
    running: Vec<ScopeId>,
    /// Scopes marked dirty and not yet taken, each once.
    dirty: Vec<ScopeId>,
}

impl Runtime {
    pub fn new() -> Self {
        Runtime::default()
    }

    fn insert(&mut self, source: Box<dyn Source>) -> (u32, u32) {
        match self.free_slots.pop() {
            Some(index) => {
                let slot = &mut self.slots[index as usize];
                slot.source = Some(source);
                (index, slot.generation)
            }
            None => {
                self.slots.push(Slot {
                    generation: 0,
                    source: Some(source),
                });
                (self.slots.len() as u32 - 1, 0)
            }
        }
    }

    fn remove(&mut self, index: u32, generation: u32) {
        let slot = &mut self.slots[index as usize];
        if slot.generation == generation && slot.source.take().is_some() {
            // Old handles carry the old generation and so stop matching.
            slot.generation += 1;
            self.free_slots.push(index);
        }
    }

    fn source<S: 'static>(&self, index: u32, generation: u32) -> Option<&S> {
        let slot = self.slots.get(index as usize)?;
        if slot.generation != generation {
            return None;
        }
        slot.source.as_deref()?.as_any().downcast_ref()
    }

    fn source_mut<S: 'static>(&mut self, index: u32, generation: u32) -> Option<&mut S> {
        let slot = self.slots.get_mut(index as usize)?;
        if slot.generation != generation {
            return None;
        }
        slot.source.as_deref_mut()?.as_any_mut().downcast_mut()
    }

    /// The scope whose run is reading right now, if any.
    fn reader(&self) -> Option<ScopeId> {
        self.running.last().copied()
    }

    /// Notes a read by the running scope. Returns whether the read is new,
    /// in which case the caller must subscribe the scope to its source.
    fn note(&mut self, reader: ScopeId, read: Read) -> bool {
        let state = &mut self.scopes[reader.index as usize];
        state.reading.push(read);
        if state.reads.get(state.cursor) == Some(&read) {
            state.cursor += 1;
            return false;
        }
        let ahead = state.reads[state.cursor.min(state.reads.len())..]
            .iter()
            .take(LOOKAHEAD)
            .position(|r| *r == read);
        let Some(ahead) = ahead else { return true };
        // The reads in between were not repeated: drop their subscriptions.
        let (from, to) = (state.cursor, state.cursor + ahead);
        state.cursor = to + 1;
        for at in from..to {
            let skipped = self.scopes[reader.index as usize].reads[at];
            self.unsubscribe(reader, skipped);
        }
        false
    }

    fn unsubscribe(&mut self, scope: ScopeId, read: Read) {
        let slot = &mut self.slots[read.slot as usize];
        if slot.generation == read.generation
            && let Some(source) = slot.source.as_deref_mut()
        {
            source.unsubscribe(scope, read);
        }
    }

    /// Drops the subscriptions for the scope's previous reads from `cursor`
    /// on, and makes the reads of the run in progress the previous ones.
    fn finish_reads(&mut self, scope: ScopeId) {
        let state = &mut self.scopes[scope.index as usize];
        let stale: Vec<Read> = state.reads.drain(state.cursor.min(state.reads.len())..).collect();
        std::mem::swap(&mut state.reads, &mut state.reading);
        state.reading.clear();
        state.cursor = 0;
        for read in stale {
            self.unsubscribe(scope, read);
        }
    }

    fn mark_dirty(scopes: &mut [ScopeState], dirty: &mut Vec<ScopeId>, scope: ScopeId) {
        let state = &mut scopes[scope.index as usize];
        if state.alive && state.generation == scope.generation && !state.dirty {
            state.dirty = true;
            dirty.push(scope);
        }
    }

    // ---- Signals.

    pub fn signal<T: 'static>(&mut self, value: T) -> Signal<T> {
        let (index, generation) = self.insert(Box::new(SignalState {
            value,
            subscribers: Vec::new(),
        }));
        Signal {
            index,
            generation,
            marker: PhantomData,
        }
    }

    /// Frees a signal. Its handles stop working, and reading through one panics.
    pub fn dispose<T: 'static>(&mut self, signal: Signal<T>) {
        self.remove(signal.index, signal.generation);
    }

    // ---- Selectors.

    pub fn selector<K: SelectorKey>(&mut self, selected: Option<K>) -> Selector<K> {
        let state = SelectorState {
            selected,
            subscribers: HashMap::new(),
        };
        let (index, generation) = self.insert(Box::new(state));
        Selector {
            index,
            generation,
            marker: PhantomData,
        }
    }

    // ---- Scopes.

    pub fn create_scope(&mut self) -> ScopeId {
        match self.free_scopes.pop() {
            Some(index) => {
                let state = &mut self.scopes[index as usize];
                state.alive = true;
                ScopeId {
                    index,
                    generation: state.generation,
                }
            }
            None => {
                self.scopes.push(ScopeState {
                    generation: 0,
                    alive: true,
                    dirty: false,
                    reads: Vec::new(),
                    cursor: 0,
                    reading: Vec::new(),
                });
                ScopeId {
                    index: self.scopes.len() as u32 - 1,
                    generation: 0,
                }
            }
        }
    }

    fn scope_is_current(&self, scope: ScopeId) -> bool {
        self.scopes
            .get(scope.index as usize)
            .is_some_and(|s| s.alive && s.generation == scope.generation)
    }

    /// Frees a scope: it is unsubscribed from everything and never marked
    /// dirty again.
    pub fn dispose_scope(&mut self, scope: ScopeId) {
        if !self.scope_is_current(scope) {
            return;
        }
        // As a run that read nothing.
        self.scopes[scope.index as usize].cursor = 0;
        self.finish_reads(scope);
        let state = &mut self.scopes[scope.index as usize];
        state.alive = false;
        state.dirty = false;
        state.generation += 1;
        self.free_scopes.push(scope.index);
    }

    /// Runs `body` as `scope`: afterwards the scope is subscribed to exactly
    /// what `body` read, and it is no longer dirty. Runs may nest; a read
    /// belongs to the innermost running scope only.
    pub fn run<R>(&mut self, scope: ScopeId, body: impl FnOnce(&mut Runtime) -> R) -> R {
        assert!(self.scope_is_current(scope), "ran a disposed scope");
        let state = &mut self.scopes[scope.index as usize];
        state.dirty = false;
        state.cursor = 0;
        self.running.push(scope);
        let result = body(self);
        self.running.pop();
        self.finish_reads(scope);
        result
    }

    /// Whether something the scope read has changed since it last ran.
    pub fn is_dirty(&self, scope: ScopeId) -> bool {
        self.scope_is_current(scope) && self.scopes[scope.index as usize].dirty
    }

    /// The scopes marked dirty since the last call, each once, in the order
    /// they were first marked. They stay dirty until they run.
    pub fn take_dirty(&mut self) -> Vec<ScopeId> {
        let taken = std::mem::take(&mut self.dirty);
        taken.into_iter().filter(|scope| self.is_dirty(*scope)).collect()
    }

    /// Signals and selectors alive, for measuring what a UI costs.
    pub fn sources(&self) -> usize {
        self.slots.len() - self.free_slots.len()
    }
}

const DISPOSED: &str = "read or wrote a signal that has been disposed";

impl<T: 'static> Signal<T> {
    fn subscribe(self, rt: &mut Runtime) {
        let Some(reader) = rt.reader() else { return };
        if rt.note(
            reader,
            Read {
                slot: self.index,
                generation: self.generation,
                key: 0,
            },
        ) {
            let state: &mut SignalState<T> = rt.source_mut(self.index, self.generation).expect(DISPOSED);
            state.subscribers.push(reader);
        }
    }

    /// Reads the value and subscribes the running scope to it.
    pub fn with<R>(self, rt: &mut Runtime, read: impl FnOnce(&T) -> R) -> R {
        self.subscribe(rt);
        self.peek_with(rt, read)
    }

    /// Clones the value out and subscribes the running scope to it.
    pub fn get(self, rt: &mut Runtime) -> T
    where
        T: Clone,
    {
        self.with(rt, T::clone)
    }

    /// Reads the value without subscribing.
    pub fn peek_with<R>(self, rt: &Runtime, read: impl FnOnce(&T) -> R) -> R {
        let state: &SignalState<T> = rt.source(self.index, self.generation).expect(DISPOSED);
        read(&state.value)
    }

    /// Clones the value out without subscribing.
    pub fn peek(self, rt: &Runtime) -> T
    where
        T: Clone,
    {
        self.peek_with(rt, T::clone)
    }

    /// Whether the signal still exists.
    pub fn is_alive(self, rt: &Runtime) -> bool {
        rt.source::<SignalState<T>>(self.index, self.generation).is_some()
    }

    /// Stores `value` and marks the signal's subscribers dirty, unless it
    /// equals the current value, in which case nothing happens. Returns
    /// whether the value changed.
    pub fn set(self, rt: &mut Runtime, value: T) -> bool
    where
        T: PartialEq,
    {
        let Runtime {
            slots, scopes, dirty, ..
        } = rt;
        let slot = slots
            .get_mut(self.index as usize)
            .filter(|slot| slot.generation == self.generation);
        let state: &mut SignalState<T> = slot
            .and_then(|slot| slot.source.as_deref_mut()?.as_any_mut().downcast_mut())
            .expect(DISPOSED);
        if state.value == value {
            return false;
        }
        state.value = value;
        for &scope in &state.subscribers {
            Runtime::mark_dirty(scopes, dirty, scope);
        }
        true
    }
}

impl<K: SelectorKey> Selector<K> {
    /// Whether `key` is the selected one. Subscribes the running scope to
    /// that answer: it is marked dirty when `key` becomes or stops being
    /// selected, and not when the selection moves between other keys.
    pub fn is(self, rt: &mut Runtime, key: K) -> bool {
        let bits = key.to_bits();
        let new = match rt.reader() {
            Some(reader) => rt
                .note(
                    reader,
                    Read {
                        slot: self.index,
                        generation: self.generation,
                        key: bits,
                    },
                )
                .then_some(reader),
            None => None,
        };
        let state: &mut SelectorState<K> = rt.source_mut(self.index, self.generation).expect(DISPOSED);
        if let Some(reader) = new {
            state.subscribers.entry(bits).or_default().push(reader);
        }
        state.selected == Some(key)
    }

    /// The selected key, without subscribing.
    pub fn peek(self, rt: &Runtime) -> Option<K> {
        rt.source::<SelectorState<K>>(self.index, self.generation)
            .expect(DISPOSED)
            .selected
    }

    /// Selects `key` (or nothing). Marks dirty the scopes that asked about
    /// the old or the new key. Does nothing if the selection is unchanged.
    pub fn set(self, rt: &mut Runtime, key: Option<K>) -> bool {
        let Runtime {
            slots, scopes, dirty, ..
        } = rt;
        let slot = slots
            .get_mut(self.index as usize)
            .filter(|slot| slot.generation == self.generation);
        let state: &mut SelectorState<K> = slot
            .and_then(|slot| slot.source.as_deref_mut()?.as_any_mut().downcast_mut())
            .expect(DISPOSED);
        if state.selected == key {
            return false;
        }
        for affected in [state.selected, key].into_iter().flatten() {
            for &scope in state
                .subscribers
                .get(&affected.to_bits())
                .map_or(&[][..], Vec::as_slice)
            {
                Runtime::mark_dirty(scopes, dirty, scope);
            }
        }
        state.selected = key;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signal_holds_a_value_and_handles_are_copies() {
        let mut rt = Runtime::new();
        let count = rt.signal(1);
        let same = count;
        assert!(count.set(&mut rt, 2));
        assert_eq!((same.get(&mut rt), same.peek(&rt)), (2, 2));
        let name = rt.signal(String::from("a"));
        assert_eq!(name.with(&mut rt, |s| s.len()), 1);
    }

    #[test]
    fn a_write_marks_the_scopes_that_read_the_signal() {
        let mut rt = Runtime::new();
        let (a, b) = (rt.signal(1), rt.signal(10));
        let (reads_a, reads_both) = (rt.create_scope(), rt.create_scope());
        rt.run(reads_a, |rt| a.get(rt));
        rt.run(reads_both, |rt| a.get(rt) + b.get(rt));
        assert!(rt.take_dirty().is_empty());

        b.set(&mut rt, 11);
        assert_eq!(rt.take_dirty(), [reads_both]);
        a.set(&mut rt, 2);
        assert!(rt.is_dirty(reads_a) && rt.is_dirty(reads_both));
        // `reads_both` was already dirty and taken, so only the new one is reported.
        assert_eq!(rt.take_dirty(), [reads_a]);
    }

    #[test]
    fn writing_an_equal_value_does_nothing() {
        let mut rt = Runtime::new();
        let a = rt.signal(String::from("same"));
        let scope = rt.create_scope();
        rt.run(scope, |rt| a.get(rt));
        assert!(!a.set(&mut rt, String::from("same")));
        assert!(!rt.is_dirty(scope));
        assert!(rt.take_dirty().is_empty());
    }

    #[test]
    fn several_writes_mark_a_scope_once_and_running_it_cleans_it() {
        let mut rt = Runtime::new();
        let a = rt.signal(0);
        let scope = rt.create_scope();
        rt.run(scope, |rt| a.get(rt) + a.get(rt));
        for value in 1..=5 {
            a.set(&mut rt, value);
        }
        assert_eq!(rt.take_dirty(), [scope]);
        assert!(rt.is_dirty(scope), "taking the list does not clean the scope");
        rt.run(scope, |rt| a.get(rt));
        assert!(!rt.is_dirty(scope));
        a.set(&mut rt, 6);
        assert_eq!(rt.take_dirty(), [scope]);
    }

    #[test]
    fn a_rerun_drops_subscriptions_it_did_not_renew() {
        let mut rt = Runtime::new();
        let (flag, a, b) = (rt.signal(true), rt.signal(1), rt.signal(2));
        let scope = rt.create_scope();
        let body = |rt: &mut Runtime| if flag.get(rt) { a.get(rt) } else { b.get(rt) };
        assert_eq!(rt.run(scope, body), 1);
        b.set(&mut rt, 20);
        assert!(!rt.is_dirty(scope), "b was not read");
        flag.set(&mut rt, false);
        assert_eq!(rt.run(scope, body), 20);
        a.set(&mut rt, 10);
        assert!(!rt.is_dirty(scope), "a is no longer read");
        b.set(&mut rt, 21);
        assert!(rt.is_dirty(scope));
    }

    #[test]
    fn a_read_belongs_to_the_innermost_running_scope() {
        let mut rt = Runtime::new();
        let (outer_value, inner_value) = (rt.signal(1), rt.signal(2));
        let (outer, inner) = (rt.create_scope(), rt.create_scope());
        rt.run(outer, |rt| {
            outer_value.get(rt);
            rt.run(inner, |rt| inner_value.get(rt));
        });
        inner_value.set(&mut rt, 3);
        assert_eq!(rt.take_dirty(), [inner]);
        outer_value.set(&mut rt, 4);
        assert_eq!(rt.take_dirty(), [outer]);
    }

    #[test]
    fn reads_outside_a_scope_and_peeks_do_not_subscribe() {
        let mut rt = Runtime::new();
        let a = rt.signal(1);
        assert_eq!(a.get(&mut rt), 1);
        let scope = rt.create_scope();
        rt.run(scope, |rt| a.peek(rt));
        a.set(&mut rt, 2);
        assert!(rt.take_dirty().is_empty());
    }

    #[test]
    fn a_disposed_signal_is_dead_even_after_its_slot_is_reused() {
        let mut rt = Runtime::new();
        let old = rt.signal(1);
        rt.dispose(old);
        assert!(!old.is_alive(&rt));
        let new = rt.signal(2);
        assert!(new.is_alive(&rt) && !old.is_alive(&rt));
        assert_eq!((new.peek(&rt), rt.sources()), (2, 1));
    }

    #[test]
    #[should_panic(expected = "disposed")]
    fn reading_a_disposed_signal_panics() {
        let mut rt = Runtime::new();
        let gone = rt.signal(1);
        rt.dispose(gone);
        gone.peek(&rt);
    }

    #[test]
    fn a_disposed_scope_is_never_marked_again() {
        let mut rt = Runtime::new();
        let a = rt.signal(1);
        let scope = rt.create_scope();
        rt.run(scope, |rt| a.get(rt));
        rt.dispose_scope(scope);
        a.set(&mut rt, 2);
        assert!(rt.take_dirty().is_empty());
        // A new scope may reuse the slot without inheriting anything.
        let reused = rt.create_scope();
        assert_ne!(reused, scope);
        a.set(&mut rt, 3);
        assert!(!rt.is_dirty(reused));
    }

    #[test]
    fn a_selector_marks_only_the_old_and_the_new_key() {
        let mut rt = Runtime::new();
        let hovered = rt.selector::<u32>(None);
        let cells: Vec<ScopeId> = (0..5).map(|_| rt.create_scope()).collect();
        for (key, &scope) in cells.iter().enumerate() {
            assert!(!rt.run(scope, |rt| hovered.is(rt, key as u32)));
        }

        assert!(hovered.set(&mut rt, Some(1)));
        assert_eq!(rt.take_dirty(), [cells[1]]);
        assert!(rt.run(cells[1], |rt| hovered.is(rt, 1)));

        hovered.set(&mut rt, Some(3));
        assert_eq!(rt.take_dirty(), [cells[1], cells[3]]);
        assert!(
            !hovered.set(&mut rt, Some(3)),
            "selecting the selected key does nothing"
        );
        assert_eq!(hovered.peek(&rt), Some(3));

        // A key nobody asked about, then nothing at all.
        rt.run(cells[1], |rt| hovered.is(rt, 1));
        rt.run(cells[3], |rt| hovered.is(rt, 3));
        hovered.set(&mut rt, Some(99));
        assert_eq!(rt.take_dirty(), [cells[3]]);
        hovered.set(&mut rt, None);
        assert!(rt.take_dirty().is_empty());
    }

    #[test]
    fn one_scope_may_ask_a_selector_about_many_keys() {
        let mut rt = Runtime::new();
        let hovered = rt.selector::<u32>(None);
        let root = rt.create_scope();
        let body = |rt: &mut Runtime| (0..100).filter(|key| hovered.is(rt, *key)).count();
        assert_eq!(rt.run(root, body), 0);
        hovered.set(&mut rt, Some(42));
        assert_eq!(rt.take_dirty(), [root]);
        assert_eq!(rt.run(root, body), 1);
        // After a run that asks about nothing, the scope hears nothing.
        rt.run(root, |_| ());
        hovered.set(&mut rt, Some(7));
        assert!(rt.take_dirty().is_empty());
    }

    /// Subscriptions held across all scopes.
    fn subscriptions(rt: &Runtime) -> usize {
        rt.scopes.iter().map(|s| s.reads.len()).sum()
    }

    #[test]
    fn a_rerun_that_reads_the_same_things_changes_no_subscription() {
        let mut rt = Runtime::new();
        let signals: Vec<Signal<u32>> = (0..50).map(|i| rt.signal(i)).collect();
        let hovered = rt.selector::<u32>(None);
        let scope = rt.create_scope();
        let body = |rt: &mut Runtime| {
            signals
                .iter()
                .enumerate()
                .map(|(key, s)| s.get(rt) + hovered.is(rt, key as u32) as u32)
                .sum::<u32>()
        };
        rt.run(scope, body);
        let before = rt.scopes[scope.index as usize].reads.clone();
        assert_eq!(before.len(), 100);
        for _ in 0..3 {
            rt.run(scope, body);
        }
        assert_eq!(rt.scopes[scope.index as usize].reads, before);
        assert_eq!(subscriptions(&rt), 100, "no subscription was added or left behind");
        // Still subscribed exactly once to each.
        signals[7].set(&mut rt, 700);
        assert_eq!(rt.take_dirty(), [scope]);
        rt.run(scope, body);
        hovered.set(&mut rt, Some(49));
        assert_eq!(rt.take_dirty(), [scope]);
    }

    #[test]
    fn a_rerun_that_diverges_midway_ends_subscribed_to_exactly_what_it_read() {
        let mut rt = Runtime::new();
        let (a, b, c, d) = (rt.signal(1), rt.signal(2), rt.signal(3), rt.signal(4));
        let which = rt.selector::<u32>(None);
        let scope = rt.create_scope();
        rt.run(scope, |rt| {
            (a.get(rt), b.get(rt), which.is(rt, 1), which.is(rt, 2), c.get(rt))
        });
        // Same start, then different reads, a different key, and fewer reads.
        rt.run(scope, |rt| (a.get(rt), d.get(rt), which.is(rt, 3)));

        for (signal, expected) in [(b, false), (c, false), (a, true), (d, true)] {
            signal.set(&mut rt, 100);
            assert_eq!(rt.is_dirty(scope), expected);
            rt.run(scope, |rt| (a.get(rt), d.get(rt), which.is(rt, 3)));
        }
        which.set(&mut rt, Some(1));
        which.set(&mut rt, Some(2));
        assert!(!rt.is_dirty(scope), "keys 1 and 2 are no longer asked about");
        which.set(&mut rt, Some(3));
        assert!(rt.is_dirty(scope));

        // A run that reads nothing leaves the scope subscribed to nothing.
        rt.run(scope, |_| ());
        a.set(&mut rt, 5);
        which.set(&mut rt, None);
        assert!(!rt.is_dirty(scope));
    }

    #[test]
    fn a_reused_slot_is_not_mistaken_for_the_signal_read_last_time() {
        let mut rt = Runtime::new();
        let old = rt.signal(1);
        let scope = rt.create_scope();
        rt.run(scope, |rt| old.get(rt));
        rt.dispose(old);
        let new = rt.signal(2);
        assert_eq!(rt.run(scope, |rt| new.get(rt)), 2);
        new.set(&mut rt, 3);
        assert!(
            rt.is_dirty(scope),
            "the scope subscribed to the new signal in the reused slot"
        );
    }

    #[test]
    fn two_scopes_reading_one_selector_do_not_disturb_each_other() {
        let mut rt = Runtime::new();
        let which = rt.selector::<u32>(None);
        let (first, second) = (rt.create_scope(), rt.create_scope());
        rt.run(first, |rt| (which.is(rt, 1), which.is(rt, 2)));
        rt.run(second, |rt| (which.is(rt, 2), which.is(rt, 3)));
        rt.run(first, |rt| which.is(rt, 9));
        which.set(&mut rt, Some(2));
        assert_eq!(rt.take_dirty(), [second]);
        rt.dispose_scope(second);
        rt.run(first, |rt| which.is(rt, 2));
        which.set(&mut rt, Some(3));
        assert_eq!(rt.take_dirty(), [first]);
    }

    #[test]
    fn reads_inserted_or_removed_in_the_middle_keep_the_rest_subscribed() {
        let mut rt = Runtime::new();
        let signals: Vec<Signal<u32>> = (0..200).map(|i| rt.signal(i)).collect();
        let scope = rt.create_scope();
        let read = |rt: &mut Runtime, skip: std::ops::Range<usize>| {
            for (i, s) in signals.iter().enumerate() {
                if !skip.contains(&i) {
                    s.get(rt);
                }
            }
        };
        let check = |rt: &mut Runtime, skip: std::ops::Range<usize>| {
            for (i, s) in signals.iter().enumerate() {
                s.set(rt, s.peek(rt) + 1);
                assert_eq!(
                    rt.is_dirty(scope),
                    !skip.contains(&i),
                    "signal {i} with {skip:?} skipped"
                );
                rt.run(scope, |rt| read(rt, skip.clone()));
            }
        };
        rt.run(scope, |rt| read(rt, 0..0));
        // Remove a run of reads near the start, then put them back.
        rt.run(scope, |rt| read(rt, 3..40));
        check(&mut rt, 3..40);
        rt.run(scope, |rt| read(rt, 0..0));
        check(&mut rt, 0..0);
        assert_eq!(subscriptions(&rt), 200);
        // Remove more than the look-ahead reaches: still correct, just slower.
        rt.run(scope, |rt| read(rt, 10..150));
        check(&mut rt, 10..150);
        assert_eq!(subscriptions(&rt), 60);
    }
}
