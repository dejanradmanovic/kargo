//! Build profiles: the debug and optimization switches and the extra compiler arguments each
//! carries.

use serde::{Deserialize, Serialize};

/// Build profile configuration controlling debug/optimization settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    /// Emit debug information. `None` leaves the compiler default in place.
    pub debug: Option<bool>,

    #[serde(default)]
    /// Enable compiler optimization. `None` leaves the compiler default in place.
    pub optimization: Option<bool>,

    #[serde(default, rename = "compiler-args")]
    /// Extra arguments appended to the compiler invocation.
    pub compiler_args: Vec<String>,
}

impl Profile {
    /// Create the default development profile (debug enabled, no optimization).
    pub fn dev() -> Self {
        Self {
            debug: Some(true),
            optimization: Some(false),
            compiler_args: Vec::new(),
        }
    }

    /// Create the default release profile (no debug, optimization enabled).
    pub fn release() -> Self {
        Self {
            debug: Some(false),
            optimization: Some(true),
            compiler_args: Vec::new(),
        }
    }
}
