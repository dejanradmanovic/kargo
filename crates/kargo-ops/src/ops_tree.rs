//! Operation: display the dependency tree.

// #131 baseline: delete once this module's public items are documented.
#![allow(missing_docs)]

use std::path::Path;

use kargo_core::lockfile::Lockfile;
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use kargo_maven::download;
use kargo_resolver::resolver::{self, ResolutionResult};
use kargo_util::ui;

/// Options for `kargo tree`.
#[derive(Default)]
pub struct TreeOptions {
    /// Maximum tree depth to display.
    pub depth: Option<usize>,
    /// Show inverted tree for a specific dependency.
    pub why: Option<String>,
    /// Show only duplicated dependencies.
    pub duplicates: bool,
    /// Show version conflicts.
    pub conflicts: bool,
    /// Show licenses from POM metadata.
    pub licenses: bool,
    /// Show inverted tree (dependents instead of dependencies).
    pub inverted: bool,
}

/// What `kargo tree` has decided to print, before it reaches the terminal.
///
/// Resolution needs a network and a populated cache; choosing a mode and
/// rendering it needs neither. Keeping them apart is what lets [`render`] be
/// tested against a hand-built [`ResolutionResult`].
#[derive(Debug, PartialEq, Eq)]
pub enum TreeOutput {
    /// Pipeable lines, one per `ui::data` call.
    Data(Vec<String>),
    /// An informational status line.
    Info { label: &'static str, message: String },
    /// A warning status line.
    Warn { label: &'static str, message: String },
}

/// Pick the output for a resolved graph and the requested mode.
///
/// The modes are mutually exclusive and checked in the order the flags are
/// documented, so passing two of them shows the first rather than both.
// #131 baseline, not a reviewed exception: delete with the refactor.
#[allow(clippy::too_many_lines)]
pub fn render(result: &ResolutionResult, cache: &LocalCache, opts: &TreeOptions) -> TreeOutput {
    if let Some(ref target) = opts.why {
        return match result.graph.find_path(target) {
            Some(path) => {
                let mut lines = vec![format!("Path to {target}:")];
                lines.extend(
                    path.iter()
                        .enumerate()
                        .map(|(depth, node)| format!("{}{node}", "  ".repeat(depth))),
                );
                TreeOutput::Data(lines)
            }
            None => TreeOutput::Warn {
                label: "Not found",
                message: format!("`{target}` is not in the graph"),
            },
        };
    }

    if opts.conflicts {
        return if result.conflicts.is_empty() {
            TreeOutput::Info {
                label: "Conflicts",
                message: "none".to_string(),
            }
        } else {
            // Pre-rendered multi-line block: trimmed so `data` supplies the
            // single trailing newline rather than doubling it.
            TreeOutput::Data(vec![result.conflicts.to_string().trim_end().to_string()])
        };
    }

    if opts.licenses {
        return TreeOutput::Data(
            result
                .artifacts
                .iter()
                .map(|artifact| {
                    let license = cache
                        .get_pom(&artifact.group, &artifact.artifact, &artifact.version)
                        .and_then(|pom| pom.licenses.first().and_then(|l| l.name.clone()))
                        .unwrap_or_else(|| "Unknown".to_string());
                    format!(
                        "{}:{}:{} — {}",
                        artifact.group, artifact.artifact, artifact.version, license
                    )
                })
                .collect(),
        );
    }

    if opts.duplicates {
        let mut lines = Vec::new();
        for (key, versions) in &result.version_requests {
            if versions.len() > 1 {
                let resolved_ver = result
                    .graph
                    .find(key)
                    .map(|idx| result.graph.node(idx).version.as_str())
                    .unwrap_or("?");
                let mut vers: Vec<&str> = versions.iter().map(|s| s.as_str()).collect();
                vers.sort();
                lines.push(format!(
                    "{key} (resolved {resolved_ver}) — requested: {}",
                    vers.join(", ")
                ));
            }
        }
        // A map iteration order is not stable across runs, so sort the lines
        // rather than leaving the report in whatever order hashing produced.
        lines.sort();
        return if lines.is_empty() {
            TreeOutput::Info {
                label: "Duplicates",
                message: "none".to_string(),
            }
        } else {
            TreeOutput::Data(lines)
        };
    }

    if opts.inverted {
        let inverted = result.graph.print_full_inverted_tree();
        return if inverted.is_empty() {
            TreeOutput::Info {
                label: "Dependencies",
                message: "none".to_string(),
            }
        } else {
            TreeOutput::Data(vec![inverted.trim_end().to_string()])
        };
    }

    TreeOutput::Data(vec![result.graph.print_tree(opts.depth).trim_end().to_string()])
}

fn emit(output: TreeOutput) {
    match output {
        TreeOutput::Data(lines) => {
            for line in lines {
                ui::data(&line);
            }
        }
        TreeOutput::Info { label, message } => ui::status_info(label, &message),
        TreeOutput::Warn { label, message } => ui::status_warn(label, &message),
    }
}

/// Display the dependency tree for the project.
pub async fn tree(project_root: &Path, opts: &TreeOptions) -> miette::Result<()> {
    let manifest_path = project_root.join("Kargo.toml");
    let manifest = Manifest::from_path(&manifest_path)?;
    let repos = resolver::build_repos(&manifest);
    let cache = LocalCache::new(project_root);

    let lockfile_path = project_root.join("Kargo.lock");
    let existing_lock = if lockfile_path.is_file() {
        Lockfile::from_path(&lockfile_path).ok()
    } else {
        None
    };

    let sp = ui::spinner("Resolving dependencies...");
    let client = download::build_client()?;
    let result = resolver::resolve(&manifest, &repos, &cache, existing_lock.as_ref(), &client).await?;
    sp.finish_and_clear();

    emit(render(&result, &cache, opts));

    Ok(())
}
