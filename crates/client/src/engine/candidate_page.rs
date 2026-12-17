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

/// 広げた一覧で、`selection` から `step` 列隣の候補の番号。列は 1 ページで、端の先は反対の端。
/// 移った列に同じ行が無ければ、最後の候補。
pub fn column_index(selection: usize, step: i32, total: usize) -> usize {
    let columns = i64::try_from(page_count(total)).unwrap_or(i64::MAX);
    let column = i64::try_from(current_page(selection)).unwrap_or(0);
    let column = column.saturating_add(i64::from(step)).rem_euclid(columns);
    let column = usize::try_from(column).unwrap_or(0);
    let index = column * CANDIDATE_PAGE_SIZE + selection % CANDIDATE_PAGE_SIZE;
    index.min(total.saturating_sub(1))
}

/// 現在ページの番号 `number`（1 始まり）にある候補。番号に候補が無ければ `None`。
pub fn index_for_number(selection: usize, number: usize, total: usize) -> Option<usize> {
    if !(1..=CANDIDATE_PAGE_SIZE).contains(&number) {
        return None;
    }
    let index = page_start(selection) + number - 1;
    (index < total).then_some(index)
}
