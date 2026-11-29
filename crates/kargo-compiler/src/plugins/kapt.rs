//! KAPT (Kotlin Annotation Processing Tool) execution.
//!
//! One `kotlinc` pass in `stubsAndApt` mode before the main compilation: the
//! plugin writes a Java stub per Kotlin source, javac runs the processors over
//! the stubs, and what they generate lands in `generated/kapt/sources` for the
//! main compilation to pick up.
//!
//! KAPT is deprecated upstream in favour of [`ksp`](super::ksp), which is the
//! path to prefer.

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

    // Discovery looks at these and no others, so a KSP processor in the same
    // build never runs as a javax one.
    let mut kapt_jars = declared_jars;
    for jar in ap.processor_scope_jars {
        if !kapt_jars.contains(jar) {
            kapt_jars.push(jar.clone());
        }
    }

    // Loading is wider than discovery, and every part of it is load-bearing: a
    // JAR two processors need resolves into one scope, a processor's own
    // dependency often resolves as `compile`, and a processor written in Kotlin
    // needs the stdlib that ships with the toolchain.
    let mut processor_classpath = kapt_jars.clone();
    for jar in ap.all_processor_jars.iter().chain(ap.library_jars) {
        if !processor_classpath.contains(jar) {
            processor_classpath.push(jar.clone());
        }
    }
    let processor_classpath = crate::classpath::with_stdlib(&processor_classpath, ap.kotlin_home);

    let paths = KaptPaths::new(ap.generated_dir);
    for dir in [&paths.sources, &paths.classes, &paths.stubs] {
        // Every pass is a full pass, so a file generated for a declaration that
        // has since been deleted would otherwise keep compiling into the build.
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
    // Without this, a reference to a generated type — the reason to reach for
    // KAPT at all — stays an `error.NonExistentClass` stub and fails to resolve.
    args.push(plugin_option("correctErrorTypes", "true"));
    // Diagnostics against the Kotlin source, not the stub nobody wrote.
    args.push(plugin_option("mapDiagnosticLocations", "true"));
    // With the explicit `processors` list below, this is what keeps a processor
    // some unrelated dependency registers from running.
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

    // `stubsAndApt` stops before code generation, so nothing the build uses
    // lands here. kotlinc still insists on an output destination.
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

    // An argfile, not the command line: one `apclasspath` per JAR passes
    // Windows' 8191-character limit at about two dozen dependencies.
    let argfile = ap.generated_dir.join("kapt").join("kapt-args.txt");
    let argfile_arg = crate::argfile::write(&argfile, &args)?;

    let output = kargo_util::process::CommandBuilder::new(kotlinc.to_string_lossy().to_string())
        .arg(argfile_arg)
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
/// A processor error and a Kotlin error come out of the same `kotlinc`
/// invocation, so the output decides which of the two this was.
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
/// javac prefixes a relayed diagnostic with its own `error:` and the file
/// position, so what the processor wrote follows the *last* prefix on the line.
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
        // Dagger and Room tag their messages, so a tagged line is the one worth
        // quoting.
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

    // A diagnostic that names an option namespace or artifact: `-Adagger.fastInit`
    // is dagger-compiler. Longest match wins, so an artifact beats a group.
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

    // Nothing points at one of them; the candidates still beat no name at all.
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
/// kapt warns and then generates nothing, so the build otherwise fails much
/// later on references to code that was never written.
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

/// Name the declared KAPT processors, for a failure that cannot be pinned on
/// one of them — generated code that does not compile, say.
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

    #[test]
    fn a_short_summary_is_left_alone() {
        assert_eq!(truncate("already short"), "already short");
    }

    // -- processor_error_summary ------------------------------------------

    #[test]
    fn the_summary_prefers_a_tag_over_an_exception() {
        let output = concat!(
            "e: An exception occurred while processing\n",
            "error: [Room/MissingType] Cannot find type\n",
        );

        assert_eq!(
            processor_error_summary(output).unwrap(),
            "[Room/MissingType] Cannot find type",
            "a tagged diagnostic says what went wrong; the exception only says one did"
        );
    }

    #[test]
    fn the_summary_uses_an_exception_when_nothing_is_tagged() {
        let output = "e: An exception occurred while processing com.example.Thing\n";

        assert_eq!(
            processor_error_summary(output).unwrap(),
            "An exception occurred while processing com.example.Thing",
            "the `e: ` prefix is kotlinc's, not part of what the processor said"
        );
    }

    #[test]
    fn the_summary_recognises_the_other_exception_wording() {
        let output = "warning: error while processing com.example.Thing\n";

        assert!(
            processor_error_summary(output).is_some_and(|s| s.contains("error while processing")),
            "kapt reports a thrown processor both ways"
        );
    }

    #[test]
    fn the_summary_takes_what_follows_the_last_error_prefix() {
        // javac relays a processor diagnostic behind its own prefix, so the
        // processor's text is what follows the final `error: `.
        let output = "error: /src/A.java:3: error: the processor's own words\n";

        assert_eq!(
            processor_error_summary(output).unwrap(),
            "the processor's own words"
        );
    }

    #[test]
    fn an_error_prefix_with_nothing_after_it_is_not_a_summary() {
        assert!(
            processor_error_summary("error: \n").is_none(),
            "an empty message describes nothing"
        );
    }

    #[test]
    fn the_summary_ignores_blank_lines() {
        let output = "\n   \n\nerror: the real one\n\n";

        assert_eq!(processor_error_summary(output).unwrap(), "the real one");
    }

    // -- matches_token ----------------------------------------------------

    #[test]
    fn a_token_matches_a_processors_name_artifact_or_group() {
        let dagger = dagger();

        assert!(matches_token(&dagger, "dagger"), "the artifact contains it");
        assert!(matches_token(&dagger, "DAGGER"), "the match is case-folded");
        assert!(
            matches_token(&dagger, "google"),
            "the group contains it, which is how `-Agoogle.*` is attributed"
        );
        assert!(
            matches_token(&dagger, "  dagger  "),
            "a tag lifted out of output carries whitespace"
        );
    }

    #[test]
    fn a_token_that_names_nothing_does_not_match() {
        let dagger = dagger();

        assert!(!matches_token(&dagger, "room"));
        assert!(
            !matches_token(&dagger, ""),
            "an empty token would otherwise match every processor"
        );
        assert!(!matches_token(&dagger, "   "));
    }

    // -- owner_of_class ---------------------------------------------------

    #[test]
    fn a_processor_class_is_traced_back_through_its_jar() {
        let dagger = dagger();
        let classes = vec![(
            "dagger.internal.codegen.ComponentProcessor".to_string(),
            PathBuf::from("/deps/dagger-compiler-2.51.jar"),
        )];

        assert_eq!(
            owner_of_class(
                "dagger.internal.codegen.ComponentProcessor",
                &[&dagger],
                &classes
            ),
            Some("dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)".to_string())
        );
    }

    #[test]
    fn a_class_nothing_registered_has_no_owner() {
        let dagger = dagger();

        assert_eq!(
            owner_of_class("com.unknown.Processor", &[&dagger], &[]),
            None,
            "attributing a class no declared JAR registered would be a guess"
        );
    }

    #[test]
    fn a_class_in_an_undeclared_jar_has_no_owner() {
        let dagger = dagger();
        let classes = vec![(
            "other.Processor".to_string(),
            PathBuf::from("/deps/some-transitive-dep-1.0.jar"),
        )];

        assert_eq!(
            owner_of_class("other.Processor", &[&dagger], &classes),
            None,
            "a processor pulled in transitively is not one the user declared"
        );
    }

    // -- discover_processor_classes ---------------------------------------

    /// Write a JAR declaring `classes` through the service-loader file kapt reads.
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
            zip.start_file(
                "META-INF/services/javax.annotation.processing.Processor",
                options,
            )
            .expect("a zip entry can be started");
            zip.write_all(services.as_bytes()).expect("writable");
        }
        zip.finish().expect("the zip can be finalised");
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
                (
                    "dagger.internal.codegen.ComponentProcessor".to_string(),
                    jar.clone()
                ),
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
        jar_declaring(
            &second,
            Some("com.google.auto.value.processor.AutoValueProcessor\n"),
        );

        let classes = discover_processor_classes(&[first.clone(), second.clone()]);

        assert_eq!(classes.len(), 2);
        assert_eq!(classes[0].1, first);
        assert_eq!(
            classes[1].1, second,
            "each class has to carry the JAR it came from, or attribution picks \
             the wrong processor"
        );
    }

    // -- attribute, through classify_failure -------------------------------

    #[test]
    fn a_stack_trace_attributes_the_failure_to_the_processor_that_threw() {
        let dagger = dagger();
        let metadata = metadata();
        let classes = vec![(
            "dagger.internal.codegen.ComponentProcessor".to_string(),
            PathBuf::from("/deps/dagger-compiler-2.51.jar"),
        )];
        let output = concat!(
            "e: An exception occurred while processing\n",
            "  at dagger.internal.codegen.ComponentProcessor.process(ComponentProcessor.java:1)\n",
        );

        match classify_failure(output, &[&dagger, &metadata], &classes) {
            KargoError::AnnotationProcessing { processor, .. } => assert_eq!(
                processor, "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)",
                "the trace names Dagger's own class, so it is not a guess"
            ),
            other => panic!("expected an annotation processing failure, got {other:?}"),
        }
    }

    #[test]
    fn a_single_declared_processor_takes_the_blame_by_elimination() {
        let dagger = dagger();
        let output = "error: error: something unattributable happened\n";

        match classify_failure(output, &[&dagger], &[]) {
            KargoError::AnnotationProcessing { processor, .. } => assert_eq!(
                processor, "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)",
                "with one processor declared there is nothing else it could be"
            ),
            other => panic!("expected an annotation processing failure, got {other:?}"),
        }
    }

    #[test]
    fn a_tag_naming_no_declared_processor_falls_through_to_the_other_rules() {
        let dagger = dagger();
        let output = "error: [Room/MissingType] dagger-compiler also appears here\n";

        match classify_failure(output, &[&dagger], &[]) {
            KargoError::AnnotationProcessing { processor, .. } => assert_eq!(
                processor, "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)",
                "an unknown tag is not a dead end; the artifact name still matches"
            ),
            other => panic!("expected an annotation processing failure, got {other:?}"),
        }
    }

    #[test]
    fn a_short_token_does_not_attribute_a_failure() {
        // Tokens under four characters match too much to be evidence.
        let short = processor("ksp", "com.x", "ksp");
        let other = metadata();
        let output = "error: error: a ksp mention that proves nothing\n";

        match classify_failure(output, &[&short, &other], &[]) {
            KargoError::AnnotationProcessing { processor, .. } => assert!(
                processor.contains("ksp") && processor.contains("kotlin-metadata-jvm"),
                "both candidates are named rather than trusting a 3-character match: \
                 {processor}"
            ),
            other => panic!("expected an annotation processing failure, got {other:?}"),
        }
    }
}
