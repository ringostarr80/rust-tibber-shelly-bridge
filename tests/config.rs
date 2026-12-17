#![cfg(unix)]

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const TOOL: &str = env!("CARGO_BIN_EXE_rust-tibber-shelly-bridge");

const NOT_READ: &str = "No .env file read, using only environment variables and defaults";

// Incomplete on purpose, so that the tool never sends a request
const DOTENV: &str = "TIBBER_ACCESS_TOKEN=token-from-file\n";

fn create_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn log_of_failure(command: &mut Command) -> String {
    let output = command.output().unwrap();

    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Starts the tool in `dir` with nothing but `vars` in the environment and returns its log
fn run_and_fail(dir: &Path, vars: &[(&str, &OsStr)]) -> String {
    log_of_failure(
        Command::new(TOOL)
            .current_dir(dir)
            .env_clear()
            .envs(vars.iter().copied()),
    )
}

/// Starts the tool in `dir` while `locked` is inaccessible and returns its log
fn run_and_fail_without_access(dir: &Path, locked: &Path) -> String {
    // Nobody can enter a locked directory, so the shell enters `dir` first
    let script = r#"/bin/chmod 0 "$1"; "$0"; status=$?; /bin/chmod 700 "$1"; exit $status"#;

    log_of_failure(
        Command::new("/bin/sh")
            .args(["-c", script, TOOL])
            .arg(locked)
            .current_dir(dir)
            .env_clear(),
    )
}

#[test]
fn rejects_variable_with_invalid_characters_despite_dotenv_file() {
    let dir = create_dir("invalid_characters");
    fs::write(dir.join(".env"), DOTENV).unwrap();

    let log = run_and_fail(
        &dir,
        &[("TIBBER_ACCESS_TOKEN", OsStr::from_bytes(b"\xff\xfe"))],
    );

    assert!(
        log.contains(
            "TIBBER_ACCESS_TOKEN environment variable is invalid: contains invalid characters"
        ),
        "{log}"
    );
}

#[test]
fn reads_dotenv_file_only_from_start_directory() {
    let parent = create_dir("start_directory");
    let child = create_dir("start_directory/child");
    fs::write(parent.join(".env"), DOTENV).unwrap();

    let log_in_parent = run_and_fail(&parent, &[]);
    let log_in_child = run_and_fail(&child, &[]);

    // With the token from the file, the next variable is the first one missing
    assert!(
        log_in_parent.contains("SHELLY_API_TOKEN environment variable must be set"),
        "{log_in_parent}"
    );
    assert!(!log_in_parent.contains(NOT_READ), "{log_in_parent}");
    assert!(
        log_in_child.contains("TIBBER_ACCESS_TOKEN environment variable must be set"),
        "{log_in_child}"
    );
    let ignored = parent.canonicalize().unwrap().join(".env");
    assert!(
        log_in_child.contains(&format!(
            "Ignoring {}: only a .env file in the start directory is read",
            ignored.display()
        )),
        "{log_in_child}"
    );
    assert!(log_in_child.contains(NOT_READ), "{log_in_child}");
}

#[test]
fn warns_about_directory_instead_of_dotenv_file() {
    let dir = create_dir("directory");
    create_dir("directory/.env");

    let log = run_and_fail(&dir, &[]);

    assert!(log.contains("Ignoring .env: it is a directory"), "{log}");
    assert!(log.contains(NOT_READ), "{log}");
}

#[test]
fn warns_about_directory_without_access_instead_of_dotenv_file() {
    let dir = create_dir("locked_directory");
    let locked = create_dir("locked_directory/.env");

    let log = run_and_fail_without_access(&dir, &locked);

    assert!(log.contains("Ignoring .env: it is a directory"), "{log}");
    assert!(log.contains(NOT_READ), "{log}");
}

#[test]
fn accepts_null_device_as_empty_dotenv_file() {
    let dir = create_dir("null_device");
    // Left over from the previous run
    let _ = fs::remove_file(dir.join(".env"));
    symlink("/dev/null", dir.join(".env")).unwrap();

    let log = run_and_fail(&dir, &[]);

    assert!(
        log.contains("TIBBER_ACCESS_TOKEN environment variable must be set"),
        "{log}"
    );
}

#[test]
fn accepts_start_directory_without_access() {
    let dir = create_dir("no_access");

    let log = run_and_fail_without_access(&dir, &dir);

    assert!(
        log.contains("TIBBER_ACCESS_TOKEN environment variable must be set"),
        "{log}"
    );
    assert!(
        log.contains("Ignoring a possible .env file: no access to the start directory"),
        "{log}"
    );
    assert!(log.contains(NOT_READ), "{log}");
}

#[test]
fn rejects_link_to_dotenv_file_without_access() {
    let dir = create_dir("link_without_access");
    let locked = create_dir("link_without_access/locked");
    fs::write(locked.join(".env"), DOTENV).unwrap();
    // Left over from the previous run
    let _ = fs::remove_file(dir.join(".env"));
    symlink("locked/.env", dir.join(".env")).unwrap();

    let log = run_and_fail_without_access(&dir, &locked);

    assert!(
        log.contains(".env file cannot be read: Permission denied"),
        "{log}"
    );
}

#[test]
fn rejects_named_pipe_instead_of_waiting_for_its_content() {
    let dir = create_dir("named_pipe");
    let pipe = dir.join(".env");
    // Left over from the previous run
    let _ = fs::remove_file(&pipe);
    let created = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(created.success());

    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(run_and_fail(&dir, &[])));
    let log = receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("tool is still waiting for the pipe");

    assert!(
        log.contains(".env file cannot be read: not a regular file"),
        "{log}"
    );
}
