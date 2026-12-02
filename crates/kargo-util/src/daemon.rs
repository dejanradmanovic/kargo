//! Whether this invocation may reuse a compiler daemon.
//!
//! One switch, for the reason [`crate::net`] is one: the answer belongs to the
//! invocation, and `--no-daemon` has to reach the compile inside `build`,
//! `test`, `check`, `run` and `watch` alike. Threading a flag through all five
//! would be worth nothing if one of them were missed, and a path that forgot
//! would quietly leave a JVM behind.
//!
//! Set from `dispatch`, like [`set_offline`](crate::net::set_offline). The
//! configured setting lives in `[build] daemon` and is read beside this.

use std::sync::atomic::{AtomicBool, Ordering};

static DISABLED: AtomicBool = AtomicBool::new(false);

/// Apply the invocation's `--no-daemon` choice process-wide.
pub fn set_disabled(disabled: bool) {
    DISABLED.store(disabled, Ordering::Relaxed);
}

/// Whether this invocation refused the daemon.
pub fn disabled() -> bool {
    DISABLED.load(Ordering::Relaxed)
}
