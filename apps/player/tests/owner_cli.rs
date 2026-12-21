//! Momentary owner diagnostic, separate from no-write inspection commands.
#![cfg(windows)]
mod common;
use luxury_scene::ProjectOwner;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(root: &Path, cwd: &Path, args: &[&str]) -> Output {
    common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--check-owner")
            .arg(root)
            .args(args)
            .current_dir(cwd),
    )
}
fn failure(output: Output, code: &str, root: &Path) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(log.contains(code), "{log}");
    assert!(!log.contains(root.to_str().unwrap()));
    assert!(
        !log.contains("content_ready") && !log.contains("window_ready") && !log.contains("GPU:")
    );
}
#[test]
fn momentary_owner_check_is_headless_nontruncating_and_fails_before_load_if_busy() {
    let root = std::env::temp_dir().join(format!(
        "luxury-owner-cli-{}-{} Люкс",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
    for name in ["luxury.project.json", "main.scene.json"] {
        fs::copy(source.join(name), root.join(name)).unwrap();
    }
    // Source existence required, but presentation decoding must not run.
    fs::write(root.join("checker.png"), b"invalid PNG").unwrap();
    fs::write(
        root.join("do-not-run.ps1"),
        b"throw 'never execute project scripts'\n",
    )
    .unwrap();
    let before = [
        "luxury.project.json",
        "main.scene.json",
        "checker.png",
        "do-not-run.ps1",
    ]
    .map(|name| (name, fs::read(root.join(name)).unwrap()));
    let cwd = root.join("unrelated cwd");
    fs::create_dir(&cwd).unwrap();
    let output = run(&root, &cwd, &[]);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    let log = String::from_utf8(output.stdout).unwrap();
    assert!(
        log.starts_with("event=owner_check_passed project=588b7ee6-836d-4730-bf26-6d6198ced761")
    );
    assert!(!log.contains(root.to_str().unwrap()));
    let lock = root.join(".luxury-owner.lock");
    assert!(fs::read(&lock).unwrap().is_empty());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 6); // Four inputs + cwd + lock.
    assert_eq!(fs::read_dir(&cwd).unwrap().count(), 0);
    for (name, bytes) in &before {
        assert_eq!(fs::read(root.join(name)).unwrap(), *bytes);
    }
    fs::write(&lock, b"stale metadata must not be truncated").unwrap();
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    fs::write(
        root.join("main.scene.json"),
        b"{ invalid private parser content",
    )
    .unwrap();
    failure(run(&root, &cwd, &[]), "PROJECT_BUSY", &root);
    // The standalone read-only query is NOT an authoring mode/owner claimant.
    drop(owner);
    failure(run(&root, &cwd, &[]), "PROJECT_LOAD_FAILED", &root);
    assert!(ProjectOwner::try_acquire(&root).is_ok());
    fs::write(root.join("main.scene.json"), &before[1].1).unwrap();
    assert!(run(&root, &cwd, &[]).status.success());
    for args in [
        vec!["--smoke"],
        vec!["--query-project", "."],
        vec!["--check-owner", "."],
        vec!["extra"],
    ] {
        failure(
            run(&root, &cwd, &args),
            "--check-owner needs exactly one project root",
            &root,
        );
    }
    let no_root =
        common::output(Command::new(env!("CARGO_BIN_EXE_luxury-player")).arg("--check-owner"));
    failure(
        no_root,
        "--check-owner needs exactly one project root",
        &root,
    );
    assert_eq!(
        fs::read(&lock).unwrap(),
        b"stale metadata must not be truncated"
    );
    for (name, bytes) in &before {
        assert_eq!(fs::read(root.join(name)).unwrap(), *bytes);
    }
    assert_eq!(fs::read_dir(&root).unwrap().count(), 6);
    // All TEMP fixtures intentionally retained; no sentinel deletion.
}
