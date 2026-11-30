//! Turning kapt's output into an error a user can act on.
//!
//! kapt reports a processor failure in its own prose and then exits non-zero
//! without naming which processor failed, so the only way to attribute a
//! failure is to read the output back. A processor that failed to *load* is
//! worse: kapt says so and carries on with a zero exit, which would otherwise
//! look like a pass that simply generated nothing.

use std::path::PathBuf;

use kargo_util::errors::KargoError;

use super::super::{ProcessorInfo, ProcessorKind};

/// Turn a failed KAPT pass into an error that names what failed.
///
/// A processor error and a Kotlin error come out of the same `kotlinc`
/// invocation, so the output decides which of the two this was.
pub(super) fn classify_failure(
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

        if exception.is_none() && (line.contains("An exception occurred") || line.contains("error while processing")) {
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
    if let Some(tag) = summary.strip_prefix('[').and_then(|rest| rest.split([']', '/']).next()) {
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
        let group_tail = processor.group.rsplit('.').next().unwrap_or(&processor.group);
        for token in [processor.name.as_str(), processor.artifact.as_str(), group_tail] {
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
        many => many.iter().map(|p| describe(p)).collect::<Vec<_>>().join(", "),
    }
}

/// A processor kapt could not load, as the error it is.
///
/// kapt warns and then generates nothing, so the build otherwise fails much
/// later on references to code that was never written.
pub(super) fn unloadable_processor(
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
        processor: owner_of_class(class, processors, processor_classes).unwrap_or_else(|| class.to_string()),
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
        processor("kotlin-metadata-jvm", "org.jetbrains.kotlin", "kotlin-metadata-jvm")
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
                assert_eq!(processor, "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)");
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

        let err =
            unloadable_processor(output, &[&dagger], &classes).expect("an unloadable processor should fail the build");
        match err {
            KargoError::AnnotationProcessing { processor, message } => {
                assert_eq!(processor, "dagger-compiler (com.google.dagger:dagger-compiler:1.0.0)");
                assert!(message.contains("kotlin/jvm/functions/Function1"), "{message}");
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
        assert_eq!(truncated.chars().count(), 201, "200 characters plus an ellipsis");
        assert!(truncated.ends_with('…'));
    }

    #[test]
    fn a_short_summary_is_left_alone() {
        assert_eq!(truncate("already short"), "already short");
    }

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

        assert_eq!(processor_error_summary(output).unwrap(), "the processor's own words");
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

    #[test]
    fn a_processor_class_is_traced_back_through_its_jar() {
        let dagger = dagger();
        let classes = vec![(
            "dagger.internal.codegen.ComponentProcessor".to_string(),
            PathBuf::from("/deps/dagger-compiler-2.51.jar"),
        )];

        assert_eq!(
            owner_of_class("dagger.internal.codegen.ComponentProcessor", &[&dagger], &classes),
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

    /// Write a JAR declaring `classes` through the service-loader file kapt reads.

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
