//! `ArrayUtils.swift`: Sequence / Collection の拡張。
//!
//! Swift の `Set` は順序を持たないので `HashSet` で返す（要素の順序は元と同じく不定）。

use std::collections::HashSet;
use std::hash::Hash;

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
