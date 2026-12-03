//! End-to-end builds of what `kargo new` scaffolds for the service templates.
//!
//! `cli_new` can only check offline that a manifest parses. These resolve,
//! compile, run each template's tests, and start the service. `KARGO_E2E=1`.

#[macro_use]
mod support;

use std::path::{Path, PathBuf};

use support::{binds_while_running, kargo_ok, kargo_spawn, port_is_free, read, set_java_target, stop_politely, write};

/// One port per test, so a service outliving its test is not the next one's.
const KTOR_PORT: u16 = 18091;
const SPRING_PORT: u16 = 18092;
const FALLBACK_PORT: u16 = 18093;

/// The JDK the end-to-end leg pins, which is behind the templates' default.
const PINNED_JAVA_TARGET: &str = "21";

fn scaffold(tmp: &Path, name: &str, template: &str) -> PathBuf {
    kargo_ok(tmp, &["new", name, "--template", template]);
    let project = tmp.join(name);
    set_java_target(&project, PINNED_JAVA_TARGET);
    project
}

/// Start the service, wait for it to listen on `port`, and stop it.
///
/// Binding is the assertion rather than a log line: it is what proves the
/// `PORT` override arrived, whatever the framework announces and when.
fn serves_on(project: &Path, port: u16) -> (bool, String) {
    assert!(
        port_is_free(port),
        "port {port} was already held, so binding would prove nothing about this service"
    );

    let log = project.join("run.log");
    let mut service = kargo_spawn(
        project,
        &["run"],
        &[("HOST", "127.0.0.1"), ("PORT", &port.to_string())],
        &[],
        &log,
    );

    let bound = binds_while_running(&mut service, port);

    // Killing it would lose the coverage profile, and coverage reruns this.
    stop_politely(&mut service);
    (bound, read(&log))
}

#[test]
fn the_ktor_template_builds_tests_and_serves() {
    require_e2e!("the_ktor_template_builds_tests_and_serves");
    let tmp = tempfile::TempDir::new().expect("a temp dir is available");
    let project = scaffold(tmp.path(), "ktor-template-app", "ktor");

    let build = kargo_ok(&project, &["build"]);
    assert!(
        !build.combined().contains("unresolved reference"),
        "the template's own imports did not resolve:\n{}",
        build.combined()
    );

    let tested = kargo_ok(&project, &["test"]).combined();
    assert!(
        tested.contains("3 tests successful") && tested.contains("0 tests failed"),
        "the template ships three tests against its own module, and they have to pass:\n{tested}"
    );

    let (bound, log) = serves_on(&project, KTOR_PORT);
    assert!(bound, "nothing is listening on {KTOR_PORT}:\n{log}");
}

#[test]
fn the_spring_template_builds_tests_and_serves() {
    require_e2e!("the_spring_template_builds_tests_and_serves");
    let tmp = tempfile::TempDir::new().expect("a temp dir is available");
    let project = scaffold(tmp.path(), "spring-template-app", "spring");

    let build = kargo_ok(&project, &["build"]);
    assert!(
        !build.combined().contains("unresolved reference"),
        "the template's own imports did not resolve:\n{}",
        build.combined()
    );

    let tested = kargo_ok(&project, &["test"]).combined();
    assert!(
        tested.contains("3 tests successful") && tested.contains("0 tests failed"),
        "`@SpringBootTest` boots the context and MockMvc drives the real pipeline, so a failure \
         here is the template's wiring and not its assertions:\n{tested}"
    );

    let (bound, log) = serves_on(&project, SPRING_PORT);
    assert!(bound, "nothing is listening on {SPRING_PORT}:\n{log}");
}

#[test]
fn the_build_config_port_is_what_a_service_falls_back_to() {
    require_e2e!("the_build_config_port_is_what_a_service_falls_back_to");
    let tmp = tempfile::TempDir::new().expect("a temp dir is available");
    let project = scaffold(tmp.path(), "ktor-fallback-app", "ktor");

    let manifest = project.join("Kargo.toml");
    write(
        &manifest,
        &read(&manifest).replace(
            "DEFAULT_PORT = \"8080\"",
            &format!("DEFAULT_PORT = \"{FALLBACK_PORT}\""),
        ),
    );
    kargo_ok(&project, &["build"]);

    assert!(
        port_is_free(FALLBACK_PORT),
        "port {FALLBACK_PORT} was already held, so binding would prove nothing"
    );

    let log = project.join("run.log");
    let mut service = kargo_spawn(&project, &["run"], &[("HOST", "127.0.0.1")], &["PORT"], &log);
    let bound = binds_while_running(&mut service, FALLBACK_PORT);
    stop_politely(&mut service);

    assert!(
        bound,
        "with no PORT in the environment the service has to bind what the manifest says:\n{}",
        read(&log)
    );
}
