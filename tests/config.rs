#![cfg(unix)]

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

// Incomplete on purpose, so that the tool never sends a request
const DOTENV: &str = "TIBBER_ACCESS_TOKEN=token-from-file\n";

fn create_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Starts the tool in `dir` with nothing but `vars` in the environment and returns its log
fn run_and_fail(dir: &Path, vars: &[(&str, &OsStr)]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rust-tibber-shelly-bridge"))
        .current_dir(dir)
        .env_clear()
        .envs(vars.iter().copied())
        .output()
        .unwrap();

    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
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
    assert!(
        log_in_child.contains("TIBBER_ACCESS_TOKEN environment variable must be set"),
        "{log_in_child}"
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
