#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Shared links may carry at most eight selected keys, including legacy subjects.
#[cfg_attr(verus_keep_ghost, verus_spec(allowed =>
    ensures
        allowed <==> selected as int + 1 <= 8,
))]
pub fn can_add(selected: usize) -> bool {
    selected < 8
}
