#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Applied after issuer and key verification, alongside the route's existing resource checks.
#[cfg_attr(verus_keep_ghost, verus_spec(permitted =>
    ensures
        permitted ==> owner_allows && site_allows,
        owner_allows && site_allows ==> permitted,
))]
pub fn permitted(owner_allows: bool, site_allows: bool) -> bool {
    owner_allows && site_allows
}
