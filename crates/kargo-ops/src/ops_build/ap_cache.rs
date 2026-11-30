//! Whether annotation processing has to run, and over which files.
//!
//! Two tiers, because hashing every source on every build is too slow to do
//! unconditionally: a modification-time comparison answers the common case,
//! and only when that says something changed does a content fingerprint decide
//! whether the change was real. The per-file hashes the fingerprint leaves
//! behind are what lets KSP2 process only what changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kargo_compiler::plugins;

/// Per-file content hashes for AP inputs plus a composite fingerprint.
/// The inputs annotation processing reads, which decide whether it has to run.
///
/// These four always travel together: a decision made over a different set
/// than the one recorded is a decision about nothing.
#[derive(Clone, Copy)]
pub(super) struct ApInputs<'a> {
    pub(super) sources: &'a [PathBuf],
    pub(super) processors: &'a [plugins::ProcessorInfo],
    pub(super) cache: &'a kargo_maven::cache::LocalCache,
    pub(super) project_dir: &'a Path,
}

pub(super) struct ApFingerprint {
    pub(super) composite: String,
    pub(super) file_hashes: HashMap<String, String>,
}

/// Result of the AP skip check: either skip entirely, run a full pass, or
/// run an incremental pass with a list of changed source files.
pub(super) enum ApDecision {
    UpToDate,
    FullRun,
    Incremental(Vec<PathBuf>),
}

pub(super) fn ap_inputs_max_mtime(inputs: ApInputs<'_>) -> u64 {
    use std::time::SystemTime;

    let mut max = 0u64;
    let mtime_of = |p: &Path| -> u64 {
        p.metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
    };

    for src in inputs.sources {
        max = max.max(mtime_of(src));
    }
    for p in inputs.processors {
        if let Some(jar) = inputs.cache.get_jar(&p.group, &p.artifact, &p.version, None) {
            max = max.max(mtime_of(&jar));
        }
    }
    max = max.max(mtime_of(&inputs.project_dir.join("Kargo.toml")));
    max
}

/// Content-based fingerprint of all AP inputs: source file contents,
/// processor JAR filenames, and Kargo.toml contents.
pub(super) fn ap_inputs_fingerprint(inputs: ApInputs<'_>) -> ApFingerprint {
    use kargo_util::hash::sha256_bytes;

    let mut parts: Vec<String> = Vec::new();
    let mut file_hashes: HashMap<String, String> = HashMap::new();

    let mut sorted_sources: Vec<&PathBuf> = inputs.sources.iter().collect();
    sorted_sources.sort();
    for src in sorted_sources {
        if let Ok(content) = std::fs::read(src) {
            let h = sha256_bytes(&content);
            let key = src.to_string_lossy().to_string();
            parts.push(format!("src:{key}:{h}"));
            file_hashes.insert(key, h);
        }
    }

    let mut proc_entries: Vec<String> = inputs
        .processors
        .iter()
        .filter_map(|p| {
            inputs
                .cache
                .get_jar(&p.group, &p.artifact, &p.version, None)
                .and_then(|jar| jar.file_name().map(|f| f.to_string_lossy().to_string()))
        })
        .collect();
    proc_entries.sort();
    for jar in &proc_entries {
        parts.push(format!("proc:{jar}"));
    }

    let manifest_path = inputs.project_dir.join("Kargo.toml");
    if let Ok(content) = std::fs::read(&manifest_path) {
        let h = sha256_bytes(&content);
        parts.push(format!("manifest:{h}"));
    }

    let combined = parts.join("\n");
    ApFingerprint {
        composite: sha256_bytes(combined.as_bytes()),
        file_hashes,
    }
}

pub(super) fn load_ap_file_hashes(fp_dir: &Path) -> HashMap<String, String> {
    let path = fp_dir.join("ap.file_hashes");
    let Ok(content) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    content
        .lines()
        .filter_map(|line| {
            let (path_str, hash) = line.split_once('\t')?;
            Some((path_str.to_string(), hash.to_string()))
        })
        .collect()
}

pub(super) fn save_ap_file_hashes(fp_dir: &Path, hashes: &HashMap<String, String>) {
    let path = fp_dir.join("ap.file_hashes");
    let mut entries: Vec<(&str, &str)> = hashes.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    entries.sort_by_key(|(k, _)| *k);
    let content: String = entries
        .iter()
        .map(|(k, v)| format!("{k}\t{v}"))
        .collect::<Vec<_>>()
        .join("\n");
    if let Err(e) = std::fs::write(&path, &content) {
        tracing::warn!("Failed to write AP file hashes {}: {e}", path.display());
    }
}

/// Compute which source files changed compared to the stored per-file hashes.
/// Returns `None` if there are no stored hashes (first build / clean).
pub(super) fn compute_changed_sources(
    sources: &[PathBuf],
    current_hashes: &HashMap<String, String>,
    fp_dir: &Path,
) -> Option<Vec<PathBuf>> {
    let stored = load_ap_file_hashes(fp_dir);
    if stored.is_empty() {
        return None;
    }

    let mut changed = Vec::new();
    for src in sources {
        let key = src.to_string_lossy().to_string();
        let current = current_hashes.get(&key);
        let previous = stored.get(&key);
        match (current, previous) {
            (Some(c), Some(p)) if c == p => {} // unchanged
            _ => changed.push(src.clone()),    // new, removed, or changed
        }
    }

    // Also detect removed files (in stored but not in current)
    for stored_key in stored.keys() {
        if !current_hashes.contains_key(stored_key) {
            changed.push(PathBuf::from(stored_key));
        }
    }

    Some(changed)
}

pub(super) fn annotation_processing_decision(inputs: ApInputs<'_>, generated_dir: &Path, fp_dir: &Path) -> ApDecision {
    if !has_previous_output(inputs.processors, generated_dir) {
        return ApDecision::FullRun;
    }

    let mtime_marker = fp_dir.join("ap.mtime");
    let stored_mtime = read_u64(&mtime_marker);
    if stored_mtime == 0 {
        return ApDecision::FullRun;
    }

    // A removed file does not raise the maximum mtime, so the count has to be
    // compared too or a deletion would look like no change at all.
    let current_mtime = ap_inputs_max_mtime(inputs);
    if current_mtime <= stored_mtime && inputs.sources.len() == load_ap_file_hashes(fp_dir).len() {
        return ApDecision::UpToDate;
    }

    // An mtime moved, which a touch alone will do. Only a changed digest means
    // the inputs really differ.
    let stored_digest = read_trimmed(&fp_dir.join("ap.fingerprint"));
    if stored_digest.is_empty() {
        return ApDecision::FullRun;
    }

    let current = ap_inputs_fingerprint(inputs);
    if current.composite == stored_digest {
        let _ = std::fs::write(&mtime_marker, current_mtime.to_string());
        return ApDecision::UpToDate;
    }

    match compute_changed_sources(inputs.sources, &current.file_hashes, fp_dir) {
        Some(changed) if !changed.is_empty() => ApDecision::Incremental(changed),
        // Either there are no stored hashes to diff against, or the diff came
        // back empty despite a changed digest. Neither can name a file list.
        _ => ApDecision::FullRun,
    }
}

/// Whether a previous pass left output for a processor kind that is declared.
///
/// Output from a kind no longer declared does not count: it cannot be brought
/// up to date by running what is declared now.
fn has_previous_output(processors: &[plugins::ProcessorInfo], generated_dir: &Path) -> bool {
    let declared = |kind| processors.iter().any(|p| p.kind == kind);
    let populated = |dir: PathBuf| dir.is_dir() && !dir_is_empty(&dir);

    declared(plugins::ProcessorKind::Kapt) && populated(generated_dir.join("kapt").join("sources"))
        || declared(plugins::ProcessorKind::Ksp) && populated(generated_dir.join("ksp").join("kotlin"))
}

fn read_u64(path: &Path) -> u64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

fn read_trimmed(path: &Path) -> String {
    std::fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub(super) fn mark_annotation_processing_done(inputs: ApInputs<'_>, fp_dir: &Path) {
    if let Err(e) = std::fs::create_dir_all(fp_dir) {
        tracing::warn!("Failed to create fingerprint directory {}: {e}", fp_dir.display());
        return;
    }

    let current_mtime = ap_inputs_max_mtime(inputs);
    let mtime_marker = fp_dir.join("ap.mtime");
    if let Err(e) = std::fs::write(&mtime_marker, current_mtime.to_string()) {
        tracing::warn!("Failed to write AP mtime marker {}: {e}", mtime_marker.display());
    }

    let current = ap_inputs_fingerprint(inputs);
    let fp_marker = fp_dir.join("ap.fingerprint");
    if let Err(e) = std::fs::write(&fp_marker, &current.composite) {
        tracing::warn!("Failed to write AP fingerprint {}: {e}", fp_marker.display());
    }

    save_ap_file_hashes(fp_dir, &current.file_hashes);
}

pub(super) fn dir_is_empty(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            return false;
        }
        if path.is_dir() && !dir_is_empty(&path) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use kargo_maven::cache::LocalCache;

    use super::*;

    /// The four inputs every function here reads, as a test spells them out.
    fn inputs<'a>(
        sources: &'a [PathBuf],
        processors: &'a [plugins::ProcessorInfo],
        cache: &'a LocalCache,
        project_dir: &'a Path,
    ) -> ApInputs<'a> {
        ApInputs {
            sources,
            processors,
            cache,
            project_dir,
        }
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, content).expect("the temp file is writable");
    }

    fn ksp_processor() -> plugins::ProcessorInfo {
        plugins::ProcessorInfo {
            name: "codegen".into(),
            group: "com.example".into(),
            artifact: "codegen-ksp".into(),
            version: "1.0.0".into(),
            kind: plugins::ProcessorKind::Ksp,
        }
    }

    fn kapt_processor() -> plugins::ProcessorInfo {
        plugins::ProcessorInfo {
            name: "dagger".into(),
            group: "com.google.dagger".into(),
            artifact: "dagger-compiler".into(),
            version: "2.51".into(),
            kind: plugins::ProcessorKind::Kapt,
        }
    }

    /// Place a processor JAR where `LocalCache` looks for it, so the cache
    /// lookups inside the fingerprint helpers resolve to a real file.
    fn cache_processor_jar(project_dir: &Path, p: &plugins::ProcessorInfo) -> PathBuf {
        let jar = project_dir
            .join(".kargo")
            .join("dependencies")
            .join(p.group.replace('.', "/"))
            .join(&p.artifact)
            .join(&p.version)
            .join(format!("{}-{}.jar", p.artifact, p.version));
        write(&jar, "not really a jar");
        jar
    }

    #[test]
    fn dir_is_empty_sees_through_empty_subdirectories() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let root = tmp.path().join("root");
        std::fs::create_dir_all(root.join("a").join("b")).expect("the temp dir is writable");

        assert!(
            dir_is_empty(&root),
            "a tree of empty directories holds no generated sources"
        );

        write(&root.join("a").join("b").join("Gen.kt"), "");
        assert!(!dir_is_empty(&root), "one file at any depth makes the tree non-empty");
    }

    #[test]
    fn dir_is_empty_treats_an_unreadable_path_as_empty() {
        assert!(
            dir_is_empty(Path::new("no-such-directory-for-ops-build")),
            "a missing AP output directory means there is nothing to reuse"
        );
    }

    #[test]
    fn ap_file_hashes_round_trip_through_the_marker_file() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let fp_dir = tmp.path();
        let mut hashes = HashMap::new();
        hashes.insert("b.kt".to_string(), "hash-b".to_string());
        hashes.insert("a.kt".to_string(), "hash-a".to_string());

        save_ap_file_hashes(fp_dir, &hashes);
        assert_eq!(
            load_ap_file_hashes(fp_dir),
            hashes,
            "what was saved has to read back identically"
        );

        let raw = std::fs::read_to_string(fp_dir.join("ap.file_hashes")).expect("save_ap_file_hashes wrote the marker");
        assert_eq!(
            raw.lines().next(),
            Some("a.kt\thash-a"),
            "entries are written in sorted order so the marker is reproducible"
        );
    }

    #[test]
    fn load_ap_file_hashes_ignores_lines_without_a_separator() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        write(&tmp.path().join("ap.file_hashes"), "good.kt\thash\ntruncated-line\n");

        let loaded = load_ap_file_hashes(tmp.path());

        assert_eq!(loaded.len(), 1, "the malformed line is dropped, not fatal");
        assert_eq!(loaded.get("good.kt").map(String::as_str), Some("hash"));
    }

    #[test]
    fn load_ap_file_hashes_without_a_marker_is_empty() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        assert!(
            load_ap_file_hashes(tmp.path()).is_empty(),
            "a clean build has no stored hashes"
        );
    }

    #[test]
    fn compute_changed_sources_is_none_on_a_first_build() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut current = HashMap::new();
        current.insert("a.kt".to_string(), "hash-a".to_string());

        assert!(
            compute_changed_sources(&[PathBuf::from("a.kt")], &current, tmp.path()).is_none(),
            "with no stored hashes there is no diff to compute, only a full run"
        );
    }

    #[test]
    fn compute_changed_sources_reports_changed_added_and_removed_files() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let fp_dir = tmp.path();
        let mut stored = HashMap::new();
        stored.insert("same.kt".to_string(), "hash-1".to_string());
        stored.insert("edited.kt".to_string(), "hash-2".to_string());
        stored.insert("deleted.kt".to_string(), "hash-3".to_string());
        save_ap_file_hashes(fp_dir, &stored);

        let mut current = HashMap::new();
        current.insert("same.kt".to_string(), "hash-1".to_string());
        current.insert("edited.kt".to_string(), "hash-2-changed".to_string());
        current.insert("added.kt".to_string(), "hash-4".to_string());
        let sources = vec![
            PathBuf::from("same.kt"),
            PathBuf::from("edited.kt"),
            PathBuf::from("added.kt"),
        ];

        let changed =
            compute_changed_sources(&sources, &current, fp_dir).expect("stored hashes exist, so a diff is available");
        let mut names: Vec<String> = changed.iter().map(|p| p.to_string_lossy().into()).collect();
        names.sort();

        assert_eq!(
            names,
            vec![
                "added.kt".to_string(),
                "deleted.kt".to_string(),
                "edited.kt".to_string()
            ],
            "a removed file has to reach the processor too, or its output is never withdrawn"
        );
    }

    #[test]
    fn ap_inputs_fingerprint_is_stable_and_tracks_source_content() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        write(&project.join("Kargo.toml"), "[package]\nname = \"x\"\n");
        let src = project.join("src").join("Main.kt");
        write(&src, "fun main() {}");
        let cache = LocalCache::new(project);
        let sources = vec![src.clone()];

        let first = ap_inputs_fingerprint(inputs(&sources, &[], &cache, project));
        let again = ap_inputs_fingerprint(inputs(&sources, &[], &cache, project));
        assert_eq!(
            first.composite, again.composite,
            "the same inputs have to hash the same, or every build reruns AP"
        );
        assert_eq!(
            first.file_hashes.len(),
            1,
            "each readable source contributes one per-file hash"
        );

        write(&src, "fun main() { println(1) }");
        let edited = ap_inputs_fingerprint(inputs(&sources, &[], &cache, project));
        assert_ne!(
            first.composite, edited.composite,
            "editing a source has to change the composite fingerprint"
        );
    }

    #[test]
    fn ap_inputs_fingerprint_changes_when_the_manifest_changes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        let manifest = project.join("Kargo.toml");
        write(&manifest, "[package]\nname = \"x\"\n");
        let cache = LocalCache::new(project);

        let before = ap_inputs_fingerprint(inputs(&[], &[], &cache, project)).composite;
        write(&manifest, "[package]\nname = \"x\"\nversion = \"0.2.0\"\n");
        let after = ap_inputs_fingerprint(inputs(&[], &[], &cache, project)).composite;

        assert_ne!(
            before, after,
            "a processor option can live in Kargo.toml, so the manifest is an AP input"
        );
    }

    #[test]
    fn ap_inputs_fingerprint_skips_unreadable_sources() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        let cache = LocalCache::new(project);

        let fp = ap_inputs_fingerprint(inputs(&[project.join("gone.kt")], &[], &cache, project));

        assert!(
            fp.file_hashes.is_empty(),
            "a source that cannot be read contributes no hash rather than failing the build"
        );
    }

    #[test]
    fn ap_inputs_fingerprint_includes_cached_processor_jars() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        write(&project.join("Kargo.toml"), "[package]\nname = \"x\"\n");
        let cache = LocalCache::new(project);
        let processor = ksp_processor();

        let without_jar = ap_inputs_fingerprint(inputs(&[], std::slice::from_ref(&processor), &cache, project));
        cache_processor_jar(project, &processor);
        let with_jar = ap_inputs_fingerprint(inputs(&[], &[processor], &cache, project));

        assert_ne!(
            without_jar.composite, with_jar.composite,
            "a processor whose JAR is now cached is a different input set"
        );
    }

    #[test]
    fn ap_inputs_max_mtime_covers_sources_jars_and_the_manifest() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        write(&project.join("Kargo.toml"), "[package]\nname = \"x\"\n");
        let cache = LocalCache::new(project);

        let manifest_only = ap_inputs_max_mtime(inputs(&[], &[], &cache, project));
        assert!(manifest_only > 0, "Kargo.toml alone gives a non-zero high-water mark");

        let processor = ksp_processor();
        cache_processor_jar(project, &processor);
        let src = project.join("src").join("Main.kt");
        write(&src, "fun main() {}");
        let with_inputs = ap_inputs_max_mtime(inputs(&[src], &[processor], &cache, project));
        assert!(
            with_inputs >= manifest_only,
            "the mark is a maximum, so adding newer inputs cannot lower it"
        );
    }

    #[test]
    fn ap_inputs_max_mtime_ignores_inputs_it_cannot_stat() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        let cache = LocalCache::new(project);

        // No Kargo.toml, no sources, no cached JARs: nothing is stattable.
        assert_eq!(
            ap_inputs_max_mtime(inputs(&[project.join("gone.kt")], &[ksp_processor()], &cache, project)),
            0,
            "an input with no metadata contributes 0 rather than panicking"
        );
    }

    /// A project with one source, one cached KSP processor, and KSP output
    /// already on disk — the shape every decision test starts from.
    struct ApProject {
        _tmp: tempfile::TempDir,
        project: PathBuf,
        generated: PathBuf,
        fp_dir: PathBuf,
        source: PathBuf,
        processors: Vec<plugins::ProcessorInfo>,
    }

    impl ApProject {
        fn new(kind: plugins::ProcessorKind) -> Self {
            let tmp = tempfile::tempdir().expect("a temp dir is available");
            let project = tmp.path().to_path_buf();
            write(&project.join("Kargo.toml"), "[package]\nname = \"x\"\n");
            let source = project.join("src").join("Main.kt");
            write(&source, "fun main() {}");

            let processor = match kind {
                plugins::ProcessorKind::Ksp => ksp_processor(),
                plugins::ProcessorKind::Kapt => kapt_processor(),
            };
            cache_processor_jar(&project, &processor);

            let generated = project.join("generated");
            let output = match kind {
                plugins::ProcessorKind::Ksp => generated.join("ksp").join("kotlin"),
                plugins::ProcessorKind::Kapt => generated.join("kapt").join("sources"),
            };
            write(&output.join("Gen.kt"), "// generated");

            let fp_dir = project.join(".kargo").join("fingerprints");
            Self {
                _tmp: tmp,
                project,
                generated,
                fp_dir,
                source,
                processors: vec![processor],
            }
        }

        fn cache(&self) -> LocalCache {
            LocalCache::new(&self.project)
        }

        fn decide(&self) -> ApDecision {
            annotation_processing_decision(
                inputs(
                    std::slice::from_ref(&self.source),
                    &self.processors,
                    &self.cache(),
                    &self.project,
                ),
                &self.generated,
                &self.fp_dir,
            )
        }

        fn mark_done(&self) {
            mark_annotation_processing_done(
                inputs(
                    std::slice::from_ref(&self.source),
                    &self.processors,
                    &self.cache(),
                    &self.project,
                ),
                &self.fp_dir,
            );
        }
    }

    #[test]
    fn ap_decision_is_a_full_run_when_no_output_exists() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        std::fs::remove_dir_all(p.generated.join("ksp").join("kotlin"))
            .expect("the output dir was created by the fixture");
        p.mark_done();

        assert!(
            matches!(p.decide(), ApDecision::FullRun),
            "with no generated output there is nothing to reuse, markers or not"
        );
    }

    #[test]
    fn ap_decision_is_a_full_run_when_output_exists_but_markers_do_not() {
        let p = ApProject::new(plugins::ProcessorKind::Kapt);

        assert!(
            matches!(p.decide(), ApDecision::FullRun),
            "output with no stored mtime cannot be shown to be current"
        );
    }

    #[test]
    fn ap_decision_is_up_to_date_right_after_being_marked_done() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();

        assert!(
            matches!(p.decide(), ApDecision::UpToDate),
            "unchanged inputs plus a stored marker is the skip case"
        );
    }

    #[test]
    fn ap_decision_is_up_to_date_when_an_mtime_moved_but_content_did_not() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();
        // Rewind the stored mtime so the fast path fails and the content
        // fingerprint is what decides.
        write(&p.fp_dir.join("ap.mtime"), "1");

        assert!(
            matches!(p.decide(), ApDecision::UpToDate),
            "a touched file with identical content must not rerun the processor"
        );
        assert_ne!(
            std::fs::read_to_string(p.fp_dir.join("ap.mtime")).ok(),
            Some("1".to_string()),
            "the fast path is re-primed so the next build skips the hashing"
        );
    }

    #[test]
    fn ap_decision_is_incremental_when_a_source_changed() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();
        write(&p.source, "fun main() { println(1) }");
        write(&p.fp_dir.join("ap.mtime"), "1");

        match p.decide() {
            ApDecision::Incremental(changed) => assert_eq!(
                changed,
                vec![p.source.clone()],
                "only the edited source is handed to the processor"
            ),
            other => panic!(
                "an edited source is an incremental run, got {}",
                match other {
                    ApDecision::UpToDate => "UpToDate",
                    ApDecision::FullRun => "FullRun",
                    ApDecision::Incremental(_) => unreachable!(),
                }
            ),
        }
    }

    #[test]
    fn ap_decision_is_a_full_run_when_the_content_fingerprint_is_missing() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();
        write(&p.fp_dir.join("ap.mtime"), "1");
        write(&p.fp_dir.join("ap.fingerprint"), "");

        assert!(
            matches!(p.decide(), ApDecision::FullRun),
            "without a stored fingerprint the slow path cannot prove anything"
        );
    }

    #[test]
    fn ap_decision_is_a_full_run_when_a_source_was_added() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();
        let extra = p.project.join("src").join("Extra.kt");
        write(&extra, "class Extra");

        // The source count no longer matches the stored hash count, so the
        // mtime fast path cannot report UpToDate.
        let decision = annotation_processing_decision(
            inputs(&[p.source.clone(), extra], &p.processors, &p.cache(), &p.project),
            &p.generated,
            &p.fp_dir,
        );

        assert!(
            matches!(decision, ApDecision::Incremental(_)),
            "a new source reaches the processor rather than being skipped"
        );
    }

    #[test]
    fn mark_annotation_processing_done_writes_all_three_markers() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();

        for marker in ["ap.mtime", "ap.fingerprint", "ap.file_hashes"] {
            assert!(
                p.fp_dir.join(marker).is_file(),
                "{marker} has to exist, or the next build cannot skip"
            );
        }
    }
}
