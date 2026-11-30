//! KAPT (Kotlin Annotation Processing Tool) execution.
//!
//! One `kotlinc` pass in `stubsAndApt` mode before the main compilation: the
//! plugin writes a Java stub per Kotlin source, javac runs the processors over
//! the stubs, and what they generate lands in `generated/kapt/sources` for the
//! main compilation to pick up.
//!
//! KAPT is deprecated upstream in favour of [`ksp`](super::ksp), which is the
//! path to prefer.
//!
//! [`diagnose`] reads kapt's output back to say which processor failed.

use std::collections::BTreeMap;
use std::path::PathBuf;

use kargo_util::errors::KargoError;

use super::{ProcessorInfo, ProcessorKind};
use crate::classpath;
use kargo_util::ui;

const KAPT_PLUGIN_ID: &str = "org.jetbrains.kotlin.kapt3";

mod diagnose;

#[expect(
    clippy::module_name_repetitions,
    reason = "`plugins` re-exports `kapt` and `ksp` with a glob, so these names share one \
              namespace with each other and with `plugins`' own processor types: `plugins::Paths` and \
              `plugins::Toolchain` would not say which processor they belong to. Dropping those two \
              globs is what would make the module path carry the word, and is its own change."
)]
pub use diagnose::kapt_processor_label;
use diagnose::{classify_failure, unloadable_processor};

/// Where a KAPT pass writes, under a target's `generated/` directory.
#[expect(
    clippy::module_name_repetitions,
    reason = "`plugins` re-exports `kapt` and `ksp` with a glob, so these names share one \
              namespace with each other and with `plugins`' own processor types: `plugins::Paths` and \
              `plugins::Toolchain` would not say which processor they belong to. Dropping those two \
              globs is what would make the module path carry the word, and is its own change."
)]
pub struct KaptPaths {
    /// Sources the processors generated. Joins the main compilation.
    pub sources: PathBuf,
    /// Classes javac emitted while processing. Not used for the build output.
    pub classes: PathBuf,
    /// Java stubs generated from the Kotlin sources. Kept, because they are
    /// what a processor sees when it misreads a declaration.
    pub stubs: PathBuf,
}

impl KaptPaths {
    /// Derive the layout from a target's `generated/` directory.
    pub fn new(generated_dir: &std::path::Path) -> Self {
        let root = generated_dir.join("kapt");
        Self {
            sources: root.join("sources"),
            classes: root.join("classes"),
            stubs: root.join("stubs"),
        }
    }
}

/// One KAPT pass: the processors it will run, the jars they load from, and
/// where its output goes.
///
/// Assembling this is most of what the pass does, and the two jar lists are
/// deliberately different -- see [`Pass::prepare`].
struct Pass<'a> {
    ap: &'a super::ApContext<'a>,
    plugin_jar: PathBuf,
    /// The jars the processors load from, which is wider and every part of it
    /// load-bearing: a jar two processors need resolves into one scope, a
    /// processor's own dependency often resolves as `compile`, and a processor
    /// written in Kotlin needs the stdlib that ships with the toolchain.
    loading_classpath: Vec<PathBuf>,
    paths: KaptPaths,
    processors: Vec<&'a ProcessorInfo>,
    /// The processor classes found in the declared jars and this scope's --
    /// deliberately not the wider loading classpath, so a KSP processor in
    /// the same build never runs as a javax one. These become the explicit
    /// `processors` option.
    classes: Vec<(String, PathBuf)>,
}

/// Run the KAPT pass. Returns whether any processor generated sources.
pub fn run_kapt_pass(
    ap: &super::ApContext<'_>,
    profile: &kargo_core::profile::Profile,
    kapt_options: &BTreeMap<String, String>,
    java_target: &str,
) -> miette::Result<bool> {
    let Some(pass) = Pass::prepare(ap)? else {
        return Ok(false);
    };

    // Before the empty-source check, not after: a project whose sources have
    // all been deleted still needs last pass's output cleared, or the main
    // compilation keeps compiling generated code for declarations that are
    // gone.
    pass.clear_output();
    if ap.sources.is_empty() {
        return Ok(false);
    }

    let args = pass.args(profile, kapt_options, java_target);
    let output = pass.invoke(&args)?;
    pass.interpret(&output)
}

impl<'a> Pass<'a> {
    /// Everything the pass needs, or `None` when there is nothing to run:
    /// no KAPT processor is declared, or none of them is in the cache.
    fn prepare(ap: &'a super::ApContext<'a>) -> miette::Result<Option<Self>> {
        let processors: Vec<&ProcessorInfo> = ap.processors.iter().filter(|p| p.kind == ProcessorKind::Kapt).collect();
        if processors.is_empty() {
            return Ok(None);
        }

        let declared: Vec<PathBuf> = processors
            .iter()
            .filter_map(|p| ap.cache.get_jar(&p.group, &p.artifact, &p.version, None))
            .collect();
        if declared.is_empty() {
            return Ok(None);
        }

        let plugin_jar = ap.kotlin_home.join("lib").join("kotlin-annotation-processing.jar");
        if !plugin_jar.is_file() {
            return Err(KargoError::MissingTool {
                tool: "KAPT plugin JAR".to_string(),
                path: plugin_jar.display().to_string(),
            }
            .into());
        }

        let discovery_jars = extend_unique(declared, ap.processor_scope_jars.iter());
        let loading = extend_unique(
            discovery_jars.clone(),
            ap.all_processor_jars.iter().chain(ap.library_jars),
        );

        Ok(Some(Self {
            classes: discover_processor_classes(&discovery_jars),
            loading_classpath: crate::classpath::with_stdlib(&loading, ap.kotlin_home),
            paths: KaptPaths::new(ap.generated_dir),
            plugin_jar,
            processors,
            ap,
        }))
    }

    /// Start every pass from empty.
    ///
    /// Every pass is a full pass, so a file generated for a declaration that
    /// has since been deleted would otherwise keep compiling into the build.
    fn clear_output(&self) {
        for dir in [&self.paths.sources, &self.paths.classes, &self.paths.stubs] {
            if dir.is_dir() {
                if let Err(e) = std::fs::remove_dir_all(dir) {
                    tracing::warn!("Failed to clear KAPT directory {}: {e}", dir.display());
                }
            }
            if let Err(e) = std::fs::create_dir_all(dir) {
                tracing::warn!("Failed to create KAPT directory {}: {e}", dir.display());
            }
        }
    }

    /// `stubsAndApt` stops before code generation, so nothing the build uses
    /// lands here. kotlinc still insists on an output destination.
    fn throwaway_output(&self) -> PathBuf {
        self.ap.generated_dir.join("kapt").join("kapt_classes")
    }

    /// The `kotlinc` arguments for the pass.
    fn args(
        &self,
        profile: &kargo_core::profile::Profile,
        kapt_options: &BTreeMap<String, String>,
        java_target: &str,
    ) -> Vec<String> {
        let mut args = vec![format!("-Xplugin={}", self.plugin_jar.to_string_lossy())];

        // `apclasspath` takes one JAR per occurrence -- the plugin reads each
        // value as a single path, so a separator-joined list is one unopenable
        // entry.
        for jar in &self.loading_classpath {
            args.push(plugin_option("apclasspath", &jar.to_string_lossy()));
        }

        args.push(plugin_option("sources", &self.paths.sources.to_string_lossy()));
        args.push(plugin_option("classes", &self.paths.classes.to_string_lossy()));
        args.push(plugin_option("stubs", &self.paths.stubs.to_string_lossy()));
        args.push(plugin_option("aptMode", "stubsAndApt"));
        // Without this, a reference to a generated type -- the reason to reach
        // for KAPT at all -- stays an `error.NonExistentClass` stub and fails
        // to resolve.
        args.push(plugin_option("correctErrorTypes", "true"));
        // Diagnostics against the Kotlin source, not the stub nobody wrote.
        args.push(plugin_option("mapDiagnosticLocations", "true"));
        // With the explicit `processors` list below, this is what keeps a
        // processor some unrelated dependency registers from running.
        args.push(plugin_option("includeCompileClasspath", "false"));

        if !self.classes.is_empty() {
            let names: Vec<&str> = self.classes.iter().map(|(c, _)| c.as_str()).collect();
            args.push(plugin_option("processors", &names.join(",")));
        }

        for (key, value) in kapt_options {
            args.push(plugin_option("apOption", &format!("{key}={value}")));
        }
        args.extend(
            profile
                .compiler_args
                .iter()
                .filter(|arg| arg.contains("Xplugin"))
                .cloned(),
        );

        args.push("-jvm-target".to_string());
        args.push(java_target.to_string());

        if !self.ap.library_jars.is_empty() {
            args.push("-classpath".to_string());
            args.push(classpath::string_with_stdlib(self.ap.library_jars, self.ap.kotlin_home));
        }

        args.push("-d".to_string());
        args.push(self.throwaway_output().to_string_lossy().to_string());
        args.extend(self.ap.sources.iter().map(|src| src.to_string_lossy().to_string()));
        args
    }

    /// Spawn `kotlinc` for the pass.
    fn invoke(&self, args: &[String]) -> miette::Result<std::process::Output> {
        let throwaway = self.throwaway_output();
        if let Err(e) = std::fs::create_dir_all(&throwaway) {
            tracing::warn!("Failed to create KAPT throwaway directory {}: {e}", throwaway.display());
        }

        let kotlinc = kargo_toolchain::discovery::launcher(self.ap.kotlin_home, "kotlinc");
        tracing::debug!("kapt: {} {}", kotlinc.display(), args.join(" "));

        // An argfile, not the command line: one `apclasspath` per JAR passes
        // Windows' 8191-character limit at about two dozen dependencies.
        let argfile = self.ap.generated_dir.join("kapt").join("kapt-args.txt");
        let argfile_arg = crate::argfile::write(&argfile, args)?;

        let output = kargo_util::process::CommandBuilder::new(kotlinc.to_string_lossy().to_string())
            .arg(argfile_arg)
            .exec()
            .map_err(|e| KargoError::ProcessSpawn {
                program: "kapt".to_string(),
                message: e.to_string(),
            });

        if let Err(e) = std::fs::remove_dir_all(&throwaway) {
            tracing::warn!("Failed to remove KAPT throwaway directory {}: {e}", throwaway.display());
        }
        Ok(output?)
    }

    /// Whether the pass generated anything, or the error explaining why not.
    ///
    /// A processor that failed to load is an error even on a zero exit: kapt
    /// reports it and carries on, which would otherwise look like a pass that
    /// simply generated nothing.
    fn interpret(&self, output: &std::process::Output) -> miette::Result<bool> {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let combined = format!("{stdout}\n{stderr}");

        if !output.status.success() {
            // kapt's own output, relayed so its diagnostics reach the user intact.
            ui::relay_stderr(&stdout);
            ui::relay_stderr(&stderr);
            return Err(classify_failure(&combined, &self.processors, &self.classes).into());
        }

        if let Some(err) = unloadable_processor(&combined, &self.processors, &self.classes) {
            return Err(err.into());
        }

        Ok(self.paths.sources.is_dir() && walkdir_has_java(&self.paths.sources))
    }
}

/// Append the jars not already present, preserving order.
fn extend_unique<'a>(mut jars: Vec<PathBuf>, extra: impl Iterator<Item = &'a PathBuf>) -> Vec<PathBuf> {
    for jar in extra {
        if !jars.contains(jar) {
            jars.push(jar.clone());
        }
    }
    jars
}

fn plugin_option(key: &str, value: &str) -> String {
    format!("-P=plugin:{KAPT_PLUGIN_ID}:{key}={value}")
}

/// Annotation processor classes declared by the JARs on the processor
/// classpath, each paired with the JAR that registered it.
fn discover_processor_classes(jars: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut classes = Vec::new();
    for jar in jars {
        let Ok(file) = std::fs::File::open(jar) else {
            continue;
        };
        let Ok(mut archive) = zip::ZipArchive::new(file) else {
            continue;
        };
        let Ok(mut entry) = archive.by_name("META-INF/services/javax.annotation.processing.Processor") else {
            continue;
        };
        let mut buf = String::new();
        if std::io::Read::read_to_string(&mut entry, &mut buf).is_ok() {
            for line in buf.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    classes.push((trimmed.to_string(), jar.clone()));
                }
            }
        }
    }
    classes
}

/// Whether `dir` holds a `.java` file at any depth. KAPT only needs a javac pass when it generated
/// Java.
pub fn walkdir_has_java(dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if walkdir_has_java(&p) {
                return true;
            }
        } else if p.extension().is_some_and(|ext| ext == "java") {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kapt_processor() -> ProcessorInfo {
        ProcessorInfo {
            name: "dagger".into(),
            group: "com.google.dagger".into(),
            artifact: "dagger-compiler".into(),
            version: "2.51".into(),
            kind: ProcessorKind::Kapt,
        }
    }

    fn ksp_processor() -> ProcessorInfo {
        ProcessorInfo {
            kind: ProcessorKind::Ksp,
            ..kapt_processor()
        }
    }

    /// A project whose cache and toolchain can be filled in piece by piece,
    /// which is how `prepare`'s exits are reached one at a time.
    struct Project {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        kotlin_home: PathBuf,
        generated: PathBuf,
        cache: kargo_maven::cache::LocalCache,
        sources: Vec<PathBuf>,
    }

    impl Project {
        fn new() -> Self {
            let tmp = tempfile::tempdir().expect("a temp dir is available");
            let root = tmp.path().to_path_buf();
            let source = root.join("src").join("Main.kt");
            if let Some(parent) = source.parent() {
                std::fs::create_dir_all(parent).expect("the temp dir is writable");
            }
            std::fs::write(&source, "fun main() {}").expect("the temp dir is writable");
            Self {
                kotlin_home: root.join("kotlin"),
                generated: root.join("build").join("generated"),
                cache: kargo_maven::cache::LocalCache::new(&root),
                sources: vec![source],
                root,
                _tmp: tmp,
            }
        }

        /// Put a processor's jar where `LocalCache` looks for it.
        fn cache_processor(&self, p: &ProcessorInfo, services: Option<&str>) {
            let jar = self
                .root
                .join(".kargo")
                .join("dependencies")
                .join(p.group.replace('.', "/"))
                .join(&p.artifact)
                .join(&p.version)
                .join(format!("{}-{}.jar", p.artifact, p.version));
            jar_declaring(&jar, services);
        }

        /// The plugin jar `prepare` insists on.
        fn install_plugin_jar(&self) {
            let jar = self.kotlin_home.join("lib").join("kotlin-annotation-processing.jar");
            if let Some(parent) = jar.parent() {
                std::fs::create_dir_all(parent).expect("the temp dir is writable");
            }
            std::fs::write(&jar, "jar").expect("the temp dir is writable");
        }

        fn ap<'a>(&'a self, processors: &'a [ProcessorInfo]) -> super::super::ApContext<'a> {
            super::super::ApContext {
                processors,
                cache: &self.cache,
                sources: &self.sources,
                library_jars: &[],
                processor_scope_jars: &[],
                all_processor_jars: &[],
                kotlin_home: &self.kotlin_home,
                jdk_home: &self.root,
                project_dir: &self.root,
                generated_dir: &self.generated,
            }
        }
    }

    #[test]
    fn no_pass_is_prepared_when_no_kapt_processor_is_declared() {
        let project = Project::new();
        let processors = [ksp_processor()];

        let ap = project.ap(&processors);
        let pass = Pass::prepare(&ap).expect("declaring none is not a failure");

        assert!(
            pass.is_none(),
            "a KSP-only project must not run a KAPT pass, however its jars resolve"
        );
    }

    #[test]
    fn no_pass_is_prepared_when_the_processor_is_not_cached() {
        let project = Project::new();
        let processors = [kapt_processor()];

        let ap = project.ap(&processors);
        let pass = Pass::prepare(&ap).expect("an unfetched processor is not a failure");

        assert!(
            pass.is_none(),
            "there is nothing to load the processor from, so the pass is skipped rather than failed"
        );
    }

    #[test]
    fn a_missing_plugin_jar_names_the_tool_that_is_absent() {
        let project = Project::new();
        let processors = [kapt_processor()];
        project.cache_processor(&processors[0], None);

        let ap = project.ap(&processors);
        let err = Pass::prepare(&ap)
            .err()
            .expect("a toolchain that cannot run KAPT at all is a failure");

        assert!(
            format!("{err:?}").contains("KAPT plugin JAR"),
            "a toolchain without the plugin is a real failure, and has to say which tool, got: {err:?}"
        );
    }

    #[test]
    fn a_prepared_pass_finds_the_processor_classes_its_jar_registers() {
        let project = Project::new();
        let processors = [kapt_processor()];
        project.cache_processor(&processors[0], Some("dagger.internal.codegen.ComponentProcessor\n"));
        project.install_plugin_jar();

        let ap = project.ap(&processors);
        let pass = Pass::prepare(&ap)
            .expect("a cached processor and a plugin jar are all it needs")
            .expect("a pass is prepared");

        assert_eq!(
            pass.classes.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(),
            vec!["dagger.internal.codegen.ComponentProcessor"],
            "the explicit `processors` option comes from what the jar registers"
        );
    }

    #[test]
    fn the_arguments_pass_one_apclasspath_entry_per_jar() {
        let project = Project::new();
        let processors = [kapt_processor()];
        project.cache_processor(&processors[0], None);
        project.install_plugin_jar();
        let ap = project.ap(&processors);
        let pass = Pass::prepare(&ap)
            .expect("a cached processor and a plugin jar are all it needs")
            .expect("a pass is prepared");

        let args = pass.args(&kargo_core::profile::Profile::dev(), &BTreeMap::new(), "21");

        let apclasspath = args.iter().filter(|a| a.contains("apclasspath")).count();
        assert_eq!(
            apclasspath,
            pass.loading_classpath.len(),
            "the plugin reads each value as a single path, so a joined list is one unopenable entry"
        );
        assert!(
            args.iter().any(|a| a.contains("aptMode=stubsAndApt")),
            "the pass generates stubs and runs processors, nothing more"
        );
        assert!(
            args.iter().any(|a| a.contains("correctErrorTypes=true")),
            "without this a reference to a generated type stays an unresolvable stub"
        );
    }

    #[test]
    fn the_arguments_carry_the_java_release_and_the_declared_options() {
        let project = Project::new();
        let processors = [kapt_processor()];
        project.cache_processor(&processors[0], None);
        project.install_plugin_jar();
        let ap = project.ap(&processors);
        let pass = Pass::prepare(&ap)
            .expect("a cached processor and a plugin jar are all it needs")
            .expect("a pass is prepared");
        let options = BTreeMap::from([("dagger.fastInit".to_string(), "enabled".to_string())]);

        let args = pass.args(&kargo_core::profile::Profile::dev(), &options, "17");

        assert!(
            args.windows(2).any(|w| w[0] == "-jvm-target" && w[1] == "17"),
            "the stubs have to target the same release as the main compilation"
        );
        assert!(
            args.iter().any(|a| a.contains("apOption=dagger.fastInit=enabled")),
            "a processor option the manifest declares has to reach the processor, got: {args:?}"
        );
    }

    #[test]
    fn clearing_the_output_removes_what_a_previous_pass_generated() {
        let project = Project::new();
        let processors = [kapt_processor()];
        project.cache_processor(&processors[0], None);
        project.install_plugin_jar();
        let ap = project.ap(&processors);
        let pass = Pass::prepare(&ap)
            .expect("a cached processor and a plugin jar are all it needs")
            .expect("a pass is prepared");

        let stale = pass.paths.sources.join("Stale.java");
        std::fs::create_dir_all(&pass.paths.sources).expect("the temp dir is writable");
        std::fs::write(&stale, "class Stale {}").expect("the temp dir is writable");

        pass.clear_output();

        assert!(
            !stale.exists(),
            "every pass is a full pass, so output for a declaration that is gone must not survive"
        );
        assert!(
            pass.paths.sources.is_dir(),
            "the directory itself has to exist for the plugin to write into"
        );
    }

    fn jar_declaring(path: &std::path::Path, services: Option<&str>) {
        use std::io::Write;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp dir is writable");
        }
        let file = std::fs::File::create(path).expect("the temp file is writable");
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/MANIFEST.MF", options)
            .expect("a zip entry can be started");
        zip.write_all(b"Manifest-Version: 1.0\n").expect("writable");
        if let Some(services) = services {
            zip.start_file("META-INF/services/javax.annotation.processing.Processor", options)
                .expect("a zip entry can be started");
            zip.write_all(services.as_bytes()).expect("writable");
        }
        zip.finish().expect("the zip can be finalised");
    }

    #[test]
    fn plugin_options_carry_the_kapt_plugin_id() {
        assert_eq!(
            plugin_option("aptMode", "stubsAndApt"),
            "-P=plugin:org.jetbrains.kotlin.kapt3:aptMode=stubsAndApt"
        );
    }

    #[test]
    fn processor_classes_are_read_from_the_service_loader_file() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let jar = tmp.path().join("dagger-compiler-2.51.jar");
        jar_declaring(
            &jar,
            Some(
                "# the processors this jar registers\n\
                 dagger.internal.codegen.ComponentProcessor\n\
                 \n\
                 dagger.internal.codegen.ModuleProcessor\n",
            ),
        );

        let classes = discover_processor_classes(std::slice::from_ref(&jar));

        assert_eq!(
            classes,
            vec![
                ("dagger.internal.codegen.ComponentProcessor".to_string(), jar.clone()),
                ("dagger.internal.codegen.ModuleProcessor".to_string(), jar),
            ],
            "comments and blank lines are not class names"
        );
    }

    #[test]
    fn a_jar_registering_no_processor_contributes_nothing() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let jar = tmp.path().join("plain-lib-1.0.jar");
        jar_declaring(&jar, None);

        assert!(
            discover_processor_classes(&[jar]).is_empty(),
            "an ordinary dependency on the processor path registers nothing"
        );
    }

    #[test]
    fn an_unreadable_or_corrupt_jar_is_skipped() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let corrupt = tmp.path().join("corrupt.jar");
        std::fs::write(&corrupt, b"not a zip").expect("the temp file is writable");

        let classes = discover_processor_classes(&[corrupt, tmp.path().join("absent.jar")]);

        assert!(
            classes.is_empty(),
            "attribution is best-effort, so a bad JAR must not fail the build"
        );
    }

    #[test]
    fn classes_from_several_jars_keep_their_own_jar() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let first = tmp.path().join("dagger-compiler-2.51.jar");
        let second = tmp.path().join("auto-value-1.10.jar");
        jar_declaring(&first, Some("dagger.internal.codegen.ComponentProcessor\n"));
        jar_declaring(&second, Some("com.google.auto.value.processor.AutoValueProcessor\n"));

        let classes = discover_processor_classes(&[first.clone(), second.clone()]);

        assert_eq!(classes.len(), 2);
        assert_eq!(classes[0].1, first);
        assert_eq!(
            classes[1].1, second,
            "each class has to carry the JAR it came from, or attribution picks \
             the wrong processor"
        );
    }
}
