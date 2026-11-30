//! Cache command implementation.

use miette::Result;

use crate::cli::CacheAction;

pub async fn exec(action: &CacheAction) -> Result<()> {
    match action {
        CacheAction::Stats => kargo_ops::ops_cache::stats(),
        CacheAction::Clean => kargo_ops::ops_cache::clean(),
        CacheAction::Push => {
            kargo_util::ui::status_warn("Warning", "remote cache push is not yet implemented");
            Ok(())
        }
        CacheAction::StopDaemon => kargo_ops::ops_cache::stop_daemon().await,
    }
}
