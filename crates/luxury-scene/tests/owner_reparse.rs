//! Windows junction rejection using the OS builtin; no privilege/install needed.
#![cfg(windows)]
use luxury_scene::{OwnerError, ProjectOwner};
use std::{fs, path::Path, process::Command};

fn junction(link: &Path, target: &Path) {
    assert!(link.is_absolute() && !link.exists() && target.is_dir());
    let output = Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
#[test]
fn rejects_observed_junction_root_ancestor_and_sentinel_without_following_it() {
    let root = std::env::temp_dir().join(format!(
        "luxury-owner-junction-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let target = root.join("target");
    fs::create_dir(&target).unwrap();
    fs::create_dir(target.join("child")).unwrap();
    fs::write(target.join("unchanged.txt"), b"must not be touched").unwrap();
    let alias = root.join("alias");
    junction(&alias, &target);
    for path in [&alias, &alias.join("child")] {
        assert!(matches!(
            ProjectOwner::try_acquire(path),
            Err(OwnerError::Io(_))
        ));
    }
    assert!(!target.join(".luxury-owner.lock").exists());
    let lock = root.join(".luxury-owner.lock");
    junction(&lock, &target);
    assert!(matches!(
        ProjectOwner::try_acquire(&root),
        Err(OwnerError::Io(_))
    ));
    assert_eq!(
        fs::read(target.join("unchanged.txt")).unwrap(),
        b"must not be touched"
    );
    assert!(!target.join(".luxury-owner.lock").exists());
    // Retain known TEMP paths; no deletion of links/sentinels/targets.
}
