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

use std::any::Any;
use std::collections::HashMap;
use std::hash::Hash;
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

/// What the arena stores per slot, with the value's type erased.
trait Source: Any {
    /// Forgets `scope` as a subscriber.
    fn unsubscribe(&mut self, scope: ScopeId);
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

struct SignalState<T> {
    value: T,
    subscribers: Vec<ScopeId>,
}

impl<T: 'static> Source for SignalState<T> {
    fn unsubscribe(&mut self, scope: ScopeId) {
        if let Some(at) = self.subscribers.iter().position(|s| *s == scope) {
            self.subscribers.swap_remove(at);
        }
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
    subscribers: HashMap<K, Vec<ScopeId>>,
    /// The keys each scope asked about, so it can be unsubscribed without
    /// searching every key.
    keys_of: HashMap<ScopeId, Vec<K>>,
}

impl<K: Copy + Eq + Hash + 'static> Source for SelectorState<K> {
    fn unsubscribe(&mut self, scope: ScopeId) {
        for key in self.keys_of.remove(&scope).unwrap_or_default() {
            if let Some(scopes) = self.subscribers.get_mut(&key) {
                scopes.retain(|s| *s != scope);
                if scopes.is_empty() {
                    self.subscribers.remove(&key);
                }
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
    /// Arena slots this scope subscribed to during its last run.
    sources: Vec<u32>,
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

    pub fn selector<K: Copy + Eq + Hash + 'static>(&mut self, selected: Option<K>) -> Selector<K> {
        let state = SelectorState {
            selected,
            subscribers: HashMap::new(),
            keys_of: HashMap::new(),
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
                    sources: Vec::new(),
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

    fn unsubscribe_all(&mut self, scope: ScopeId) {
        let sources = std::mem::take(&mut self.scopes[scope.index as usize].sources);
        for index in &sources {
            if let Some(source) = self.slots[*index as usize].source.as_deref_mut() {
                source.unsubscribe(scope);
            }
        }
        // Keep the allocation for the next run.
        let state = &mut self.scopes[scope.index as usize];
        state.sources = sources;
        state.sources.clear();
    }

    /// Frees a scope: it is unsubscribed from everything and never marked
    /// dirty again.
    pub fn dispose_scope(&mut self, scope: ScopeId) {
        if !self.scope_is_current(scope) {
            return;
        }
        self.unsubscribe_all(scope);
        let state = &mut self.scopes[scope.index as usize];
        state.alive = false;
        state.dirty = false;
        state.generation += 1;
        self.free_scopes.push(scope.index);
    }

    /// Runs `body` as `scope`: the scope's subscriptions are replaced by what
    /// `body` reads, and it is no longer dirty. Runs may nest; a read belongs
    /// to the innermost running scope only.
    pub fn run<R>(&mut self, scope: ScopeId, body: impl FnOnce(&mut Runtime) -> R) -> R {
        assert!(self.scope_is_current(scope), "ran a disposed scope");
        self.unsubscribe_all(scope);
        self.scopes[scope.index as usize].dirty = false;
        self.running.push(scope);
        let result = body(self);
        self.running.pop();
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
        let state: &mut SignalState<T> = rt.source_mut(self.index, self.generation).expect(DISPOSED);
        // A scope often reads a signal twice in a row; subscribing twice
        // would be harmless but wasteful.
        if state.subscribers.last() != Some(&reader) {
            state.subscribers.push(reader);
            rt.scopes[reader.index as usize].sources.push(self.index);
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

impl<K: Copy + Eq + Hash + 'static> Selector<K> {
    /// Whether `key` is the selected one. Subscribes the running scope to
    /// that answer: it is marked dirty when `key` becomes or stops being
    /// selected, and not when the selection moves between other keys.
    pub fn is(self, rt: &mut Runtime, key: K) -> bool {
        let reader = rt.reader();
        let state: &mut SelectorState<K> = rt.source_mut(self.index, self.generation).expect(DISPOSED);
        let selected = state.selected == Some(key);
        if let Some(reader) = reader {
            let scopes = state.subscribers.entry(key).or_default();
            if scopes.last() != Some(&reader) {
                scopes.push(reader);
                let keys = state.keys_of.entry(reader).or_default();
                let first = keys.is_empty();
                keys.push(key);
                if first {
                    rt.scopes[reader.index as usize].sources.push(self.index);
                }
            }
        }
        selected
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
            for &scope in state.subscribers.get(&affected).map_or(&[][..], Vec::as_slice) {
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
}
