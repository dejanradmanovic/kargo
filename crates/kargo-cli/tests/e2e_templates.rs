//! End-to-end builds of what `kargo new` scaffolds for the service templates.
//!
//! `cli_new` can only check offline that a template's manifest parses, so a
//! coordinate that no longer exists would still scaffold. These resolve,
//! compile, run each template's own tests, and start the service.
//!
//! Opt-in like the rest of the suite: set `KARGO_E2E=1`.

#[macro_use]
mod support;

use std::path::{Path, PathBuf};

use support::{
    appears_while_running, kargo_ok, kargo_spawn, port_is_free, read, set_java_target, stop_politely, write,
};

/// One port per test, so a service that outlives its test is not mistaken for
/// the next one's.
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

/// Start the service on `port`, wait for it to say so, and stop it.
///
/// The port is the needle: finding it proves the `PORT` override arrived.
fn serves_on(project: &Path, port: u16) -> (bool, bool, String) {
    let log = project.join("run.log");
    let mut service = kargo_spawn(
        project,
        &["run"],
        &[("HOST", "127.0.0.1"), ("PORT", &port.to_string())],
        &log,
    );

    let announced = appears_while_running(&mut service, &log, &port.to_string(), 1);
    let bound = !port_is_free(port);

    // Killing it would lose the coverage profile, and coverage reruns this.
    stop_politely(&mut service);
    (announced, bound, read(&log))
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

    let (announced, bound, log) = serves_on(&project, KTOR_PORT);
    assert!(announced, "the service never reported the port it was given:\n{log}");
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

    let (announced, bound, log) = serves_on(&project, SPRING_PORT);
    assert!(announced, "the service never reported the port it was given:\n{log}");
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

    let log = project.join("run.log");
    let mut service = kargo_spawn(&project, &["run"], &[("HOST", "127.0.0.1")], &log);
    let announced = appears_while_running(&mut service, &log, &FALLBACK_PORT.to_string(), 1);
    stop_politely(&mut service);

    assert!(
        announced,
        "with no PORT in the environment the service has to bind what the manifest says:\n{}",
        read(&log)
    );
}
