//! Dynamic World Delta persistence (buildings, doors, containers, vehicles, players)
//! with SHA-256 verification, atomic `.tmp`/`.bak` replacement, and non-blocking IO thread checkpoints.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use uuid::Uuid;

pub const WORLD_DELTA_MAGIC: &[u8; 8] = b"LUXDELT1";
pub const WORLD_DELTA_VERSION: u32 = 1;
const MAX_DELTA_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldDeltaEntry {
    pub id: Uuid,
    pub kind: String,
    pub position: [f32; 3],
    pub rotation_xyzw: [f32; 4],
    pub state_json: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldDeltaSnapshot {
    pub format_version: u32,
    pub tick: u64,
    pub saved_unix_ms: u64,
    pub entries: Vec<WorldDeltaEntry>,
}

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn encode_world_delta(snapshot: &WorldDeltaSnapshot) -> io::Result<Vec<u8>> {
    let json = serde_json::to_vec(snapshot)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    if json.len() > MAX_DELTA_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "world delta exceeds size limit",
        ));
    }
    let checksum = sha256_bytes(&json);
    let mut out = Vec::with_capacity(8 + 4 + 32 + json.len());
    out.extend_from_slice(WORLD_DELTA_MAGIC);
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&checksum);
    out.extend_from_slice(&json);
    Ok(out)
}

pub fn decode_world_delta(raw: &[u8]) -> io::Result<WorldDeltaSnapshot> {
    if raw.len() < 8 + 4 + 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "world delta file truncated",
        ));
    }
    if &raw[..8] != WORLD_DELTA_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid world delta magic",
        ));
    }
    let len = u32::from_le_bytes(raw[8..12].try_into().expect("4 bytes")) as usize;
    if len > MAX_DELTA_BYTES || raw.len() != 44 + len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "world delta payload length mismatch",
        ));
    }
    let expected = &raw[12..44];
    let payload = &raw[44..];
    if sha256_bytes(payload) != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "world delta checksum mismatch",
        ));
    }
    serde_json::from_slice(payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}

fn backup_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

fn temp_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

/// Atomically writes `snapshot` to `.tmp`, rotates live -> `.bak`, and swaps `.tmp` -> live.
pub fn save_delta_atomic(path: &Path, snapshot: &WorldDeltaSnapshot) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let bytes = encode_world_delta(snapshot)?;
    let tmp = temp_path(path);
    {
        let mut f = File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    let bak = backup_path(path);
    if path.exists() {
        let _ = fs::remove_file(&bak);
        fs::rename(path, &bak)?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Loads live `path`, automatically falling back to `.bak` if live is missing or corrupted.
pub fn load_delta_with_recovery(path: &Path) -> io::Result<WorldDeltaSnapshot> {
    if let Ok(bytes) = fs::read(path)
        && let Ok(snap) = decode_world_delta(&bytes)
    {
        return Ok(snap);
    }
    let bak = backup_path(path);
    let bytes = fs::read(&bak)?;
    decode_world_delta(&bytes)
}

/// Asynchronous IO thread checkpoint writer: `enqueue` never blocks the fixed server tick.
pub struct AsyncCheckpointSaver {
    tx: Option<mpsc::SyncSender<WorldDeltaSnapshot>>,
    handle: Option<JoinHandle<()>>,
    completed: Arc<AtomicU64>,
    last_error: Arc<std::sync::Mutex<Option<String>>>,
}

impl AsyncCheckpointSaver {
    pub fn spawn(path: PathBuf) -> Self {
        let (tx, rx) = mpsc::sync_channel::<WorldDeltaSnapshot>(4);
        let completed = Arc::new(AtomicU64::new(0));
        let last_error = Arc::new(std::sync::Mutex::new(None));
        let completed_bg = Arc::clone(&completed);
        let err_bg = Arc::clone(&last_error);
        let handle = thread::Builder::new()
            .name("luxury-checkpoint-io".to_owned())
            .spawn(move || {
                while let Ok(snap) = rx.recv() {
                    if let Err(e) = save_delta_atomic(&path, &snap) {
                        if let Ok(mut guard) = err_bg.lock() {
                            *guard = Some(e.to_string());
                        }
                    } else {
                        completed_bg.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })
            .ok();
        Self {
            tx: Some(tx),
            handle,
            completed,
            last_error,
        }
    }

    pub fn enqueue(&self, snapshot: WorldDeltaSnapshot) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(snapshot).is_ok())
    }

    pub fn completed_count(&self) -> u64 {
        self.completed.load(Ordering::Relaxed)
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|g| g.clone())
    }
}

impl Drop for AsyncCheckpointSaver {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn async_world_delta_checkpoint_saves_atomically_with_bak_recovery() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base =
            std::env::temp_dir().join(format!("luxury_net_delta_{}_{}", std::process::id(), nanos));
        fs::create_dir_all(&base).unwrap();
        let target = base.join("world.delta");
        let snap1 = WorldDeltaSnapshot {
            format_version: WORLD_DELTA_VERSION,
            tick: 100,
            saved_unix_ms: 1_700_000_000,
            entries: vec![WorldDeltaEntry {
                id: Uuid::from_u128(11),
                kind: "door".into(),
                position: [12.0, 0.0, -4.0],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                state_json: r#"{"open":true}"#.into(),
            }],
        };
        let mut snap2 = snap1.clone();
        snap2.tick = 200;

        {
            let saver = AsyncCheckpointSaver::spawn(target.clone());
            assert!(saver.enqueue(snap1.clone()));
            for _ in 0..40 {
                if saver.completed_count() >= 1 {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            assert!(saver.enqueue(snap2.clone()));
        } // Drop cleanly joins IO thread.
        let loaded2 = load_delta_with_recovery(&target).unwrap();
        assert_eq!(loaded2.tick, snap2.tick);
        // Corrupt primary live file -> must cleanly recover `.bak` (`snap1`).
        fs::write(&target, b"CORRUPT").unwrap();
        let recovered = load_delta_with_recovery(&target).unwrap();
        assert_eq!(recovered.tick, snap1.tick);
        let _ = fs::remove_dir_all(&base);
    }
}
