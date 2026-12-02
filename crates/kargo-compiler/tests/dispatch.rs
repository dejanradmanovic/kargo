//! Target-to-backend dispatch: which compiler each target resolves to, and how an unsupported
//! one fails.

mod support;

use std::path::{Path, PathBuf};

use kargo_compiler::dispatch;
use kargo_compiler::env::{BuildEnv, BuildFacts};
use kargo_core::manifest::Manifest;
use kargo_core::target::KotlinTarget;
use kargo_toolchain::discovery::ToolchainPaths;
use support::unit;

fn toolchain() -> ToolchainPaths {
    ToolchainPaths {
        home: PathBuf::from("/kotlin/2.3.0"),
        version: "2.3.0".parse().expect("a literal Kotlin version parses"),
        kotlinc: PathBuf::from("/kotlin/2.3.0/bin/kotlinc"),
        kotlin_native: None,
    }
}

fn resolve(target: KotlinTarget) -> Box<dyn kargo_compiler::dispatch::TargetCompiler> {
    dispatch::resolve(dispatch::Request {
        target,
        toolchain: toolchain(),
        jdk_home: PathBuf::from("/jdk/21"),
        java_target: "21".to_string(),
        daemon: None,
    })
}

fn env() -> BuildEnv {
    let manifest = Manifest::parse_toml("[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n")
        .expect("the test manifest is valid TOML");
    BuildEnv::new(&BuildFacts {
        manifest: &manifest,
        project_root: Path::new("/project"),
        build_dir: Path::new("/project/build"),
        target_name: "jvm",
        profile: "dev",
        kotlin_version: "2.3.0",
        toolchain_dir: Path::new("/kotlin/2.3.0"),
        jobs: 1,
    })
}

#[test]
fn every_target_resolves_to_a_backend_that_reports_it_back() {
    // Dispatch is exhaustive by construction, so this is really a check that
    // no arm is wired to the wrong target.
    for target in [
        KotlinTarget::Jvm,
        KotlinTarget::Android,
        KotlinTarget::Js,
        KotlinTarget::LinuxX64,
        KotlinTarget::MacosArm64,
        KotlinTarget::IosArm64,
        KotlinTarget::MingwX64,
        KotlinTarget::WasmJs,
        KotlinTarget::WasmWasi,
    ] {
        assert_eq!(
            resolve(target).target(),
            target,
            "{target} resolved to a backend for a different target"
        );
    }
}

#[test]
fn a_jvm_target_compiles_with_the_toolchains_kotlinc() {
    let compiler = resolve(KotlinTarget::Jvm);

    assert_eq!(
        compiler.compiler_binary(&toolchain()),
        PathBuf::from("/kotlin/2.3.0/bin/kotlinc"),
        "the JVM backend invokes the launcher the toolchain resolved"
    );
}

#[test]
fn an_android_target_uses_the_same_jvm_backend() {
    let compiler = resolve(KotlinTarget::Android);

    assert_eq!(
        compiler.compiler_binary(&toolchain()),
        PathBuf::from("/kotlin/2.3.0/bin/kotlinc"),
        "Android is a JVM target, so it compiles with kotlinc too"
    );
}

#[test]
fn a_unit_with_nothing_to_compile_succeeds_without_running_the_compiler() {
    // The toolchain paths above do not exist, so reaching kotlinc would fail.
    // An empty unit has to short-circuit before that.
    let compiler = resolve(KotlinTarget::Jvm);
    let u = unit("main", PathBuf::from("/project/build/classes"));

    let output = compiler
        .compile(&u, &u.sources, &env())
        .expect("a unit with no sources is a no-op, not a failure");

    assert!(output.success);
    assert!(output.diagnostics.is_empty());
    assert_eq!(output.classes_dir, PathBuf::from("/project/build/classes"));
}

#[test]
fn an_unsupported_target_fails_with_a_pointer_to_the_status_page() {
    let compiler = resolve(KotlinTarget::WasmJs);
    let u = unit("main", PathBuf::from("/out"));

    let err = compiler
        .compile(&u, &u.sources, &env())
        .expect_err("WASM has no backend yet");
    let rendered = format!("{err:?}");

    assert!(
        rendered.contains("wasm-js"),
        "the error has to name the target that is unsupported: {rendered}"
    );
    assert!(
        rendered.contains("status.html"),
        "the help points at the support matrix rather than leaving a dead end: {rendered}"
    );
}

#[test]
fn an_unsupported_target_also_fails_to_type_check() {
    let compiler = resolve(KotlinTarget::WasmWasi);
    let u = unit("main", PathBuf::from("/out"));

    let err = compiler
        .check_only(&u, &u.sources, &env())
        .expect_err("there is nothing to type-check with");

    assert!(
        format!("{err:?}").contains("Type-checking"),
        "the message distinguishes the check from a compile: {err:?}"
    );
}

#[test]
fn an_unsupported_target_names_no_real_compiler_binary() {
    let compiler = resolve(KotlinTarget::WasmJs);

    assert_eq!(
        compiler.compiler_binary(&toolchain()),
        PathBuf::from("unsupported"),
        "a placeholder backend must not hand back a path that looks runnable"
    );
}

#[test]
fn a_native_target_resolves_to_the_native_backend() {
    // The native backend reports the target it was built for; that it is not
    // the JVM one is what distinguishes it here.
    let native = resolve(KotlinTarget::LinuxX64);

    assert_eq!(native.target(), KotlinTarget::LinuxX64);
    assert_ne!(
        native.compiler_binary(&toolchain()),
        PathBuf::from("unsupported"),
        "a native target has a backend, even if it is not implemented yet"
    );
}
