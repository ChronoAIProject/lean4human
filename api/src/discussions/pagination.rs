#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec)]
pub const PAGE_SIZE: usize = 20;

/// Retain the visible prefix and return the row whose ID is the continuation cursor.
#[cfg_attr(verus_keep_ghost, verus_spec(cursor =>
    ensures
        old(rows)@.len() <= PAGE_SIZE ==> rows@ == old(rows)@ && cursor.is_none(),
        old(rows)@.len() > PAGE_SIZE ==> rows@ == old(rows)@.take(PAGE_SIZE as int)
            && cursor == Some((PAGE_SIZE - 1) as usize),
        cursor matches Some(i) ==> i < rows@.len() && i + 1 == rows@.len(),
))]
pub fn retain_page<T>(rows: &mut Vec<T>) -> Option<usize> {
    if rows.len() <= PAGE_SIZE {
        return None;
    }
    rows.truncate(PAGE_SIZE);
    Some(PAGE_SIZE - 1)
}
