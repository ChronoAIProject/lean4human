#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// The organization grant is an upper bound. A required proxy claim can only narrow it.
#[cfg_attr(verus_keep_ghost, verus_spec(allowed =>
    ensures
        allowed ==> role_allowed,
        allowed && claim_required ==> claim_matches,
        role_allowed && (!claim_required || claim_matches) ==> allowed,
))]
pub fn permitted(role_allowed: bool, claim_required: bool, claim_matches: bool) -> bool {
    role_allowed && (!claim_required || claim_matches)
}
