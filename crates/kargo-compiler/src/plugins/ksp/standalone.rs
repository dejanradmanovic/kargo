//! Running KSP2 as a standalone program.
//!
//! `java -cp <ksp jars> com.google.devtools.ksp.cmdline.KSPJvmMain`, before the
//! main compilation. KSP2 is not a compiler plugin, which is why this is a
//! separate process rather than extra `kotlinc` arguments.

use std::collections::BTreeMap;
use std::path::PathBuf;

use kargo_util::errors::KargoError;
use kargo_util::process::CommandBuilder;
use kargo_util::ui;

use super::super::ApContext;
use super::{declared_processor_jars, extend_unique, KspPaths, KspToolchain};
use crate::classpath::to_classpath_string;

/// What one KSP2 invocation is told about this build, beyond the context.
pub struct Invocation<'a> {
    /// The `-jvm-target` the generated code must agree with.
    pub java_target: &'a str,
    /// `-module-name`, which processors see as the compilation unit's name.
    pub module_name: &'a str,
    /// `[ksp]` options from the manifest, passed through verbatim.
    pub options: &'a BTreeMap<String, String>,
    /// The sources that changed since the last run, when an incremental pass
    /// is possible. `None` processes everything.
    pub changed_sources: Option<&'a [PathBuf]>,
}

/// Run KSP2 as a standalone pre-build step.
///
/// Returns whether it generated any Kotlin. `Ok(false)` also covers the cases
/// where there is nothing to run: a KSP1 toolchain, no fetched processor, or
/// no source directory.
pub fn run_ksp2_standalone(
    ksp: &KspToolchain,
    ap: &ApContext<'_>,
    invocation: &Invocation<'_>,
) -> miette::Result<bool> {
    let Some(run) = Run::prepare(ksp, ap)? else {
        return Ok(false);
    };

    run.reset_output();
    let output = run.command(invocation).exec().map_err(|e| KargoError::ProcessSpawn {
        program: "KSP2".to_string(),
        message: e.to_string(),
    })?;

    run.interpret(&output)
}

/// One standalone run: the classpaths it needs and where it writes.
struct Run<'a> {
    ap: &'a ApContext<'a>,
    paths: KspPaths,
    /// The jars KSP2 itself runs from.
    tool_classpath: String,
    /// The jars the processors are loaded from, which includes the project's
    /// own libraries: a processor often reads types from them.
    processor_classpath: String,
    /// The source directories KSP2 reads, platform-separated.
    source_roots: String,
}

impl<'a> Run<'a> {
    /// Everything a run needs, or `None` when there is nothing to run.
    fn prepare(ksp: &KspToolchain, ap: &'a ApContext<'a>) -> miette::Result<Option<Self>> {
        let KspToolchain::Ksp2 {
            aa_jar,
            api_jar,
            common_deps_jar,
            coroutines_jar,
        } = ksp
        else {
            return Ok(None);
        };

        let processor_jars = declared_processor_jars(ap.processors, ap.cache);
        if processor_jars.is_empty() {
            return Ok(None);
        }

        let source_roots: Vec<String> = ap
            .sources
            .iter()
            .filter(|dir| dir.is_dir())
            .map(|dir| dir.to_string_lossy().to_string())
            .collect();
        if source_roots.is_empty() {
            return Ok(None);
        }

        let paths = KspPaths::new(ap.generated_dir);
        for dir in paths.generated().into_iter().chain([&paths.caches]) {
            std::fs::create_dir_all(dir).map_err(KargoError::Io)?;
        }

        let loading = extend_unique(processor_jars, ap.processor_scope_jars.iter().chain(ap.library_jars));

        Ok(Some(Self {
            tool_classpath: to_classpath_string(&[
                aa_jar.clone(),
                api_jar.clone(),
                common_deps_jar.clone(),
                ap.kotlin_home.join("lib").join("kotlin-stdlib.jar"),
                coroutines_jar.clone(),
            ]),
            processor_classpath: to_classpath_string(&loading),
            source_roots: source_roots.join(separator()),
            paths,
            ap,
        }))
    }

    /// Empty the output directories, keeping the caches.
    ///
    /// An aggregating processor writes one file from many inputs, so a file
    /// left by a previous run can collide with what this one produces. The
    /// caches survive, which is what lets KSP2 track input-to-output mappings
    /// and process only what changed.
    fn reset_output(&self) {
        for dir in self.paths.generated() {
            if dir.is_dir() {
                let _ = std::fs::remove_dir_all(dir);
                let _ = std::fs::create_dir_all(dir);
            }
        }
    }

    /// The `java` invocation for the pass.
    fn command(&self, invocation: &Invocation<'_>) -> CommandBuilder {
        let java = kargo_toolchain::sdk::jdk_tool(self.ap.jdk_home, "java");
        CommandBuilder::new(java.to_string_lossy().to_string())
            .args(self.args(invocation))
            .env("JAVA_HOME", self.ap.jdk_home.to_string_lossy().to_string())
    }

    /// Everything KSP2 is told, in the order it expects.
    fn args(&self, invocation: &Invocation<'_>) -> Vec<String> {
        let paths = &self.paths;
        let mut args = vec![
            "-cp".to_string(),
            self.tool_classpath.clone(),
            "com.google.devtools.ksp.cmdline.KSPJvmMain".to_string(),
            format!("-jvm-target={}", invocation.java_target),
            format!("-module-name={}", invocation.module_name),
            format!("-source-roots={}", self.source_roots),
            format!("-project-base-dir={}", self.ap.project_dir.to_string_lossy()),
            format!("-output-base-dir={}", paths.root.to_string_lossy()),
            format!("-caches-dir={}", paths.caches.to_string_lossy()),
            format!("-class-output-dir={}", paths.classes.to_string_lossy()),
            format!("-kotlin-output-dir={}", paths.kotlin.to_string_lossy()),
            format!("-java-output-dir={}", paths.java.to_string_lossy()),
            format!("-resource-output-dir={}", paths.resources.to_string_lossy()),
            "-language-version=2.0".to_string(),
            "-api-version=2.0".to_string(),
            "-incremental=true".to_string(),
        ];
        args.extend(incremental_args(invocation.changed_sources));

        if !invocation.options.is_empty() {
            let options: Vec<String> = invocation
                .options
                .iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect();
            args.push(format!("-processor-options={}", options.join(":")));
        }

        let libraries = to_classpath_string(self.ap.library_jars);
        if !libraries.is_empty() {
            args.push(format!("-libraries={libraries}"));
        }

        // The processor classpath is positional, and last.
        args.push(self.processor_classpath.clone());
        args
    }

    /// Relay the diagnostics, then report whether anything was generated.
    fn interpret(&self, output: &std::process::Output) -> miette::Result<bool> {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        relay_diagnostics(&stderr, &stdout);

        if !output.status.success() {
            return Err(KargoError::Compilation {
                message: format!(
                    "KSP2 annotation processing failed (exit code {}):\n{stderr}",
                    output.status.code().unwrap_or(-1)
                ),
            }
            .into());
        }

        Ok(self.paths.produced_kotlin())
    }
}

/// The `-modified-sources` and `-removed-sources` arguments.
///
/// KSP2 distinguishes the two, and a path that no longer exists is a removal
/// rather than a modification -- telling it otherwise leaves the output of a
/// deleted source in place.
fn incremental_args(changed: Option<&[PathBuf]>) -> Vec<String> {
    let Some(changed) = changed.filter(|paths| !paths.is_empty()) else {
        return Vec::new();
    };

    let (modified, removed): (Vec<_>, Vec<_>) = changed.iter().partition(|path| path.exists());
    let render = |paths: Vec<&PathBuf>| {
        paths
            .iter()
            .map(|path| path.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(separator())
    };

    let mut args = Vec::new();
    if !modified.is_empty() {
        args.push(format!("-modified-sources={}", render(modified)));
    }
    if !removed.is_empty() {
        args.push(format!("-removed-sources={}", render(removed)));
    }
    args
}

/// Pass KSP2's own warnings and errors through, in the shape editors parse.
fn relay_diagnostics(stderr: &str, stdout: &str) {
    for line in diagnostics(stderr, stdout) {
        ui::diagnostic(line);
    }
}

/// The diagnostic lines worth relaying.
///
/// Two are dropped: KSP2 reports a worker exiting and a bare `AssertionError`
/// on runs that then succeed, and relaying those would have users chasing a
/// failure that did not happen.
fn diagnostics<'a>(stderr: &'a str, stdout: &'a str) -> Vec<&'a str> {
    stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .filter(|line| !line.contains("Worker exited due to exception"))
        .filter(|line| !line.contains("java.lang.AssertionError"))
        .filter(|line| line.starts_with("w:") || line.starts_with("e:"))
        .collect()
}

fn separator() -> &'static str {
    if cfg!(windows) {
        ";"
    } else {
        ":"
    }
}

#[cfg(test)]
mod tests {
    use kargo_maven::cache::LocalCache;

    use super::super::{ProcessorInfo, ProcessorKind};
    use super::*;

    fn ksp1() -> KspToolchain {
        KspToolchain::Ksp1 {
            cmdline_jar: PathBuf::from("cmdline.jar"),
            api_jar: PathBuf::from("api.jar"),
        }
    }

    fn ksp2() -> KspToolchain {
        KspToolchain::Ksp2 {
            aa_jar: PathBuf::from("aa.jar"),
            api_jar: PathBuf::from("api.jar"),
            common_deps_jar: PathBuf::from("common-deps.jar"),
            coroutines_jar: PathBuf::from("coroutines.jar"),
        }
    }

    fn processor() -> ProcessorInfo {
        ProcessorInfo {
            name: "codegen".to_string(),
            group: "com.example".to_string(),
            artifact: "codegen-ksp".to_string(),
            version: "1.0.0".to_string(),
            kind: ProcessorKind::Ksp,
        }
    }

    fn invocation(options: &BTreeMap<String, String>) -> Invocation<'_> {
        Invocation {
            java_target: "21",
            module_name: "demo",
            options,
            changed_sources: None,
        }
    }

    /// A project a [`Run`] can be prepared over, with each thing `prepare`
    /// insists on added only when a test wants it there.
    struct Project {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        generated: PathBuf,
        cache: LocalCache,
        sources: Vec<PathBuf>,
        processors: Vec<ProcessorInfo>,
        libraries: Vec<PathBuf>,
    }

    impl Project {
        fn new() -> Self {
            let tmp = tempfile::tempdir().expect("a temp dir is available");
            let root = tmp.path().to_path_buf();
            Self {
                cache: LocalCache::new(&root),
                generated: root.join("build").join("generated"),
                sources: Vec::new(),
                processors: Vec::new(),
                libraries: Vec::new(),
                root,
                _tmp: tmp,
            }
        }

        /// Declare a KSP processor without fetching it.
        fn declaring_a_processor(mut self) -> Self {
            self.processors.push(processor());
            self
        }

        /// Declare a KSP processor and put its JAR in the cache.
        fn with_cached_processor(mut self) -> Self {
            let p = processor();
            self.cache
                .put_jar(&p.group, &p.artifact, &p.version, None, b"jar")
                .expect("the temp cache is writable");
            self.processors.push(p);
            self
        }

        /// A source directory that exists on disk, which is the third thing
        /// `prepare` requires.
        fn with_source_dir(mut self) -> Self {
            let dir = self.root.join("src");
            std::fs::create_dir_all(&dir).expect("the temp dir is writable");
            self.sources.push(dir);
            self
        }

        fn with_library_jar(mut self) -> Self {
            self.libraries.push(self.root.join("lib").join("dep.jar"));
            self
        }

        fn ap(&self) -> ApContext<'_> {
            ApContext {
                processors: &self.processors,
                cache: &self.cache,
                sources: &self.sources,
                library_jars: &self.libraries,
                processor_scope_jars: &[],
                all_processor_jars: &[],
                kotlin_home: &self.root,
                jdk_home: &self.root,
                project_dir: &self.root,
                generated_dir: &self.generated,
            }
        }
    }

    /// A finished process with a given exit code, which has no portable
    /// constructor of its own.
    fn finished(code: i32, stderr: &str) -> std::process::Output {
        std::process::Output {
            status: exit_status(code),
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    #[cfg(unix)]
    fn exit_status(code: i32) -> std::process::ExitStatus {
        use std::os::unix::process::ExitStatusExt;

        // A wait status carries the exit code in its second byte.
        std::process::ExitStatus::from_raw(code << 8)
    }

    #[cfg(windows)]
    fn exit_status(code: i32) -> std::process::ExitStatus {
        use std::os::windows::process::ExitStatusExt;

        std::process::ExitStatus::from_raw(code.unsigned_abs())
    }

    #[test]
    fn no_run_is_prepared_for_a_ksp1_toolchain() {
        let project = Project::new().with_cached_processor().with_source_dir();
        let ap = project.ap();

        let run = Run::prepare(&ksp1(), &ap).expect("a KSP1 toolchain is not a failure");

        assert!(
            run.is_none(),
            "KSP1 runs inside the compilation, so there is no separate process to prepare"
        );
    }

    #[test]
    fn no_run_is_prepared_when_the_processor_is_not_cached() {
        let project = Project::new().declaring_a_processor().with_source_dir();
        let ap = project.ap();

        let run = Run::prepare(&ksp2(), &ap).expect("an unfetched processor is not a failure");

        assert!(
            run.is_none(),
            "there is nothing to load the processor from, so the pass is skipped rather than failed"
        );
    }

    #[test]
    fn no_run_is_prepared_when_no_source_directory_exists() {
        let project = Project::new().with_cached_processor();
        let ap = project.ap();

        let run = Run::prepare(&ksp2(), &ap).expect("a source set with no directory yet is not a failure");

        assert!(
            run.is_none(),
            "KSP2 refuses an empty -source-roots, so the pass is skipped"
        );
    }

    #[test]
    fn a_prepared_run_creates_the_directories_ksp_will_not() {
        let project = Project::new().with_cached_processor().with_source_dir();
        let ap = project.ap();

        let run = Run::prepare(&ksp2(), &ap)
            .expect("a cached processor and a source directory are all it needs")
            .expect("a run is prepared");

        for dir in run.paths.generated().into_iter().chain([&run.paths.caches]) {
            assert!(
                dir.is_dir(),
                "KSP2 does not create its own output directories, so {} must exist",
                dir.display()
            );
        }
    }

    #[test]
    fn the_arguments_name_every_output_directory_and_end_with_the_processors() {
        let project = Project::new()
            .with_cached_processor()
            .with_source_dir()
            .with_library_jar();
        let ap = project.ap();
        let run = Run::prepare(&ksp2(), &ap)
            .expect("a cached processor and a source directory are all it needs")
            .expect("a run is prepared");

        let args = run.args(&invocation(&BTreeMap::new()));

        for flag in [
            "-output-base-dir=",
            "-caches-dir=",
            "-class-output-dir=",
            "-kotlin-output-dir=",
            "-java-output-dir=",
            "-resource-output-dir=",
            "-source-roots=",
            "-libraries=",
        ] {
            assert!(
                args.iter().any(|a| a.starts_with(flag)),
                "KSP2 defaults `{flag}` to somewhere this build does not read: {args:?}"
            );
        }
        assert!(
            args.windows(2).any(|w| w[0] == "-cp" && w[1] == run.tool_classpath),
            "KSP2 runs from its own JARs, which are passed to java rather than to it: {args:?}"
        );
        assert_eq!(
            args.last().map(String::as_str),
            Some(run.processor_classpath.as_str()),
            "the processor classpath is positional, so anything after it is read as part of it"
        );
    }

    #[test]
    fn declared_options_reach_the_processor_as_one_colon_separated_argument() {
        let project = Project::new().with_cached_processor().with_source_dir();
        let ap = project.ap();
        let run = Run::prepare(&ksp2(), &ap)
            .expect("a cached processor and a source directory are all it needs")
            .expect("a run is prepared");
        let options = BTreeMap::from([
            ("KOIN_CONFIG_CHECK".to_string(), "true".to_string()),
            ("room.schemaLocation".to_string(), "schemas".to_string()),
        ]);

        let args = run.args(&invocation(&options));

        assert!(
            args.contains(&"-processor-options=KOIN_CONFIG_CHECK=true:room.schemaLocation=schemas".to_string()),
            "every `[ksp]` option has to arrive in the one argument KSP2 reads them from: {args:?}"
        );
    }

    #[test]
    fn resetting_the_output_keeps_the_incremental_caches() {
        let project = Project::new().with_cached_processor().with_source_dir();
        let ap = project.ap();
        let run = Run::prepare(&ksp2(), &ap)
            .expect("a cached processor and a source directory are all it needs")
            .expect("a run is prepared");
        let stale = run.paths.kotlin.join("Stale.kt");
        std::fs::write(&stale, "class Stale").expect("the temp dir is writable");
        let state = run.paths.caches.join("state.bin");
        std::fs::write(&state, "state").expect("the temp dir is writable");

        run.reset_output();

        assert!(
            !stale.exists(),
            "an aggregating processor rewrites one file from many inputs, so last run's output must not survive"
        );
        assert!(
            state.exists(),
            "clearing the caches too would make every pass a full pass"
        );
    }

    #[test]
    fn a_failed_pass_reports_the_exit_code_and_what_ksp_said() {
        let project = Project::new().with_cached_processor().with_source_dir();
        let ap = project.ap();
        let run = Run::prepare(&ksp2(), &ap)
            .expect("a cached processor and a source directory are all it needs")
            .expect("a run is prepared");

        let err = run
            .interpret(&finished(2, "e: Main.kt:1:1 unresolved reference"))
            .expect_err("a non-zero exit is a failed pass");

        let message = format!("{err:?}");
        assert!(
            message.contains("exit code 2"),
            "the exit code is the only clue KSP2 gives: {message}"
        );
        assert!(
            message.contains("unresolved reference"),
            "KSP2's own diagnostics are the explanation the user needs: {message}"
        );
    }

    #[test]
    fn a_successful_pass_reports_only_whether_it_generated_kotlin() {
        let project = Project::new().with_cached_processor().with_source_dir();
        let ap = project.ap();
        let run = Run::prepare(&ksp2(), &ap)
            .expect("a cached processor and a source directory are all it needs")
            .expect("a run is prepared");

        assert!(
            !run.interpret(&finished(0, ""))
                .expect("a zero exit is a successful pass"),
            "a processor that generated nothing must not trigger a second compilation"
        );

        std::fs::write(run.paths.kotlin.join("Generated.kt"), "class Generated").expect("the temp dir is writable");
        assert!(
            run.interpret(&finished(0, ""))
                .expect("a zero exit is a successful pass"),
            "generated Kotlin has to be compiled, so the caller is told it exists"
        );
    }

    #[test]
    fn the_incremental_arguments_separate_what_was_removed_from_what_changed() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let present = tmp.path().join("Present.kt");
        std::fs::write(&present, "fun main() {}").expect("the temp dir is writable");
        let deleted = tmp.path().join("Deleted.kt");

        let args = incremental_args(Some(&[present, deleted]));

        assert_eq!(
            args.len(),
            2,
            "a modified source and a deleted one are two different arguments: {args:?}"
        );
        assert!(
            args[0].starts_with("-modified-sources=") && args[0].contains("Present.kt"),
            "a source still on disk is a modification: {args:?}"
        );
        assert!(
            args[1].starts_with("-removed-sources=") && args[1].contains("Deleted.kt"),
            "a path that no longer exists is a removal, or the output generated from it stays behind: {args:?}"
        );
    }

    #[test]
    fn nothing_changed_means_no_incremental_arguments() {
        assert!(incremental_args(None).is_empty(), "a full pass passes neither list");
        assert!(
            incremental_args(Some(&[])).is_empty(),
            "an empty change set is a full pass, not an empty argument"
        );
    }

    #[test]
    fn only_compiler_diagnostics_are_relayed() {
        let stderr =
            "  e: Main.kt:1:1 unresolved reference\nWorker exited due to exception\njava.lang.AssertionError\nstarting";
        let stdout = "w: Main.kt:2:2 deprecated";

        let lines = diagnostics(stderr, stdout);

        assert_eq!(
            lines,
            vec!["e: Main.kt:1:1 unresolved reference", "w: Main.kt:2:2 deprecated"],
            "KSP2 reports a worker exit and a bare AssertionError on runs that then succeed, \
             and relaying those sends users after a failure that did not happen"
        );
    }

    #[test]
    fn a_ksp1_toolchain_runs_nothing_standalone() {
        let project = Project::new().with_cached_processor().with_source_dir();
        let ap = project.ap();

        let generated = run_ksp2_standalone(&ksp1(), &ap, &invocation(&BTreeMap::new()))
            .expect("a KSP1 toolchain is not a failure here");

        assert!(
            !generated,
            "the KSP1 pass is the compilation itself, which this function does not run"
        );
    }
}
