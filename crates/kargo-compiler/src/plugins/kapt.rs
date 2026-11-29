//! KAPT (Kotlin Annotation Processing Tool) execution.
//!
//! KAPT runs as a `kotlinc` compiler plugin in `stubsAndApt` mode, one pass
//! before the main compilation:
//!
//! 1. The plugin generates a Java stub for every Kotlin source — a signature-
//!    only `.java` file that javac can read.
//! 2. javac runs the annotation processors over those stubs.
//! 3. Whatever the processors generate lands in `generated/kapt/sources`, which
//!    the main compilation adds to its source set.
//!
//! References to types that do not exist yet are expected during step 1 — a
//! file importing `DaggerAppComponent` is the normal Dagger shape — so the pass
//! runs over every source and lets `correctErrorTypes` reconcile the stubs
//! against what the processors produced.
//!
//! KAPT is deprecated upstream in favour of KSP. Kargo runs it for processors
//! that have not migrated; [`ksp`](super::ksp) is the path to prefer.

use std::collections::BTreeMap;
use std::path::PathBuf;

use kargo_util::errors::KargoError;

use super::{ProcessorInfo, ProcessorKind};
use crate::classpath::classpath_string_with_stdlib;
use kargo_util::ui;

const KAPT_PLUGIN_ID: &str = "org.jetbrains.kotlin.kapt3";

/// Where a KAPT pass writes, under a target's `generated/` directory.
pub struct KaptPaths {
    /// Sources the processors generated. Joins the main compilation.
    pub sources: PathBuf,
    /// Classes javac emitted while processing. Not used for the build output.
    pub classes: PathBuf,
    /// Java stubs generated from the Kotlin sources. Kept for inspection —
    /// they are what a processor actually sees, so they are the first thing to
    /// look at when a processor misreads a declaration.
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

/// Run the KAPT pass. Returns whether any processor generated sources.
pub fn run_kapt_pass(
    ap: &super::ApContext<'_>,
    profile: &kargo_core::profile::Profile,
    kapt_options: &BTreeMap<String, String>,
    java_target: &str,
) -> miette::Result<bool> {
    let kapt_procs: Vec<&ProcessorInfo> = ap
        .processors
        .iter()
        .filter(|p| p.kind == ProcessorKind::Kapt)
        .collect();

    if kapt_procs.is_empty() {
        return Ok(false);
    }

    let declared_jars: Vec<PathBuf> = kapt_procs
        .iter()
        .filter_map(|p| ap.cache.get_jar(&p.group, &p.artifact, &p.version, None))
        .collect();

    if declared_jars.is_empty() {
        return Ok(false);
    }

    let kapt_plugin_jar = ap
        .kotlin_home
        .join("lib")
        .join("kotlin-annotation-processing.jar");
    if !kapt_plugin_jar.is_file() {
        return Err(KargoError::MissingTool {
            tool: "KAPT plugin JAR".to_string(),
            path: kapt_plugin_jar.display().to_string(),
        }
        .into());
    }

    // What `[kapt]` declares, plus everything the `kapt` scope pulled in for
    // it. Processor discovery looks at these JARs and no others, so a KSP
    // processor in the same build never runs as a javax one.
    let mut kapt_jars = declared_jars;
    for jar in ap.processor_scope_jars {
        if !kapt_jars.contains(jar) {
            kapt_jars.push(jar.clone());
        }
    }

    // The classpath the processors load from is wider, and each part of it is
    // load-bearing. The other processor scopes, because a JAR two processors
    // both need resolves into one scope (Dagger's KAPT processor loads
    // `symbol-processing-api`, which a KSP processor puts in the `ksp` scope).
    // The compile classpath, because a processor's own runtime dependency
    // lands in `compile` whenever the project depends on it too — Dagger's
    // annotations are the usual case. And the Kotlin stdlib, because a
    // processor written in Kotlin needs it in its own classloader and it ships
    // with the toolchain rather than being resolved.
    let mut processor_classpath = kapt_jars.clone();
    for jar in ap.all_processor_jars.iter().chain(ap.library_jars) {
        if !processor_classpath.contains(jar) {
            processor_classpath.push(jar.clone());
        }
    }
    let processor_classpath = crate::classpath::with_stdlib(&processor_classpath, ap.kotlin_home);

    let paths = KaptPaths::new(ap.generated_dir);
    for dir in [&paths.sources, &paths.classes, &paths.stubs] {
        // Every KAPT pass is a full pass, so last pass's output is stale by
        // definition. Left in place, a file generated for a declaration that
        // has since been deleted keeps compiling into the build.
        if dir.is_dir() {
            if let Err(e) = std::fs::remove_dir_all(dir) {
                tracing::warn!("Failed to clear KAPT directory {}: {e}", dir.display());
            }
        }
        if let Err(e) = std::fs::create_dir_all(dir) {
            tracing::warn!("Failed to create KAPT directory {}: {e}", dir.display());
        }
    }

    let mut args = vec![format!("-Xplugin={}", kapt_plugin_jar.to_string_lossy())];

    // `apclasspath` takes one JAR per occurrence — the plugin reads each value
    // as a single path, so a separator-joined list is one unopenable entry.
    for jar in &processor_classpath {
        args.push(plugin_option("apclasspath", &jar.to_string_lossy()));
    }

    args.push(plugin_option("sources", &paths.sources.to_string_lossy()));
    args.push(plugin_option("classes", &paths.classes.to_string_lossy()));
    args.push(plugin_option("stubs", &paths.stubs.to_string_lossy()));
    args.push(plugin_option("aptMode", "stubsAndApt"));
    // Replace the `error.NonExistentClass` placeholders the stubs carry for
    // not-yet-generated types with the real ones once processing has produced
    // them. Without this, code that references generated types — the reason
    // most projects reach for KAPT — fails to resolve.
    args.push(plugin_option("correctErrorTypes", "true"));
    // Report processor diagnostics against the Kotlin source they came from
    // rather than the generated stub, which the user never wrote.
    args.push(plugin_option("mapDiagnosticLocations", "true"));
    // Paired with the explicit `processors` list below, this is what keeps a
    // javax processor registered by some unrelated dependency from running:
    // only what `[kapt]` declares does.
    args.push(plugin_option("includeCompileClasspath", "false"));

    let processor_classes = discover_processor_classes(&kapt_jars);
    if !processor_classes.is_empty() {
        let names: Vec<&str> = processor_classes.iter().map(|(c, _)| c.as_str()).collect();
        args.push(plugin_option("processors", &names.join(",")));
    }

    for (key, value) in kapt_options {
        args.push(plugin_option("apOption", &format!("{key}={value}")));
    }

    for arg in &profile.compiler_args {
        if arg.contains("Xplugin") {
            args.push(arg.clone());
        }
    }

    args.push("-jvm-target".to_string());
    args.push(java_target.to_string());

    if !ap.library_jars.is_empty() {
        args.push("-classpath".to_string());
        args.push(classpath_string_with_stdlib(
            ap.library_jars,
            ap.kotlin_home,
        ));
    }

    // `stubsAndApt` stops before code generation, so `-d` receives nothing that
    // the build uses. kotlinc still insists on an output destination.
    let throwaway = ap.generated_dir.join("kapt").join("kapt_classes");
    if let Err(e) = std::fs::create_dir_all(&throwaway) {
        tracing::warn!(
            "Failed to create KAPT throwaway directory {}: {e}",
            throwaway.display()
        );
    }
    args.push("-d".to_string());
    args.push(throwaway.to_string_lossy().to_string());

    if ap.sources.is_empty() {
        return Ok(false);
    }
    for src in ap.sources {
        args.push(src.to_string_lossy().to_string());
    }

    let kotlinc = kargo_toolchain::discovery::launcher(ap.kotlin_home, "kotlinc");
    tracing::debug!("kapt: {} {}", kotlinc.display(), args.join(" "));

    // Via an argfile, not the command line: one `apclasspath` occurrence per
    // JAR passes Windows' 8191-character command-line limit on a dependency
    // set of a couple of dozen.
    let argfile = ap.generated_dir.join("kapt").join("kapt-args.txt");
    let rendered: Vec<String> = args.iter().map(|arg| argfile_line(arg)).collect();
    std::fs::write(&argfile, rendered.join("\n")).map_err(KargoError::Io)?;

    let output = kargo_util::process::CommandBuilder::new(kotlinc.to_string_lossy().to_string())
        .arg(format!("@{}", argfile.display()))
        .exec()
        .map_err(|e| KargoError::ProcessSpawn {
            program: "kapt".to_string(),
            message: e.to_string(),
        })?;

    let stdout_text = String::from_utf8_lossy(&output.stdout);
    let stderr_text = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout_text}\n{stderr_text}");

    if let Err(e) = std::fs::remove_dir_all(&throwaway) {
        tracing::warn!(
            "Failed to remove KAPT throwaway directory {}: {e}",
            throwaway.display()
        );
    }

    if !output.status.success() {
        // kapt's own output, relayed so its diagnostics reach the user intact.
        ui::relay_stderr(&stdout_text);
        ui::relay_stderr(&stderr_text);
        return Err(classify_failure(&combined, &kapt_procs, &processor_classes).into());
    }

    if let Some(err) = unloadable_processor(&combined, &kapt_procs, &processor_classes) {
        return Err(err.into());
    }

    Ok(paths.sources.is_dir() && walkdir_has_java(&paths.sources))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Render one argument for a `kotlinc` argfile.
///
/// The parser splits on whitespace, and treats a backslash as a literal
/// character outside quotes but as an escape inside them. So an argument
/// containing a space — a path under `C:\\Program Files`, say — has to be
/// quoted *and* have its backslashes doubled, and one without a space must not
/// be quoted at all.
fn argfile_line(arg: &str) -> String {
    if !arg.chars().any(char::is_whitespace) {
        return arg.to_string();
    }
    let escaped = arg.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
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
        let Ok(mut entry) =
            archive.by_name("META-INF/services/javax.annotation.processing.Processor")
        else {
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

/// Turn a failed KAPT pass into an error that names what failed.
///
/// A processor error and a Kotlin error both come out of the same `kotlinc`
/// invocation, so the output decides: anything that looks like it came from a
/// processor is reported against that processor by name, and the rest is an
/// ordinary compilation failure.
fn classify_failure(
    output: &str,
    processors: &[&ProcessorInfo],
    processor_classes: &[(String, PathBuf)],
) -> KargoError {
    let Some(summary) = processor_error_summary(output) else {
        return KargoError::Compilation {
            message: "KAPT stub generation failed — see the diagnostics above".into(),
        };
    };

    let culprit = attribute(output, &summary, processors, processor_classes);

    KargoError::AnnotationProcessing {
        processor: culprit,
        message: summary,
    }
}

/// The line of output that best describes a processor failure, if any.
///
/// javac relays processor diagnostics with its own `error:` prefix in front of
/// the file position, so the text the processor actually wrote is whatever
/// follows the *last* prefix on the line.
fn processor_error_summary(output: &str) -> Option<String> {
    let mut tagged = None;
    let mut exception = None;
    let mut first = None;

    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }

        if exception.is_none()
            && (line.contains("An exception occurred") || line.contains("error while processing"))
        {
            exception = Some(truncate(line.trim_start_matches("e: ").trim()));
        }

        let Some((_, rest)) = line.rsplit_once("error: ") else {
            continue;
        };
        let rest = rest.trim();
        if rest.is_empty() {
            continue;
        }
        // Processors that tag their messages — Dagger, Room — put the tag
        // first, which makes that line the one worth quoting.
        if tagged.is_none() && rest.starts_with('[') {
            tagged = Some(truncate(rest));
        }
        if first.is_none() {
            first = Some(truncate(rest));
        }
    }

    tagged.or(exception).or(first)
}

/// Name the processor a failure belongs to.
fn attribute(
    output: &str,
    summary: &str,
    processors: &[&ProcessorInfo],
    processor_classes: &[(String, PathBuf)],
) -> String {
    // A bracket tag names its processor: `[Dagger/MissingBinding]`.
    if let Some(tag) = summary
        .strip_prefix('[')
        .and_then(|rest| rest.split([']', '/']).next())
    {
        if let Some(found) = processors.iter().find(|p| matches_token(p, tag)) {
            return describe(found);
        }
    }

    // A processor that threw leaves its own class names in the stack trace.
    for (class, _) in processor_classes {
        if !output.contains(class.as_str()) {
            continue;
        }
        if let Some(found) = owner_of_class(class, processors, processor_classes) {
            return found;
        }
    }

    // A diagnostic that names the processor's own option namespace or artifact:
    // `-Adagger.fastInit` is dagger-compiler reporting on itself. The longest
    // match wins, so a specific artifact beats a shared group.
    let haystack = summary.to_ascii_lowercase();
    let mut best: Option<(usize, &&ProcessorInfo)> = None;
    for processor in processors {
        let group_tail = processor
            .group
            .rsplit('.')
            .next()
            .unwrap_or(&processor.group);
        for token in [
            processor.name.as_str(),
            processor.artifact.as_str(),
            group_tail,
        ] {
            let token = token.to_ascii_lowercase();
            if token.len() < 4 || !haystack.contains(&token) {
                continue;
            }
            if best.is_none_or(|(len, _)| token.len() > len) {
                best = Some((token.len(), processor));
            }
        }
    }
    if let Some((_, processor)) = best {
        return describe(processor);
    }

    // Nothing in the output points at one of them. Naming the candidates still
    // beats an unattributed javac failure.
    match processors {
        [only] => describe(only),
        many => many
            .iter()
            .map(|p| describe(p))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// A processor kapt could not load, as the error it is.
///
/// kapt reports this as a warning and carries on to generate nothing, so the
/// build fails much later with unresolved references to code that was never
/// written. The usual cause is a JAR missing from the processor classpath.
fn unloadable_processor(
    output: &str,
    processors: &[&ProcessorInfo],
    processor_classes: &[(String, PathBuf)],
) -> Option<KargoError> {
    const MARKER: &str = "Can't load annotation processor class ";

    let detail = output
        .lines()
        .find_map(|line| line.split_once(MARKER))
        .map(|(_, detail)| detail.trim())?;
    let class = detail.split(':').next().unwrap_or(detail).trim();

    Some(KargoError::AnnotationProcessing {
        processor: owner_of_class(class, processors, processor_classes)
            .unwrap_or_else(|| class.to_string()),
        message: format!("could not load the processor class ({detail})"),
    })
}

/// The declared processor that registered a processor class, by the JAR the
/// class was found in.
fn owner_of_class(
    class: &str,
    processors: &[&ProcessorInfo],
    processor_classes: &[(String, PathBuf)],
) -> Option<String> {
    let jar = processor_classes
        .iter()
        .find(|(candidate, _)| candidate == class)
        .map(|(_, jar)| jar)?;
    let file_name = jar.file_name()?.to_string_lossy().to_string();
    processors
        .iter()
        .find(|p| file_name.starts_with(&p.artifact))
        .map(|p| describe(p))
}

/// Whether a token from a processor's own diagnostics identifies this processor.
fn matches_token(processor: &ProcessorInfo, token: &str) -> bool {
    let token = token.trim().to_ascii_lowercase();
    if token.is_empty() {
        return false;
    }
    let name = processor.name.to_ascii_lowercase();
    let artifact = processor.artifact.to_ascii_lowercase();
    let group = processor.group.to_ascii_lowercase();
    name.contains(&token) || artifact.contains(&token) || group.contains(&token)
}

/// Name the KAPT processors a build declared, for a failure that cannot be
/// pinned on one of them — generated code that does not compile, say.
pub fn kapt_processor_label(processors: &[ProcessorInfo]) -> String {
    let labels: Vec<String> = processors
        .iter()
        .filter(|p| p.kind == ProcessorKind::Kapt)
        .map(describe)
        .collect();
    if labels.is_empty() {
        "the KAPT processors".to_string()
    } else {
        labels.join(", ")
    }
}

fn describe(processor: &ProcessorInfo) -> String {
    format!(
        "{} ({}:{}:{})",
        processor.name, processor.group, processor.artifact, processor.version
    )
}

fn truncate(line: &str) -> String {
    const MAX: usize = 200;
    if line.chars().count() <= MAX {
        return line.to_string();
    }
    let kept: String = line.chars().take(MAX).collect();
    format!("{kept}…")
}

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

    fn processor(name: &str, group: &str, artifact: &str) -> ProcessorInfo {
        ProcessorInfo {
            name: name.to_string(),
            group: group.to_string(),
            artifact: artifact.to_string(),
            version: "1.0.0".to_string(),
            kind: ProcessorKind::Kapt,
        }
    }

    fn dagger() -> ProcessorInfo {
        processor("dagger-compiler", "com.google.dagger", "dagger-compiler")
    }

    fn metadata() -> ProcessorInfo {
        processor(
            "kotlin-metadata-jvm",
            "org.jetbrains.kotlin",
            "kotlin-metadata-jvm",
        )
    }

    #[test]
    fn plugin_options_carry_the_kapt_plugin_id() {
        assert_eq!(
            plugin_option("aptMode", "stubsAndApt"),
            "-P=plugin:org.jetbrains.kotlin.kapt3:aptMode=stubsAndApt"
        );
    }

    #[test]
    fn argfile_lines_leave_a_plain_argument_alone() {
        let arg = r"-P=plugin:org.jetbrains.kotlin.kapt3:apclasspath=C:\deps\dagger.jar";
        assert_eq!(argfile_line(arg), arg);
    }

    #[test]
    fn argfile_lines_quote_and_escape_an_argument_with_a_space() {
        let arg = r"C:\Program Files\deps\dagger.jar";
        assert_eq!(
            argfile_line(arg),
            "\"C:\\\\Program Files\\\\deps\\\\dagger.jar\"",
            "the parser unescapes inside quotes, so every backslash has to be doubled"
        );
    }

    #[test]
    fn the_summary_prefers_a_tagged_processor_diagnostic() {
        let output = concat!(
            "e: file.kt:1: error: something else entirely\n",
            "error: /src/AppComponent.kt:5: error: [Dagger/MissingBinding] Foo cannot be provided\n",
        );
        assert_eq!(
            processor_error_summary(output).unwrap(),
            "[Dagger/MissingBinding] Foo cannot be provided"
        );
    }

    #[test]
    fn the_summary_falls_back_to_the_first_error_line() {
        let output = "error: error: Processor option -Adagger.fastInit may only have ENABLED\n";
        assert_eq!(
            processor_error_summary(output).unwrap(),
            "Processor option -Adagger.fastInit may only have ENABLED"
        );
    }

    #[test]
    fn output_without_a_processor_diagnostic_has_no_summary() {
        let output = "src/Main.kt:3:5: warning: unused variable\n";
        assert!(processor_error_summary(output).is_none());
    }

    #[test]
    fn a_kotlin_error_is_a_compilation_failure_not_a_processor_one() {
        let dagger = dagger();
        let output = "src/Main.kt:3:1: e: expecting a top level declaration\n";
        match classify_failure(output, &[&dagger], &[]) {
            KargoError::Compilation { .. } => {}
            other => panic!("expected a compilation failure, got {other:?}"),
        }
    }

    #[test]
    fn a_tag_attributes_the_failure_to_the_processor_that_wrote_it() {
        let dagger = dagger();
        let metadata = metadata();
        let output = "error: /src/A.kt:5: error: [Dagger/MissingBinding] Foo cannot be provided\n";
        match classify_failure(output, &[&dagger, &metadata], &[]) {
            KargoError::AnnotationProcessing { processor, message } => {
                assert_eq!(
                    processor, "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)",
                    "the tag names Dagger, so the other declared processor is not a suspect"
                );
                assert!(message.starts_with("[Dagger/MissingBinding]"), "{message}");
            }
            other => panic!("expected an annotation processing failure, got {other:?}"),
        }
    }

    #[test]
    fn an_option_namespace_attributes_the_failure() {
        let dagger = dagger();
        let metadata = metadata();
        let output = "error: error: Processor option -Adagger.fastInit may only have ENABLED\n";
        match classify_failure(output, &[&dagger, &metadata], &[]) {
            KargoError::AnnotationProcessing { processor, .. } => {
                assert_eq!(
                    processor,
                    "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)"
                );
            }
            other => panic!("expected an annotation processing failure, got {other:?}"),
        }
    }

    #[test]
    fn an_unattributable_failure_names_every_declared_processor() {
        let dagger = dagger();
        let metadata = metadata();
        let output = "error: error: a processor failed for reasons it did not sign\n";
        match classify_failure(output, &[&dagger, &metadata], &[]) {
            KargoError::AnnotationProcessing { processor, .. } => {
                assert!(processor.contains("dagger-compiler"), "{processor}");
                assert!(processor.contains("kotlin-metadata-jvm"), "{processor}");
            }
            other => panic!("expected an annotation processing failure, got {other:?}"),
        }
    }

    #[test]
    fn a_processor_kapt_could_not_load_is_a_failure() {
        let dagger = dagger();
        let classes = vec![(
            "dagger.internal.codegen.ComponentProcessor".to_string(),
            PathBuf::from("/deps/dagger-compiler-1.0.0.jar"),
        )];
        let output = "warning: [kapt] Can't load annotation processor class \
                      dagger.internal.codegen.ComponentProcessor: kotlin/jvm/functions/Function1\n";

        let err = unloadable_processor(output, &[&dagger], &classes)
            .expect("an unloadable processor should fail the build");
        match err {
            KargoError::AnnotationProcessing { processor, message } => {
                assert_eq!(
                    processor,
                    "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)"
                );
                assert!(
                    message.contains("kotlin/jvm/functions/Function1"),
                    "{message}"
                );
            }
            other => panic!("expected an annotation processing failure, got {other:?}"),
        }
    }

    #[test]
    fn a_clean_run_has_no_unloadable_processor() {
        let dagger = dagger();
        assert!(unloadable_processor("", &[&dagger], &[]).is_none());
    }

    #[test]
    fn the_label_falls_back_when_nothing_is_declared() {
        assert_eq!(kapt_processor_label(&[]), "the KAPT processors");
        assert_eq!(
            kapt_processor_label(&[dagger()]),
            "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)"
        );
    }

    #[test]
    fn a_long_summary_is_truncated() {
        let long = "x".repeat(400);
        let truncated = truncate(&long);
        assert_eq!(
            truncated.chars().count(),
            201,
            "200 characters plus an ellipsis"
        );
        assert!(truncated.ends_with('…'));
    }
}
