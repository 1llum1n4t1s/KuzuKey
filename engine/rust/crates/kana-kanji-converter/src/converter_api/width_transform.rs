use super::width_table;

#[must_use]
pub fn fullwidth_to_halfwidth(string: &str, reverse: bool) -> String {
    let mut out = String::with_capacity(string.len());
    for c in string.chars() {
        let mapped = if reverse {
            width_table::reverse(c)
        } else {
            width_table::forward(c)
        };
        match mapped {
            Some(m) => out.push_str(m),
            None => out.push(c),
        }
    }
    out
}
