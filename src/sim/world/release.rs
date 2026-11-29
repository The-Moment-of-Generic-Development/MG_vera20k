//! §2.5.3 release protocol: the chain that never fails.
//!
//! A module's release, and an extension's release hook, record their failure
//! and let the chain finish; they never abort it. Every slot that entered
//! `Releasing` still reaches `Released`, so one broken step cannot leave a
//! half-dead object in the world. The state machine itself lives beside the
//! entities it governs ([`crate::sim::entity_store`]); this module holds the
//! isolation layer extensions run inside.

use std::panic::{AssertUnwindSafe, catch_unwind};

/// Run one extension step of a release chain.
///
/// A panic is caught and logged; the chain continues, so the slot still
/// reaches `Released`. Returns whether the step finished normally.
pub(crate) fn isolate_extension(step: &'static str, f: impl FnOnce()) -> bool {
    if catch_unwind(AssertUnwindSafe(f)).is_ok() {
        return true;
    }
    log::error!("release step \"{step}\" panicked; the release chain continued");
    false
}
