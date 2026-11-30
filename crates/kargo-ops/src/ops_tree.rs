//! Operation: display the dependency tree.

use std::path::Path;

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
    Info {
        /// The left-hand label, e.g. `Conflicts`.
        label: &'static str,
        /// What there is to say, e.g. `none`.
        message: String,
    },
    /// A warning status line.
    Warn {
        /// The left-hand label, e.g. `Not found`.
        label: &'static str,
        /// What went wrong, naming what was asked for.
        message: String,
    },
}

/// Pick the output for a resolved graph and the requested mode.
///
/// The modes are mutually exclusive and checked in the order the flags are
/// documented, so passing two of them shows the first rather than both.
pub fn render(result: &ResolutionResult, cache: &LocalCache, opts: &TreeOptions) -> TreeOutput {
    if let Some(ref target) = opts.why {
        return why(result, target);
    }
    if opts.conflicts {
        return conflicts(result);
    }
    if opts.licenses {
        return licenses(result, cache);
    }
    if opts.duplicates {
        return duplicates(result);
    }
    if opts.inverted {
        return inverted(result);
    }

    TreeOutput::Data(vec![result.graph.print_tree(opts.depth).trim_end().to_string()])
}

/// `--why <target>`: the chain from the root to one artifact, indented.
///
/// A target that is not in the graph is a warning rather than an error: the
/// graph resolved fine, the question just has no answer.
fn why(result: &ResolutionResult, target: &str) -> TreeOutput {
    let Some(path) = result.graph.find_path(target) else {
        return TreeOutput::Warn {
            label: "Not found",
            message: format!("`{target}` is not in the graph"),
        };
    };

    let mut lines = vec![format!("Path to {target}:")];
    lines.extend(
        path.iter()
            .enumerate()
            .map(|(depth, node)| format!("{}{node}", "  ".repeat(depth))),
    );
    TreeOutput::Data(lines)
}

/// `--conflicts`: the versions that disagreed, and what won.
fn conflicts(result: &ResolutionResult) -> TreeOutput {
    if result.conflicts.is_empty() {
        return TreeOutput::Info {
            label: "Conflicts",
            message: "none".to_string(),
        };
    }

    // Pre-rendered multi-line block: trimmed so `data` supplies the single
    // trailing newline rather than doubling it.
    TreeOutput::Data(vec![result.conflicts.to_string().trim_end().to_string()])
}

/// `--licenses`: one line per artifact, from its cached POM.
///
/// A POM that is absent or declares no license reads as `Unknown` rather than
/// being left out, since a missing line looks like a missing dependency.
fn licenses(result: &ResolutionResult, cache: &LocalCache) -> TreeOutput {
    TreeOutput::Data(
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
    )
}

/// `--duplicates`: the artifacts more than one version was asked for.
fn duplicates(result: &ResolutionResult) -> TreeOutput {
    let mut lines: Vec<String> = result
        .version_requests
        .iter()
        .filter(|(_, versions)| versions.len() > 1)
        .map(|(key, versions)| {
            let resolved = result
                .graph
                .find(key)
                .map(|idx| result.graph.node(idx).version.as_str())
                .unwrap_or("?");
            let mut requested: Vec<&str> = versions.iter().map(String::as_str).collect();
            requested.sort_unstable();
            format!("{key} (resolved {resolved}) — requested: {}", requested.join(", "))
        })
        .collect();

    // A map iteration order is not stable across runs, so sort the lines
    // rather than leaving the report in whatever order hashing produced.
    lines.sort();

    if lines.is_empty() {
        return TreeOutput::Info {
            label: "Duplicates",
            message: "none".to_string(),
        };
    }
    TreeOutput::Data(lines)
}

/// `--inverted`: every artifact with what depends on it.
fn inverted(result: &ResolutionResult) -> TreeOutput {
    let tree = result.graph.print_full_inverted_tree();
    if tree.is_empty() {
        return TreeOutput::Info {
            label: "Dependencies",
            message: "none".to_string(),
        };
    }

    TreeOutput::Data(vec![tree.trim_end().to_string()])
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

    let existing_lock = crate::load_lockfile(project_root);

    let sp = ui::spinner("Resolving dependencies...");
    let client = download::build_client()?;
    let result = resolver::resolve(&resolver::Request {
        manifest: &manifest,
        repos: &repos,
        cache: &cache,
        lockfile: existing_lock.as_ref(),
        client: &client,
    })
    .await?;
    sp.finish_and_clear();

    emit(render(&result, &cache, opts));

    Ok(())
}
