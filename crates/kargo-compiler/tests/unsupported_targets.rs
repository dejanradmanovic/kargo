//! The JS and native compilers are Phase 5 placeholders.
//!
//! What matters while they are stubs is that they fail, say which target they
//! failed for, and point somewhere useful -- a stub that quietly returned a
//! successful `CompilationOutput` would make `kargo build --target js` look
//! like it worked and produce nothing.

use std::path::{Path, PathBuf};

use kargo_compiler::dispatch::TargetCompiler;
use kargo_compiler::env::{BuildEnv, BuildFacts};
use kargo_compiler::kotlinc_js::JsCompiler;
use kargo_compiler::kotlinc_native::NativeCompiler;
use kargo_compiler::unit::CompilationUnit;
use kargo_core::manifest::Manifest;
use kargo_core::target::KotlinTarget;

fn env() -> BuildEnv {
    let manifest = Manifest::parse_toml("[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n")
        .expect("the literal manifest is valid");

    BuildEnv::new(&BuildFacts {
        manifest: &manifest,
        project_root: Path::new("/projects/demo"),
        build_dir: Path::new("/projects/demo/build"),
        target_name: "js",
        profile: "dev",
        kotlin_version: "2.3.0",
        toolchain_dir: Path::new("/toolchains/kotlin-2.3.0"),
        jobs: 1,
    })
}

fn unit(target: KotlinTarget) -> CompilationUnit {
    CompilationUnit {
        name: "main".into(),
        target,
        sources: vec![PathBuf::from("src/main/kotlin/Main.kt")],
        resource_dirs: vec![],
        classpath: vec![],
        output_dir: PathBuf::from("build/classes"),
        java_target: "21".to_string(),
        compiler_args: vec![],
        is_test: false,
        generated_sources: vec![],
        processor_jars: vec![],
    }
}

#[test]
fn compiling_for_js_is_not_implemented_and_says_so() {
    let err = JsCompiler::new(KotlinTarget::Js)
        .compile(&unit(KotlinTarget::Js), &[], &env())
        .expect_err("JS compilation is a Phase 5 feature");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("Compilation for target"),
        "the message should say what was attempted: {msg}"
    );
    assert!(msg.contains("Phase 5"), "and where the support is tracked: {msg}");
}

#[test]
fn type_checking_for_js_is_not_implemented_and_says_so() {
    let err = JsCompiler::new(KotlinTarget::Js)
        .check_only(&unit(KotlinTarget::Js), &[], &env())
        .expect_err("JS type-checking is a Phase 5 feature");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("Type-checking for target"),
        "check and build fail differently, so the message differs: {msg}"
    );
}

#[test]
fn the_js_error_names_the_wasm_target_it_was_asked_for() {
    // JsCompiler also serves the two wasm targets, so the message has to carry
    // the target rather than hardcode "js".
    let err = JsCompiler::new(KotlinTarget::WasmJs)
        .compile(&unit(KotlinTarget::WasmJs), &[], &env())
        .unwrap_err();

    assert!(
        format!("{err:?}").contains("wasm-js"),
        "the target is named the way the user spelled it: {err:?}"
    );
}

#[test]
fn compiling_for_a_native_target_is_not_implemented_and_says_so() {
    let err = NativeCompiler::new(KotlinTarget::LinuxX64)
        .compile(&unit(KotlinTarget::LinuxX64), &[], &env())
        .expect_err("native compilation is a Phase 5 feature");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("linux-x64"),
        "the message should name the target as the user spelled it: {msg}"
    );
    assert!(msg.contains("Native support"), "got: {msg}");
}

#[test]
fn type_checking_a_native_target_is_not_implemented_and_says_so() {
    let err = NativeCompiler::new(KotlinTarget::IosArm64)
        .check_only(&unit(KotlinTarget::IosArm64), &[], &env())
        .expect_err("native type-checking is a Phase 5 feature");

    assert!(format!("{err:?}").contains("ios-arm64"), "got: {err:?}");
}

#[test]
fn every_native_target_fails_rather_than_silently_succeeding() {
    for target in [
        KotlinTarget::LinuxX64,
        KotlinTarget::LinuxArm64,
        KotlinTarget::MacosArm64,
        KotlinTarget::MingwX64,
        KotlinTarget::AndroidNativeArm64,
    ] {
        assert!(
            NativeCompiler::new(target).compile(&unit(target), &[], &env()).is_err(),
            "{target:?} has no compiler yet, and reporting success would produce \
             an empty build directory with no explanation"
        );
    }
}
