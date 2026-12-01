//! Whether this invocation may use the network.
//!
//! One switch, read at every point Kargo would open a connection, rather than
//! a flag threaded through resolution, artifact download, the plugin
//! provisioners and the toolchain installer. Threading it would have to reach
//! every one of those to be worth anything, and a call site that was missed
//! goes on downloading in silence; here, a path that forgets to ask is the
//! only way to get out, and there is one place to look for it.
//!
//! Set from `main`, like [`crate::ui::init`]: the mode belongs to the
//! invocation.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::errors::KargoError;

static OFFLINE: AtomicBool = AtomicBool::new(false);

/// Apply the invocation's `--offline` choice process-wide.
pub fn set_offline(offline: bool) {
    OFFLINE.store(offline, Ordering::Relaxed);
}

/// Whether the network is off limits for this invocation.
pub fn offline() -> bool {
    OFFLINE.load(Ordering::Relaxed)
}

/// The error to return instead of opening a connection.
///
/// Names what was wanted and where Kargo looked for it, because under
/// `--offline` the useful question is never "why did the network fail" but
/// "what is missing from the cache".
pub fn refuse(wanted: &str, looked_in: &str) -> KargoError {
    KargoError::Offline {
        wanted: wanted.to_string(),
        looked_in: looked_in.to_string(),
    }
}
