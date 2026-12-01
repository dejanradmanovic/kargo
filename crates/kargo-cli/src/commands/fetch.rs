//! Handler for `kargo fetch`.

use miette::Result;

use kargo_ops::ops_fetch::{FetchOptions, Scope};

/// What one `kargo fetch` invocation was asked for.
pub struct Request {
    /// `-v`, which widens the closing line and names unserved artifacts.
    pub verbose: bool,
    /// `--verify`, the standalone checksum pass after the fetch.
    pub verify: bool,
    /// `--skip-dev`.
    pub skip_dev: bool,
    /// `--dev-only`.
    pub dev_only: bool,
}

/// Which artifacts the two scope flags select.
///
/// Clap rejects the pair, so only one can be set here; the fallthrough is the
/// plain fetch rather than a reading of an invocation that cannot happen.
fn scope(request: &Request) -> Scope {
    match (request.skip_dev, request.dev_only) {
        (true, _) => Scope::SkipDev,
        (_, true) => Scope::DevOnly,
        _ => Scope::All,
    }
}

pub async fn exec(request: &Request) -> Result<()> {
    let project_root = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;

    if !project_root.join("Kargo.toml").is_file() {
        return Err(kargo_util::errors::KargoError::Manifest {
            message: "No Kargo.toml found in current directory".to_string(),
        }
        .into());
    }

    kargo_ops::ops_fetch::fetch(
        &project_root,
        &FetchOptions {
            verbose: request.verbose,
            scope: scope(request),
        },
    )
    .await?;

    if request.verify {
        kargo_ops::ops_fetch::verify_checksums(&project_root)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(skip_dev: bool, dev_only: bool) -> Request {
        Request {
            verbose: false,
            verify: false,
            skip_dev,
            dev_only,
        }
    }

    #[test]
    fn a_plain_fetch_downloads_the_whole_graph() {
        assert_eq!(
            scope(&request(false, false)),
            Scope::All,
            "neither flag means the behaviour `kargo fetch` always had"
        );
    }

    #[test]
    fn each_scope_flag_selects_its_own_half() {
        assert_eq!(scope(&request(true, false)), Scope::SkipDev);
        assert_eq!(scope(&request(false, true)), Scope::DevOnly);
    }
}
