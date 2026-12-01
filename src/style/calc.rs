//! `calc()` values for [`TaffyTree`](crate::TaffyTree)

use crate::style::CalcHandle;
use crate::util::sys::{Box, Vec};

/// A cloneable `calc()` closure, so that [`TaffyTree`](crate::TaffyTree) stays `Clone`
pub(crate) trait CalcFn: FnMut(f32) -> f32 + 'static {
    /// Clones the closure into a new box
    fn clone_box(&self) -> Box<dyn CalcFn>;
}

impl<F: FnMut(f32) -> f32 + Clone + 'static> CalcFn for F {
    fn clone_box(&self) -> Box<dyn CalcFn> {
        Box::new(self.clone())
    }
}

impl Clone for Box<dyn CalcFn> {
    fn clone(&self) -> Self {
        (**self).clone_box()
    }
}

/// The generation bits a handle keeps (it has 61: 32 for the slot index and 28 for the generation)
const GENERATION_MASK: u32 = (1 << 28) - 1;

/// One slot of a [`CalcStore`]
#[derive(Clone)]
struct CalcSlot {
    /// Bumped when the slot is emptied, so old handles stop matching
    generation: u32,
    /// The closure, if the slot holds one
    calc: Option<Box<dyn CalcFn>>,
}

/// The `calc()` closures of a [`TaffyTree`](crate::TaffyTree)
#[derive(Clone, Default)]
pub(crate) struct CalcStore {
    /// The slots
    slots: Vec<CalcSlot>,
    /// Empty slots, to be reused
    free: Vec<u32>,
}

impl core::fmt::Debug for CalcStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let len = self.slots.len() - self.free.len();
        f.debug_struct("CalcStore").field("len", &len).finish_non_exhaustive()
    }
}

impl CalcStore {
    /// Stores a closure and returns its handle
    pub(crate) fn insert(&mut self, calc: Box<dyn CalcFn>) -> CalcHandle {
        let index = match self.free.pop() {
            Some(index) => index,
            None => {
                self.slots.push(CalcSlot { generation: 1, calc: None });
                (self.slots.len() - 1) as u32
            }
        };
        let slot = &mut self.slots[index as usize];
        slot.calc = Some(calc);
        // Past the 3 tag bits; the generation is never 0, so neither is the handle
        let key = (u64::from(slot.generation) << 32) | u64::from(index);
        CalcHandle::from_bits(key << 3)
    }

    /// Removes a closure, and returns whether the store held it
    pub(crate) fn remove(&mut self, handle: CalcHandle) -> bool {
        let Some(index) = self.index_of(handle) else { return false };
        let slot = &mut self.slots[index];
        slot.calc = None;
        slot.generation = (slot.generation % GENERATION_MASK) + 1;
        self.free.push(index as u32);
        true
    }

    /// Resolves a handle against `basis` (0 if the store doesn't hold it)
    pub(crate) fn resolve(&mut self, handle: CalcHandle, basis: f32) -> f32 {
        match self.index_of(handle).and_then(|index| self.slots[index].calc.as_mut()) {
            Some(calc) => calc(basis),
            None => 0.0,
        }
    }

    /// Empties the store
    pub(crate) fn clear(&mut self) {
        self.slots.clear();
        self.free.clear();
    }

    /// The slot a handle refers to, if it still holds the handle's closure
    fn index_of(&self, handle: CalcHandle) -> Option<usize> {
        let key = handle.to_bits() >> 3;
        let index = (key & u64::from(u32::MAX)) as usize;
        let generation = (key >> 32) as u32;
        self.slots.get(index).filter(|slot| slot.generation == generation && slot.calc.is_some()).map(|_| index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_handles_stop_resolving() {
        let mut store = CalcStore::default();
        let a = store.insert(Box::new(|basis| basis * 0.5));
        assert_eq!(store.resolve(a, 100.0), 50.0);
        assert!(store.remove(a));
        assert!(!store.remove(a));
        assert_eq!(store.resolve(a, 100.0), 0.0);
        let b = store.insert(Box::new(|_| 7.0));
        assert_ne!(a, b);
        assert_eq!(store.resolve(a, 100.0), 0.0);
        assert_eq!(store.resolve(b, 100.0), 7.0);
        assert_eq!(b.to_bits() & 0b111, 0);
        store.clear();
        assert_eq!(store.resolve(b, 100.0), 0.0);
    }

    #[test]
    fn clones_keep_their_closures() {
        let mut store = CalcStore::default();
        let a = store.insert(Box::new(|basis| basis * 0.5));
        let mut copy = store.clone();
        store.remove(a);
        assert_eq!(copy.resolve(a, 100.0), 50.0);
    }
}
