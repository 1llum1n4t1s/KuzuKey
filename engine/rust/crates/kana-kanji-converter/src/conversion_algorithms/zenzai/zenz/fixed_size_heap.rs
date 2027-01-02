use super::heap::{Heap, HeapOrd};

#[derive(Clone, Debug)]
pub struct FixedSizeHeap<T: HeapOrd> {
    size: isize,
    heap: Heap<T>,
}

impl<T: HeapOrd> FixedSizeHeap<T> {
    #[must_use]
    pub fn new(size: isize) -> Self {
        Self {
            size,
            heap: Heap::new(),
        }
    }

    pub fn remove_max(&mut self) {
        self.heap.remove_max();
    }

    pub fn remove_min(&mut self) {
        self.heap.remove_min();
    }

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

    #[must_use]
    pub fn unordered(&self) -> &[T] {
        self.heap.unordered()
    }

    #[must_use]
    pub fn max(&self) -> Option<&T> {
        self.heap.max()
    }

    #[must_use]
    pub fn min(&self) -> Option<&T> {
        self.heap.min()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }
}
