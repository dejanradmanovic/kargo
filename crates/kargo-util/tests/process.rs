//! The process builder: arguments, environment, working directory, and the missing-program case.

use kargo_util::process::CommandBuilder;

#[test]
fn builder_simple_command() {
    let output = CommandBuilder::new("echo").arg("hello").exec().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), "hello");
}

#[test]
fn builder_multiple_args() {
    let output = CommandBuilder::new("echo")
        .args(["one", "two", "three"])
        .exec()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), "one two three");
}

#[test]
fn builder_with_env() {
    let output = CommandBuilder::new("sh")
        .arg("-c")
        .arg("echo $MY_TEST_VAR")
        .env("MY_TEST_VAR", "kargo_test_value")
        .exec()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), "kargo_test_value");
}

#[test]
fn builder_with_cwd() {
    let tmp = tempfile::TempDir::new().unwrap();

    // Asserted through a marker the child can see rather than by comparing
    // paths: on Windows a temp path comes back with 8.3 short names or a UNC
    // prefix, and neither compares equal to what was asked for.
    let marker = tmp.path().join("kargo_cwd_test.marker");
    std::fs::write(&marker, "ok").unwrap();

    #[cfg(unix)]
    let output = CommandBuilder::new("ls")
        .arg("kargo_cwd_test.marker")
        .cwd(tmp.path().to_str().unwrap())
        .exec()
        .unwrap();

    #[cfg(windows)]
    let output = CommandBuilder::new("cmd")
        .args(["/C", "dir", "/b", "kargo_cwd_test.marker"])
        .cwd(tmp.path().to_str().unwrap())
        .exec()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.trim().contains("kargo_cwd_test.marker"));
}

#[test]
fn builder_nonexistent_program() {
    let result = CommandBuilder::new("nonexistent_program_xyz_123").exec();
    assert!(result.is_err());
}

#[test]
fn builder_chaining() {
    let output = CommandBuilder::new("echo")
        .arg("a")
        .arg("b")
        .env("X", "Y")
        .exec()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), "a b");
}

#[tokio::test]
async fn spawn_inherits_every_stream() {
    let mut child = CommandBuilder::new("echo").arg("spawned").spawn().unwrap();

    // No pipe means no buffer between the child and the terminal, which is
    // what gets a long-running program's output onto the screen while it runs.
    assert!(child.stdout.is_none(), "stdout must reach the terminal directly");
    assert!(child.stderr.is_none(), "stderr must reach the terminal directly");
    assert!(
        child.stdin.is_none(),
        "the child must read the real stdin, not the closed one `exec` gives it"
    );

    assert!(child.wait().await.unwrap().success());
}

#[tokio::test]
async fn spawn_returns_before_the_child_exits() {
    let mut child = sleeper();

    assert!(
        child.try_wait().unwrap().is_none(),
        "`spawn` must not wait, or a program that never exits never returns"
    );

    child.kill().await.unwrap();
}

/// A spawned child's exit is an event, not a flag: `kargo watch` awaits it
/// alongside the next file change so that a crash is reported when it happens.
#[tokio::test]
async fn a_spawned_childs_exit_can_be_awaited() {
    let mut child = sleeper();
    child.start_kill().unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(30), child.wait())
        .await
        .expect("a killed child's exit resolves without being polled for")
        .unwrap();
}

#[tokio::test]
async fn spawn_reports_a_missing_program() {
    assert!(CommandBuilder::new("nonexistent_program_xyz_123").spawn().is_err());
}

/// A child that will not exit on its own, spawned directly rather than through
/// a shell so that killing the handle kills the process that is waiting.
fn sleeper() -> tokio::process::Child {
    #[cfg(unix)]
    let builder = CommandBuilder::new("sleep").arg("60");

    #[cfg(windows)]
    let builder = CommandBuilder::new("ping").args(["-n", "60", "127.0.0.1"]);

    builder.spawn().unwrap()
}
