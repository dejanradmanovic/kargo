//! Handler for `kargo add`.

use miette::Result;

use kargo_ops::ops_add::{self, AddOptions};

pub async fn exec(dep: &str, dev: bool, target: Option<&str>, flavor: Option<&str>) -> Result<()> {
    let project_root = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;
    let manifest_path = project_root.join("Kargo.toml");

    if !manifest_path.is_file() {
        return Err(kargo_util::errors::KargoError::Manifest {
            message: "No Kargo.toml found in current directory".to_string(),
        }
        .into());
    }

    ops_add::add_dependency(
        &manifest_path,
        &AddOptions {
            spec: dep.to_string(),
            dev,
            target: target.map(|s| s.to_string()),
            flavor: flavor.map(|s| s.to_string()),
        },
    )?;

    let section = if dev {
        "[dev-dependencies]".to_string()
    } else if let Some(t) = target {
        format!("[target.{t}.dependencies]")
    } else if let Some(f) = flavor {
        format!("[flavor.{f}.dependencies]")
    } else {
        "[dependencies]".to_string()
    };
    kargo_util::ui::status("Added", &format!("{dep} to {section}"));

    kargo_ops::ops_fetch::fetch(&project_root, false).await?;

    Ok(())
}
