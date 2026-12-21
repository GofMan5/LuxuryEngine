//! Real headless process check: project inspection never reaches GPU/content init.
mod common;
use std::{fs, path::Path, process::Command};

fn run(root: &Path, cwd: &Path) -> std::process::Output {
    common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--validate-project")
            .arg(root)
            .current_dir(cwd),
    )
}

#[test]
fn validates_from_unrelated_cwd_and_rejects_bad_project_without_gpu() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
    let root = std::env::temp_dir().join(format!(
        "luxury-project-cli-{}-{} Люкс",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    for file in ["luxury.project.json", "main.scene.json", "checker.png"] {
        fs::copy(source.join(file), root.join(file)).unwrap();
    }
    let cwd = root.join("unrelated cwd");
    fs::create_dir(&cwd).unwrap();
    let valid = run(&root, &cwd);
    assert!(valid.status.success(), "{:?}", valid);
    assert!(String::from_utf8_lossy(&valid.stdout).contains("event=project_valid"));
    assert!(valid.stderr.is_empty());
    assert_eq!(fs::read_dir(&cwd).unwrap().count(), 0);
    let before: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    fs::rename(root.join("checker.png"), root.join("checker.saved")).unwrap();
    let missing = run(&root, &cwd);
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    let manifest = fs::read_to_string(root.join("luxury.project.json")).unwrap();
    fs::write(
        root.join("luxury.project.json"),
        manifest.replace("main.scene.json", "../escape.json"),
    )
    .unwrap();
    let traversal = run(&root, &cwd);
    assert!(!traversal.status.success());
    assert!(traversal.stdout.is_empty());
    assert!(String::from_utf8_lossy(&traversal.stderr).contains("traversal"));
    for result in [missing, traversal] {
        let log = String::from_utf8_lossy(&result.stderr);
        assert!(
            !log.contains("GPU:")
                && !log.contains("content_ready")
                && !log.contains("window_ready")
        );
    }
    fs::write(root.join("luxury.project.json"), &manifest).unwrap();
    fs::write(root.join("checker.png"), b"not PNG").unwrap();
    let invalid_image = common::output(
        Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--project")
            .arg(&root)
            .current_dir(&cwd),
    );
    assert!(!invalid_image.status.success());
    let log = String::from_utf8_lossy(&invalid_image.stderr);
    assert!(
        !log.contains("GPU:") && !log.contains("content_ready") && !log.contains("window_ready")
    );
    assert!(log.contains("PNG") || log.contains("png"));
    assert_eq!(fs::read_dir(&root).unwrap().count(), before.len() + 1);
    // Retain <2 KiB of evidence, with no project-created output files.
}
