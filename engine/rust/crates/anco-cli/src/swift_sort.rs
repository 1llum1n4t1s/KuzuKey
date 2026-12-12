//! Swift 標準ライブラリの `sort(by:)`（`Sort.swift` の `_stableSortImpl`。run を探して挿入ソートで伸ばし、併合する）。
//!
//! `dict read` の `--sort ruby` の比較関数は狭義弱順序ではない（`$0.ruby < $1.ruby || $0.ruby.count < $1.ruby.count`）ので、
//! 結果はアルゴリズムの手順に依る。`slice::sort_by` では同じ順にならないので、手順をそのまま写す。
#![expect(
    clippy::indexing_slicing,
    reason = "Swift のソートと同じ添字演算。範囲は run と併合の不変条件で保たれる"
)]

use std::ops::Range;

/// `_minimumMergeRunLength`
fn minimum_merge_run_length(count: usize) -> usize {
    const BITS_TO_USE: u32 = 6;
    if count < (1 << BITS_TO_USE) {
        return count;
    }
    // `Int.bitWidth - bitsToUse - c.leadingZeroBitCount`
    let offset = (usize::BITS - BITS_TO_USE) - count.leading_zeros();
    let mask = (1_usize << offset) - 1;
    (count >> offset) + usize::from(count & mask != 0)
}

/// `_insertionSort(within:sortedEnd:by:)`
fn insertion_sort<T>(
    v: &mut [T],
    range: Range<usize>,
    sorted_end: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let mut sorted_end = sorted_end;
    while sorted_end != range.end {
        let mut i = sorted_end;
        loop {
            let j = i - 1;
            if !less(&v[i], &v[j]) {
                break;
            }
            v.swap(i, j);
            i = j;
            if i == range.start {
                break;
            }
        }
        sorted_end += 1;
    }
}

/// `_findNextRun`: (終わり, 降順か)
fn find_next_run<T>(v: &[T], start: usize, less: &mut impl FnMut(&T, &T) -> bool) -> (usize, bool) {
    let mut previous = start;
    let mut current = start + 1;
    if current >= v.len() {
        return (current, false);
    }
    let is_descending = less(&v[current], &v[previous]);
    loop {
        previous = current;
        current += 1;
        if current >= v.len() || is_descending != less(&v[current], &v[previous]) {
            break;
        }
    }
    (current, is_descending)
}

/// `_merge`
fn merge<T: Clone>(
    v: &mut [T],
    low: usize,
    mid: usize,
    high: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let low_count = mid - low;
    let high_count = high - mid;
    if low_count < high_count {
        let buffer: Vec<T> = v[low..mid].to_vec();
        let (mut buffer_low, buffer_high) = (0, low_count);
        let mut src_low = mid;
        let mut dest_low = low;
        while buffer_low < buffer_high && src_low < high {
            if less(&v[src_low], &buffer[buffer_low]) {
                v[dest_low] = v[src_low].clone();
                src_low += 1;
            } else {
                v[dest_low] = buffer[buffer_low].clone();
                buffer_low += 1;
            }
            dest_low += 1;
        }
        for (offset, item) in buffer[buffer_low..buffer_high].iter().enumerate() {
            v[dest_low + offset] = item.clone();
        }
    } else {
        let buffer: Vec<T> = v[mid..high].to_vec();
        let (buffer_low, mut buffer_high) = (0, high_count);
        let mut dest_high = high;
        let mut src_high = mid;
        let mut dest_low = mid;
        while buffer_high > buffer_low && src_high > low {
            dest_high -= 1;
            if less(&buffer[buffer_high - 1], &v[src_high - 1]) {
                src_high -= 1;
                v[dest_high] = v[src_high].clone();
                dest_low -= 1;
            } else {
                buffer_high -= 1;
                v[dest_high] = buffer[buffer_high].clone();
            }
        }
        for (offset, item) in buffer[buffer_low..buffer_high].iter().enumerate() {
            v[dest_low + offset] = item.clone();
        }
    }
}

/// `_mergeRuns(_:at:...)`
fn merge_runs<T: Clone>(
    v: &mut [T],
    runs: &mut Vec<Range<usize>>,
    i: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let low = runs[i - 1].start;
    let middle = runs[i].start;
    let high = runs[i].end;
    merge(v, low, middle, high, less);
    runs[i - 1] = low..high;
    runs.remove(i);
}

/// `_mergeTopRuns`
fn merge_top_runs<T: Clone>(
    v: &mut [T],
    runs: &mut Vec<Range<usize>>,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    while runs.len() > 1 {
        let mut last_index = runs.len() - 1;
        fn count(runs: &[Range<usize>], i: usize) -> usize {
            runs[i].end - runs[i].start
        }
        // 元は「3つ前が後ろの2つの和以下」と「2つ前が後ろの2つの和以下」で、同じ処理になる
        if (last_index >= 3
            && count(runs, last_index - 3)
                <= count(runs, last_index - 2) + count(runs, last_index - 1))
            || (last_index >= 2
                && count(runs, last_index - 2)
                    <= count(runs, last_index - 1) + count(runs, last_index))
        {
            if count(runs, last_index - 2) < count(runs, last_index) {
                last_index -= 1;
            }
        } else if count(runs, last_index - 1) <= count(runs, last_index) {
            // そのまま併合する
        } else {
            break;
        }
        merge_runs(v, runs, last_index, less);
    }
}

/// `sorted(by:)` / `sort(by:)`。`less` は `areInIncreasingOrder`。
pub fn sort_by<T: Clone>(v: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    let count = v.len();
    let minimum_run_length = minimum_merge_run_length(count);
    if count <= minimum_run_length {
        if count > 0 {
            insertion_sort(v, 0..count, 1, &mut less);
        }
        return;
    }
    let mut runs: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    while start < count {
        let (mut end, descending) = find_next_run(v, start, &mut less);
        if descending {
            v[start..end].reverse();
        }
        if end < count && end - start < minimum_run_length {
            let new_end = count.min(start + minimum_run_length);
            insertion_sort(v, start..new_end, end, &mut less);
            end = new_end;
        }
        runs.push(start..end);
        merge_top_runs(v, &mut runs, &mut less);
        start = end;
    }
    while runs.len() > 1 {
        let last = runs.len() - 1;
        merge_runs(v, &mut runs, last, &mut less);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_run_length_follows_swift() {
        assert_eq!(minimum_merge_run_length(10), 10);
        assert_eq!(minimum_merge_run_length(64), 32);
        assert_eq!(minimum_merge_run_length(100), 50);
        assert_eq!(minimum_merge_run_length(734), 46);
    }

    #[test]
    fn sorts_and_is_stable() {
        let mut items: Vec<(i32, usize)> =
            (0..500).map(|i| ((i * 7919) % 13, i as usize)).collect();
        sort_by(&mut items, |a, b| a.0 < b.0);
        assert!(
            items
                .windows(2)
                .all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1))
        );
    }

    #[test]
    fn empty_and_single_are_fine() {
        let mut empty: Vec<i32> = Vec::new();
        sort_by(&mut empty, |a, b| a < b);
        let mut one = vec![1];
        sort_by(&mut one, |a, b| a < b);
        assert_eq!(one, vec![1]);
    }
}
