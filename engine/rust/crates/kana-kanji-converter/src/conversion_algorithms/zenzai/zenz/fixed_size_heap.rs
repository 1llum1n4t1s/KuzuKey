//! `Zenz/FixedSizeHeap.swift`

use super::heap::{Heap, HeapOrd};

/// `FixedSizeHeap<Element>`（上位 `size` 件だけ持つヒープ）
#[derive(Clone, Debug)]
pub struct FixedSizeHeap<T: HeapOrd> {
    size: isize,
    heap: Heap<T>,
}

impl<T: HeapOrd> FixedSizeHeap<T> {
    /// `init(size:)`
    #[must_use]
    pub fn new(size: isize) -> Self {
        Self {
            size,
            heap: Heap::new(),
        }
    }

    /// `removeMax()`
    pub fn remove_max(&mut self) {
        self.heap.remove_max();
    }

    /// `removeMin()`
    pub fn remove_min(&mut self) {
        self.heap.remove_min();
    }

    /// `insertIfPossible(_:)`（件数が上限未満なら入れ、満杯なら最小値より厳密に大きいときだけ最小値と入れ替える）
    pub fn insert_if_possible(&mut self, element: T) -> bool {
        if isize::try_from(self.heap.len()).is_ok_and(|count| count < self.size) {
            self.heap.insert(element);
            true
        } else if self.heap.min().is_some_and(|min| min.lt(&element)) {
            self.heap.replace_min(element);
            true
        } else {
            false
        }
    }

    /// `unordered`
    #[must_use]
    pub fn unordered(&self) -> &[T] {
        self.heap.unordered()
    }

    /// `max`
    #[must_use]
    pub fn max(&self) -> Option<&T> {
        self.heap.max()
    }

    /// `min`
    #[must_use]
    pub fn min(&self) -> Option<&T> {
        self.heap.min()
    }

    /// `isEmpty`
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }
}
