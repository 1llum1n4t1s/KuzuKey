//! 候補一覧のページ分け。1 ページの件数は ui と共有する。

use shared::CANDIDATE_PAGE_SIZE;

/// `index` の候補があるページ（0 始まり）。
pub fn current_page(index: usize) -> usize {
    index / CANDIDATE_PAGE_SIZE
}

/// `index` の候補があるページの、先頭の候補の番号。
pub fn page_start(index: usize) -> usize {
    current_page(index) * CANDIDATE_PAGE_SIZE
}

/// ページ数。候補が無くても 1 ページとする。
pub fn page_count(total: usize) -> usize {
    total.div_ceil(CANDIDATE_PAGE_SIZE).max(1)
}

/// 現在ページの番号 `number`（1 始まり）にある候補。番号に候補が無ければ `None`。
pub fn index_for_number(selection: usize, number: usize, total: usize) -> Option<usize> {
    if !(1..=CANDIDATE_PAGE_SIZE).contains(&number) {
        return None;
    }
    let index = page_start(selection) + number - 1;
    (index < total).then_some(index)
}
