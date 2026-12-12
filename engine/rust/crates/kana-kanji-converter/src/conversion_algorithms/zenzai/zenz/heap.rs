//! swift-collections 1.7.7 の `HeapModule.Heap`（min-max ヒープ）の手移植。
//!
//! 元: <https://github.com/apple/swift-collections/blob/1.7.7/Sources/HeapModule/> の `Heap.swift`・`Heap+UnsafeHandle.swift`・`_HeapNode.swift`
//! Copyright (c) 2021 - 2026 Apple Inc. and the Swift project authors.
//! Licensed under Apache License v2.0 with Runtime Library Exception
//! （<https://swift.org/LICENSE.txt>）。SPDX-License-Identifier: Apache-2.0 WITH Swift-exception
//!
//! 同点の選び方（`minValue` は同値なら a、`maxValue` は同値なら b）と `unordered` の並びを元と同じにする。
//! 比較は Swift の `Comparable` と同じく `<` だけから作る（`a > b` は `b < a`、`a >= b` は `!(a < b)`）。
//! 元は未初期化の穴と「持ち運ぶ値」を別に持つが、ここでは持ち運ぶ値を配列の `node` の位置に置いたまま交換して動かす（結果は同じ）。

use super::super::super::trap::unwrap_or_trap;

/// Swift の `Comparable`（`<` だけを要求する）。
pub trait HeapOrd {
    /// `self < other`
    fn lt(&self, other: &Self) -> bool;
}

macro_rules! impl_heap_ord_for_primitive {
    ($($ty:ty),*) => {
        $(impl HeapOrd for $ty {
            fn lt(&self, other: &Self) -> bool {
                self < other
            }
        })*
    };
}

impl_heap_ord_for_primitive!(isize, i64, i32, usize, u64, u32, f32, f64);

/// `a > b`（Swift の既定実装）
fn gt<T: HeapOrd>(a: &T, b: &T) -> bool {
    b.lt(a)
}

/// `a >= b`（Swift の既定実装）
fn ge<T: HeapOrd>(a: &T, b: &T) -> bool {
    !a.lt(b)
}

/// `Swift.max(x, y)`（同値なら後ろの y）
pub(crate) fn swift_max<'a, T: HeapOrd>(x: &'a T, y: &'a T) -> &'a T {
    if ge(y, x) { y } else { x }
}

/// `_HeapNode.level(forOffset:)`
fn level_for_offset(offset: usize) -> u32 {
    (offset + 1).ilog2()
}

fn is_min_level(level: u32) -> bool {
    level & 1 == 0
}

fn at<T>(buffer: &[T], offset: usize) -> &T {
    super::super::super::trap::at_ref(buffer, offset)
}

/// `Heap<Element>`
#[derive(Clone, Debug)]
pub struct Heap<T: HeapOrd> {
    storage: Vec<T>,
}

impl<T: HeapOrd> Default for Heap<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: HeapOrd> Heap<T> {
    /// `init()`
    #[must_use]
    pub fn new() -> Self {
        Self {
            storage: Vec::new(),
        }
    }

    /// `isEmpty`
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.storage.is_empty()
    }

    /// `count`
    #[must_use]
    pub fn len(&self) -> usize {
        self.storage.len()
    }

    /// `unordered`（内部配列の並び）
    #[must_use]
    pub fn unordered(&self) -> &[T] {
        &self.storage
    }

    /// `insert(_:)`
    pub fn insert(&mut self, element: T) {
        self.storage.push(element);
        let last = self.storage.len() - 1;
        bubble_up(&mut self.storage, last);
    }

    /// `min`
    #[must_use]
    pub fn min(&self) -> Option<&T> {
        self.storage.first()
    }

    /// `max`
    #[must_use]
    pub fn max(&self) -> Option<&T> {
        if self.storage.len() > 2 {
            Some(swift_max(at(&self.storage, 1), at(&self.storage, 2)))
        } else {
            self.storage.last()
        }
    }

    /// `popMin()`
    pub fn pop_min(&mut self) -> Option<T> {
        let mut removed = self.storage.pop()?;
        if !self.storage.is_empty() {
            // `handle.swapAt(minNode, with: &removed)` の後、`removed` が元の最小値、根に持ち運ぶ値が入る
            std::mem::swap(
                super::super::super::trap::at_mut(&mut self.storage, 0),
                &mut removed,
            );
            trickle_down_min(&mut self.storage, 0);
        }
        Some(removed)
    }

    /// `popMax()`
    pub fn pop_max(&mut self) -> Option<T> {
        if self.storage.len() <= 2 {
            return self.storage.pop();
        }
        let mut removed = unwrap_or_trap(self.storage.pop());
        if self.storage.len() == 2 {
            if gt(at(&self.storage, 1), &removed) {
                std::mem::swap(
                    super::super::super::trap::at_mut(&mut self.storage, 1),
                    &mut removed,
                );
            }
        } else {
            let max_node = max_value(&self.storage, 1, 2);
            std::mem::swap(
                super::super::super::trap::at_mut(&mut self.storage, max_node),
                &mut removed,
            );
            trickle_down_max(&mut self.storage, max_node);
        }
        Some(removed)
    }

    /// `removeMin()`（空なら停止）
    pub fn remove_min(&mut self) -> T {
        // INFALLIBLE: 元の `popMin()!`。空なら Swift も停止する。
        unwrap_or_trap(self.pop_min())
    }

    /// `removeMax()`（空なら停止）
    pub fn remove_max(&mut self) -> T {
        // INFALLIBLE: 元の `popMax()!`。空なら Swift も停止する。
        unwrap_or_trap(self.pop_max())
    }

    /// `replaceMin(with:)`（空なら停止）
    pub fn replace_min(&mut self, replacement: T) -> T {
        assert!(!self.is_empty(), "No element to replace");
        let mut removed = replacement;
        std::mem::swap(
            super::super::super::trap::at_mut(&mut self.storage, 0),
            &mut removed,
        );
        trickle_down_min(&mut self.storage, 0);
        removed
    }

    /// `replaceMax(with:)`（空なら停止）
    pub fn replace_max(&mut self, replacement: T) -> T {
        assert!(!self.is_empty(), "No element to replace");
        let mut removed = replacement;
        match self.storage.len() {
            1 => std::mem::swap(
                super::super::super::trap::at_mut(&mut self.storage, 0),
                &mut removed,
            ),
            2 => {
                std::mem::swap(
                    super::super::super::trap::at_mut(&mut self.storage, 1),
                    &mut removed,
                );
                bubble_up(&mut self.storage, 1);
            }
            _ => {
                let max_node = max_value(&self.storage, 1, 2);
                std::mem::swap(
                    super::super::super::trap::at_mut(&mut self.storage, max_node),
                    &mut removed,
                );
                bubble_up(&mut self.storage, max_node);
                trickle_down_max(&mut self.storage, max_node);
            }
        }
        removed
    }
}

/// `minValue(a, b)`（同値なら a）
fn min_value<T: HeapOrd>(buffer: &[T], a: usize, b: usize) -> usize {
    if at(buffer, b).lt(at(buffer, a)) {
        b
    } else {
        a
    }
}

/// `maxValue(a, b)`（同値なら b）
fn max_value<T: HeapOrd>(buffer: &[T], a: usize, b: usize) -> usize {
    if ge(at(buffer, b), at(buffer, a)) {
        b
    } else {
        a
    }
}

fn parent(offset: usize) -> usize {
    (offset - 1) / 2
}

fn grand_parent(offset: usize) -> Option<usize> {
    if offset > 2 {
        Some((offset - 3) / 4)
    } else {
        None
    }
}

fn first_grandchild(offset: usize) -> usize {
    offset * 4 + 3
}

fn bubble_up<T: HeapOrd>(buffer: &mut [T], start: usize) {
    if start == 0 {
        return;
    }
    let mut node = start;
    let parent_node = parent(node);
    let min_level = is_min_level(level_for_offset(node));
    if (min_level && gt(at(buffer, node), at(buffer, parent_node)))
        || (!min_level && at(buffer, node).lt(at(buffer, parent_node)))
    {
        buffer.swap(node, parent_node);
        node = parent_node;
    }
    if is_min_level(level_for_offset(node)) {
        while let Some(grandparent) = grand_parent(node) {
            if !at(buffer, node).lt(at(buffer, grandparent)) {
                break;
            }
            buffer.swap(node, grandparent);
            node = grandparent;
        }
    } else {
        while let Some(grandparent) = grand_parent(node) {
            if !gt(at(buffer, node), at(buffer, grandparent)) {
                break;
            }
            buffer.swap(node, grandparent);
            node = grandparent;
        }
    }
}

/// `trickleDownMin(node)`。持ち運ぶ値は `buffer[start]` にある。
fn trickle_down_min<T: HeapOrd>(buffer: &mut [T], start: usize) {
    let count = buffer.len();
    let mut node = start;
    let mut gc0 = first_grandchild(node);
    while gc0 + 3 < count {
        let min_a = min_value(buffer, gc0, gc0 + 1);
        let min_b = min_value(buffer, gc0 + 2, gc0 + 3);
        let min = min_value(buffer, min_a, min_b);
        if !at(buffer, min).lt(at(buffer, node)) {
            return;
        }
        buffer.swap(node, min);
        node = min;
        gc0 = first_grandchild(node);
        let parent_node = parent(min);
        if at(buffer, parent_node).lt(at(buffer, node)) {
            buffer.swap(parent_node, node);
        }
    }
    let c0 = node * 2 + 1;
    if c0 >= count {
        return;
    }
    let min = min_descendant(buffer, c0, gc0);
    if !at(buffer, min).lt(at(buffer, node)) {
        return;
    }
    buffer.swap(node, min);
    node = min;
    if min < gc0 {
        return;
    }
    let parent_node = parent(min);
    if at(buffer, parent_node).lt(at(buffer, node)) {
        buffer.swap(node, parent_node);
    }
}

fn min_descendant<T: HeapOrd>(buffer: &[T], c0: usize, gc0: usize) -> usize {
    let count = buffer.len();
    if gc0 < count {
        if gc0 + 2 < count {
            return min_value(buffer, min_value(buffer, gc0, gc0 + 1), gc0 + 2);
        }
        let c1 = c0 + 1;
        let m = min_value(buffer, c1, gc0);
        if gc0 + 1 < count {
            return min_value(buffer, m, gc0 + 1);
        }
        return m;
    }
    let c1 = c0 + 1;
    if c1 < count {
        return min_value(buffer, c0, c1);
    }
    c0
}

/// `trickleDownMax(node)`。持ち運ぶ値は `buffer[start]` にある。
fn trickle_down_max<T: HeapOrd>(buffer: &mut [T], start: usize) {
    let count = buffer.len();
    let mut node = start;
    let mut gc0 = first_grandchild(node);
    while gc0 + 3 < count {
        let max_a = max_value(buffer, gc0, gc0 + 1);
        let max_b = max_value(buffer, gc0 + 2, gc0 + 3);
        let max = max_value(buffer, max_a, max_b);
        if !at(buffer, node).lt(at(buffer, max)) {
            return;
        }
        buffer.swap(node, max);
        node = max;
        gc0 = first_grandchild(node);
        let parent_node = parent(max);
        if at(buffer, node).lt(at(buffer, parent_node)) {
            buffer.swap(parent_node, node);
        }
    }
    let c0 = node * 2 + 1;
    if c0 >= count {
        return;
    }
    let max = max_descendant(buffer, c0, gc0);
    if !at(buffer, node).lt(at(buffer, max)) {
        return;
    }
    buffer.swap(node, max);
    node = max;
    if max < gc0 {
        return;
    }
    let parent_node = parent(max);
    if at(buffer, node).lt(at(buffer, parent_node)) {
        buffer.swap(node, parent_node);
    }
}

fn max_descendant<T: HeapOrd>(buffer: &[T], c0: usize, gc0: usize) -> usize {
    let count = buffer.len();
    if gc0 < count {
        if gc0 + 2 < count {
            return max_value(buffer, max_value(buffer, gc0, gc0 + 1), gc0 + 2);
        }
        let c1 = c0 + 1;
        let m = max_value(buffer, c1, gc0);
        if gc0 + 1 < count {
            return max_value(buffer, m, gc0 + 1);
        }
        return m;
    }
    let c1 = c0 + 1;
    if c1 < count {
        return max_value(buffer, c0, c1);
    }
    c0
}
