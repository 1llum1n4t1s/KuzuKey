//! `ArrayUtils.swift`: Sequence / Collection の拡張。
//!
//! Swift の `Set` は順序を持たないので `HashSet` で返す（要素の順序は元と同じく不定）。

use std::collections::HashSet;
use std::hash::Hash;
use std::iter::Chain;

/// `Sequence.chained(_:)`: 自分の要素のあとに、渡した列の要素を続ける。
pub fn chained<A, B>(first: A, second: B) -> Chain<A::IntoIter, B::IntoIter>
where
    A: IntoIterator,
    B: IntoIterator<Item = A::Item>,
{
    first.into_iter().chain(second)
}

/// `Collection.mapSet(transform:)`
///
/// 元は `set.update(with:)` なので、等しい要素が既にあれば後から来た要素で置き換える。
pub fn map_set<I, T, F>(items: I, mut transform: F) -> HashSet<T>
where
    I: IntoIterator,
    T: Eq + Hash,
    F: FnMut(I::Item) -> T,
{
    let mut set = HashSet::new();
    for item in items {
        set.replace(transform(item));
    }
    set
}

/// `Collection.flatMapSet(transform:)`
pub fn flat_map_set<I, S, F>(items: I, mut transform: F) -> HashSet<S::Item>
where
    I: IntoIterator,
    S: IntoIterator,
    S::Item: Eq + Hash,
    F: FnMut(I::Item) -> S,
{
    let mut set = HashSet::new();
    for item in items {
        set.extend(transform(item));
    }
    set
}

/// `Collection.compactMapSet(transform:)`
///
/// `map_set` と同じく、等しい要素は後から来たもので置き換える。
pub fn compact_map_set<I, T, F>(items: I, mut transform: F) -> HashSet<T>
where
    I: IntoIterator,
    T: Eq + Hash,
    F: FnMut(I::Item) -> Option<T>,
{
    let mut set = HashSet::new();
    for item in items {
        if let Some(value) = transform(item) {
            set.replace(value);
        }
    }
    set
}

/// `MutableCollection.mutatingForEach(transform:)`: 各要素を `inout` で渡す。
pub fn mutating_for_each<T, F>(items: &mut [T], mut transform: F)
where
    F: FnMut(&mut T),
{
    for item in items {
        transform(item);
    }
}

/// `Collection.suffix(while:)`: 末尾から、条件を満たす間だけ続く部分列を返す。
#[must_use]
pub fn suffix_while<T, F>(items: &[T], mut condition: F) -> &[T]
where
    F: FnMut(&T) -> bool,
{
    let mut left = items.len();
    while left != 0 && items.get(left - 1).is_some_and(&mut condition) {
        left -= 1;
    }
    items.get(left..).unwrap_or_default()
}

/// `Collection.hasPrefix(_:)`
#[must_use]
pub fn has_prefix<T: PartialEq>(items: &[T], prefix: &[T]) -> bool {
    if items.len() < prefix.len() {
        return false;
    }
    items.iter().zip(prefix).all(|(u, v)| u == v)
}

/// `Collection.hasSuffix(_:)`
#[must_use]
pub fn has_suffix<T: PartialEq>(items: &[T], suffix: &[T]) -> bool {
    if items.len() < suffix.len() {
        return false;
    }
    let count = suffix.len();
    suffix
        .iter()
        .enumerate()
        .all(|(i, value)| items.get(items.len() - count + i) == Some(value))
}

/// `Collection.commonPrefix(with:)`: 先頭から等しい間の要素。
#[must_use]
pub fn common_prefix<T: PartialEq + Clone>(items: &[T], other: &[T]) -> Vec<T> {
    let mut prefix = Vec::new();
    for (value, other_value) in items.iter().zip(other) {
        if value == other_value {
            prefix.push(value.clone());
        } else {
            break;
        }
    }
    prefix
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chained_concatenates() {
        let v: Vec<i32> = chained(vec![1, 2], [3, 4]).collect();
        assert_eq!(v, [1, 2, 3, 4]);
        let empty: Vec<i32> = chained(Vec::<i32>::new(), Vec::new()).collect();
        assert!(empty.is_empty());
    }

    #[test]
    fn map_set_dedups() {
        let s = map_set([1, 2, 3, 4], |x| x % 2);
        assert_eq!(s, HashSet::from([0, 1]));
        assert!(map_set(Vec::<i32>::new(), |x| x).is_empty());
    }

    /// 等しいが区別できる要素（比較は先頭の数だけ）。
    #[derive(Debug)]
    struct Key(i32, &'static str);
    impl PartialEq for Key {
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    impl Eq for Key {}
    impl std::hash::Hash for Key {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.hash(state);
        }
    }

    #[test]
    fn map_set_replaces_with_later_equal_element() {
        // `set.update(with:)` は、等しい要素があれば新しい要素で置き換える。
        let s = map_set([(1, "first"), (1, "second")], |(n, tag)| Key(n, tag));
        assert_eq!(s.len(), 1);
        assert_eq!(s.iter().next().map(|k| k.1), Some("second"));
        let c = compact_map_set([(1, "first"), (1, "second")], |(n, tag)| Some(Key(n, tag)));
        assert_eq!(c.iter().next().map(|k| k.1), Some("second"));
    }

    #[test]
    fn flat_map_set_unions() {
        let s = flat_map_set(["ab", "bc"], |x| x.chars());
        assert_eq!(s, HashSet::from(['a', 'b', 'c']));
    }

    #[test]
    fn compact_map_set_skips_none() {
        let s = compact_map_set(["1", "x", "2", "1"], |x| x.parse::<i32>().ok());
        assert_eq!(s, HashSet::from([1, 2]));
    }

    #[test]
    fn mutating_for_each_updates_in_place() {
        let mut v = [1, 2, 3];
        mutating_for_each(&mut v, |x| *x *= 10);
        assert_eq!(v, [10, 20, 30]);
    }

    #[test]
    fn suffix_while_boundaries() {
        let v = [1, 2, 3, 4, 5];
        assert_eq!(suffix_while(&v, |x| *x > 3), [4, 5]);
        assert_eq!(suffix_while(&v, |x| *x > 0), v);
        assert!(suffix_while(&v, |x| *x > 5).is_empty());
        assert!(suffix_while(&Vec::<i32>::new(), |_| true).is_empty());
        // 条件は末尾から見て最初に外れた所で止まる（途中の要素が満たしても続かない）。
        assert_eq!(suffix_while(&[5, 1, 5, 5], |x| *x == 5), [5, 5]);
    }

    #[test]
    fn has_prefix_and_suffix() {
        let v = [1, 2, 3];
        assert!(has_prefix(&v, &[1, 2]));
        assert!(has_prefix(&v, &[]));
        assert!(has_prefix(&v, &v));
        assert!(!has_prefix(&v, &[2]));
        assert!(!has_prefix(&v, &[1, 2, 3, 4]));
        assert!(has_suffix(&v, &[2, 3]));
        assert!(has_suffix(&v, &[]));
        assert!(has_suffix(&v, &v));
        assert!(!has_suffix(&v, &[2]));
        assert!(!has_suffix(&v, &[0, 1, 2, 3]));
        assert!(has_prefix(&Vec::<i32>::new(), &[]));
        assert!(has_suffix(&Vec::<i32>::new(), &[]));
    }

    #[test]
    fn common_prefix_stops_at_first_difference() {
        assert_eq!(common_prefix(&[1, 2, 3], &[1, 2, 9, 3]), [1, 2]);
        assert_eq!(common_prefix(&[1, 2, 3], &[1, 2, 3, 4]), [1, 2, 3]);
        assert_eq!(common_prefix(&[1, 2, 3, 4], &[1, 2]), [1, 2]);
        assert!(common_prefix(&[1], &[2]).is_empty());
        assert!(common_prefix(&[], &[1]).is_empty());
    }
}
