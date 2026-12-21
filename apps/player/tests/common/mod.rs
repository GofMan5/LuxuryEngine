//! Bounded direct-child runner for CPU CLI acceptance tests.
use std::{
    io::Read,
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub fn output(command: &mut Command) -> Output {
    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn capture(reader: impl Read + Send + 'static, limit: u64) -> mpsc::Receiver<Vec<u8>> {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if reader.take(limit + 1).read_to_end(&mut bytes).is_ok() {
                let _ = tx.send(bytes);
            }
        });
        rx
    }
    const STDOUT_LIMIT: u64 = 300 * 1024;
    const STDERR_LIMIT: u64 = 16 * 1024;
    let mut child = OwnedChild(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = capture(child.0.stdout.take().unwrap(), STDOUT_LIMIT);
    let stderr = capture(child.0.stderr.take().unwrap(), STDERR_LIMIT);
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "CPU CLI exceeded deadline; owned child terminated on unwind"
        );
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = stdout
        .recv_timeout(Duration::from_secs(2))
        .expect("bounded stdout completion");
    let stderr = stderr
        .recv_timeout(Duration::from_secs(2))
        .expect("bounded stderr completion");
    assert!(
        stdout.len() <= STDOUT_LIMIT as usize && stderr.len() <= STDERR_LIMIT as usize,
        "CPU CLI exceeded output admission limit"
    );
    Output {
        status,
        stdout,
        stderr,
    }
}
