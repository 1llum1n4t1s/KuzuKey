use shared::CANDIDATE_PAGE_SIZE;

pub fn current_page(index: usize) -> usize {
    index / CANDIDATE_PAGE_SIZE
}

pub fn page_start(index: usize) -> usize {
    current_page(index) * CANDIDATE_PAGE_SIZE
}

pub fn page_count(total: usize) -> usize {
    total.div_ceil(CANDIDATE_PAGE_SIZE).max(1)
}

pub fn column_index(selection: usize, step: i32, total: usize) -> usize {
    let columns = i64::try_from(page_count(total)).unwrap_or(i64::MAX);
    let column = i64::try_from(current_page(selection)).unwrap_or(0);
    let column = column.saturating_add(i64::from(step)).rem_euclid(columns);
    let column = usize::try_from(column).unwrap_or(0);
    let index = column * CANDIDATE_PAGE_SIZE + selection % CANDIDATE_PAGE_SIZE;
    index.min(total.saturating_sub(1))
}

pub fn index_for_number(selection: usize, number: usize, total: usize) -> Option<usize> {
    if !(1..=CANDIDATE_PAGE_SIZE).contains(&number) {
        return None;
    }
    let index = page_start(selection) + number - 1;
    (index < total).then_some(index)
}
