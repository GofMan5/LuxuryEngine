//! Real local Windows process/handle coordination, not a hostile-path sandbox.
#![cfg(windows)]
use luxury_scene::{OwnerError, ProjectOwner};
use std::{
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

// Only invoked by this integration executable's parent test. Parent bounds
// acquire/load readiness; the post-READY deadline also limits holding time
// if the parent test runner itself is interrupted.
#[test]
#[ignore = "test-only subprocess helper, directly launched by acceptance test"]
fn owner_helper() {
    let role = std::env::var("LUXURY_OWNER_TEST_ROLE").unwrap();
    let _owner = match role.as_str() {
        "hold" => {
            let root = PathBuf::from(std::env::var_os("LUXURY_OWNER_TEST_ROOT").unwrap());
            let owner = ProjectOwner::try_acquire(&root).unwrap();
            assert_eq!(owner.load_snapshot().unwrap().entity_count(), 1);
            Some(owner)
        }
        "idle" => None,
        _ => panic!("Unexpected test role"),
    };
    println!("LUXURY_OWNER_READY");
    io::stdout().flush().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut byte = [0];
        let _ = io::stdin().read(&mut byte);
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(Duration::from_secs(15));
}

struct TestChild(Child);
impl TestChild {
    fn start(role: &str, root: &Path) -> Self {
        let mut child = Self(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "owner_helper", "--ignored", "--nocapture"])
                .env("LUXURY_OWNER_TEST_ROLE", role)
                .env("LUXURY_OWNER_TEST_ROOT", root)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let stdout = child.0.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            // Even failed/misbehaving helper output remains bounded.
            for line in io::BufReader::new(stdout.take(4096)).lines() {
                if line.is_ok_and(|line| line == "LUXURY_OWNER_READY") {
                    let _ = tx.send(());
                    // Keep draining until EOF: closing the read end at READY
                    // makes the Rust test harness fail on its final stdout.
                }
            }
        });
        rx.recv_timeout(Duration::from_secs(8))
            .expect("helper must become ready while owning lock");
        child
    }
    fn finish(&mut self) {
        self.0.stdin.take(); // EOF exits normally; don't wait indefinitely.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                assert!(status.success());
                return;
            }
            if Instant::now() >= deadline {
                panic!("Helper failed to exit on EOF");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Drop for TestChild {
    fn drop(&mut self) {
        self.0.stdin.take();
        let _ = self.0.kill(); // Child identity, never a guessed/reused PID.
        let _ = self.0.wait();
    }
}
fn fixture() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT_FIXTURE_ID: AtomicUsize = AtomicUsize::new(0);
    let seq = NEXT_FIXTURE_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "luxury-owner-{}-{}-{} Люкс project",
        std::process::id(),
        seq,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    for name in ["luxury.project.json", "main.scene.json", "checker.png"] {
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../samples/sprite-project")
                .join(name),
            root.join(name),
        )
        .unwrap();
    }
    root
}
fn busy(root: &Path) {
    assert!(matches!(
        ProjectOwner::try_acquire(root),
        Err(OwnerError::Busy)
    ));
}

#[test]
fn owner_contention_aliases_normal_exit_crash_and_no_inherited_handles() {
    let root = fixture();
    let lock = root.join(".luxury-owner.lock");
    let old_metadata = b"stale PID=1; not authoritative; do not truncate";
    fs::write(&lock, old_metadata).unwrap();
    let source = fs::read(root.join("main.scene.json")).unwrap();
    let mut child = TestChild::start("hold", &root);
    busy(&root);
    busy(&root.join("."));
    busy(&PathBuf::from(root.to_str().unwrap().to_ascii_uppercase()));
    // Busy is decided BEFORE attempting malformed scene load.
    fs::write(root.join("main.scene.json"), b"{ invalid").unwrap();
    busy(&root);
    fs::write(root.join("main.scene.json"), &source).unwrap();
    let copy = fixture(); // Same manifest GUID, different filesystem root.
    let independent = ProjectOwner::try_acquire(&copy).unwrap();
    assert_eq!(independent.load_snapshot().unwrap().entity_count(), 1);
    drop(independent);
    // These resolved absolute paths name this test's own existing TEMP fixtures.
    // No rename should happen while live handles deny FILE_SHARE_DELETE.
    assert!(root.is_absolute() && root.is_dir() && lock.is_file());
    assert!(fs::rename(&lock, root.join("sentinel-renamed")).is_err());
    assert!(fs::rename(&root, root.with_extension("renamed")).is_err());
    child.finish();
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    let snapshot = owner.load_snapshot().unwrap();
    busy(&root); // Independent handles in SAME process also contend.
    drop(owner);
    assert_eq!(snapshot.entity_count(), 1); // Snapshot is not an ownership lease.
    assert_eq!(fs::read(&lock).unwrap(), old_metadata);

    let mut killed = TestChild::start("hold", &root);
    killed.0.kill().unwrap();
    killed.0.wait().unwrap(); // Reap before testing OS release.
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    // A child is spawned WHILE handles are live; drop must release even though
    // the direct child remains running. No grandchildren or inherited stdio.
    let mut idle = TestChild::start("idle", &root);
    drop(owner);
    assert!(idle.0.try_wait().unwrap().is_none());
    let reacquired = ProjectOwner::try_acquire(&root).unwrap();
    assert_eq!(reacquired.load_snapshot().unwrap().entity_count(), 1);
    drop(reacquired);
    idle.finish();
    assert_eq!(fs::read(&lock).unwrap(), old_metadata);
    assert_eq!(fs::read(root.join("main.scene.json")).unwrap(), source);
    // Small fixture retained; lock file is NEVER removed as cleanup.
}

#[test]
fn invalid_roots_lock_shapes_and_load_failure_do_not_claim_ownership() {
    let root = fixture();
    let lock = root.join(".luxury-owner.lock");
    assert!(matches!(
        ProjectOwner::try_acquire(&root.join("missing")),
        Err(OwnerError::Io(_))
    ));
    assert!(matches!(
        ProjectOwner::try_acquire(&root.join("checker.png")),
        Err(OwnerError::Io(_))
    ));
    fs::create_dir(&lock).unwrap();
    assert!(matches!(
        ProjectOwner::try_acquire(&root),
        Err(OwnerError::Io(_))
    ));
    assert!(root.is_absolute() && lock.is_dir());
    fs::rename(&lock, root.join("invalid-sentinel-directory")).unwrap();
    fs::write(root.join("main.scene.json"), b"{ invalid").unwrap();
    let owner = ProjectOwner::try_acquire(&root).unwrap();
    assert!(owner.load_snapshot().is_err());
    drop(owner);
    assert!(ProjectOwner::try_acquire(&root).is_ok());
    assert!(fs::read(&lock).unwrap().is_empty());
}
