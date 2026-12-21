//! Debounced file watcher and transactional last-known-good hot-reload registry
//! for WGSL shaders, textures, glTF models, prefabs, and balance JSON data.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotReloadKind {
    ShaderWgsl,
    Texture,
    ModelGltf,
    Prefab,
    BalanceJson,
}

impl HotReloadKind {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "wgsl" => Some(Self::ShaderWgsl),
            "png" | "ktx2" => Some(Self::Texture),
            "gltf" | "glb" => Some(Self::ModelGltf),
            "prefab" => Some(Self::Prefab),
            "json" => Some(Self::BalanceJson),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileFingerprint {
    len: u64,
    modified: Option<SystemTime>,
    pending_since_ms: Option<u64>,
    kind: HotReloadKind,
}

/// Tracks watched files and coalesces burst writes over `debounce_ms`.
#[derive(Debug)]
pub struct DebouncedWatcher {
    debounce_ms: u64,
    tracked: HashMap<PathBuf, FileFingerprint>,
}

impl DebouncedWatcher {
    pub fn new(debounce: Duration) -> Self {
        Self {
            debounce_ms: debounce.as_millis() as u64,
            tracked: HashMap::new(),
        }
    }

    pub fn watch(&mut self, path: PathBuf, kind: HotReloadKind) {
        let meta = fs::metadata(&path).ok();
        self.tracked.insert(
            path,
            FileFingerprint {
                len: meta.as_ref().map_or(0, fs::Metadata::len),
                modified: meta.and_then(|m| m.modified().ok()),
                pending_since_ms: None,
                kind,
            },
        );
    }

    pub fn poll(&mut self, now_ms: u64) -> Vec<(PathBuf, HotReloadKind)> {
        let mut ready = Vec::new();
        for (path, fp) in &mut self.tracked {
            if let Ok(meta) = fs::metadata(path) {
                let len = meta.len();
                let modified = meta.modified().ok();
                if len != fp.len || modified != fp.modified {
                    fp.len = len;
                    fp.modified = modified;
                    fp.pending_since_ms = Some(now_ms);
                }
            }
            if let Some(t0) = fp.pending_since_ms
                && now_ms.saturating_sub(t0) >= self.debounce_ms
            {
                fp.pending_since_ms = None;
                ready.push((path.clone(), fp.kind));
            }
        }
        ready
    }
}

/// Last-known-good asset registry: broken reloads preserve the active version cleanly.
#[derive(Debug)]
pub struct HotReloadRegistry<T> {
    items: HashMap<String, (T, u64)>,
    last_errors: HashMap<String, String>,
}

impl<T> Default for HotReloadRegistry<T> {
    fn default() -> Self {
        Self {
            items: HashMap::new(),
            last_errors: HashMap::new(),
        }
    }
}

impl<T> HotReloadRegistry<T> {
    pub fn insert_initial(&mut self, key: impl Into<String>, val: T) {
        self.items.insert(key.into(), (val, 1));
    }

    pub fn get(&self, key: &str) -> Option<&T> {
        self.items.get(key).map(|(v, _)| v)
    }

    pub fn revision(&self, key: &str) -> u64 {
        self.items.get(key).map_or(0, |(_, rev)| *rev)
    }

    pub fn last_error(&self, key: &str) -> Option<&str> {
        self.last_errors.get(key).map(String::as_str)
    }

    /// Runs `loader`; swaps in the new asset on `Ok`, or keeps previous good value on `Err`.
    pub fn try_reload<E: std::fmt::Display>(
        &mut self,
        key: &str,
        loader: impl FnOnce() -> Result<T, E>,
    ) -> bool {
        match loader() {
            Ok(next) => {
                let next_rev = self.revision(key) + 1;
                self.items.insert(key.to_owned(), (next, next_rev));
                self.last_errors.remove(key);
                true
            }
            Err(err) => {
                self.last_errors.insert(key.to_owned(), err.to_string());
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounced_watcher_coalesces_writes_and_registry_preserves_last_good() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("hot_test_{nanos}.wgsl"));
        fs::write(&path, b"fn main() {}").unwrap();

        let mut watcher = DebouncedWatcher::new(Duration::from_millis(50));
        watcher.watch(path.clone(), HotReloadKind::ShaderWgsl);
        assert!(watcher.poll(100).is_empty());

        fs::write(&path, b"fn main() { let x = 1; }").unwrap();
        assert!(watcher.poll(120).is_empty(), "must wait debounce window");
        let events = watcher.poll(175);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].1, HotReloadKind::ShaderWgsl);

        let mut reg = HotReloadRegistry::default();
        reg.insert_initial("mesh.wgsl", "GOOD_SHADER_V1".to_owned());
        assert!(!reg.try_reload("mesh.wgsl", || Err::<String, _>("syntax error line 4")));
        assert_eq!(
            reg.get("mesh.wgsl").map(String::as_str),
            Some("GOOD_SHADER_V1")
        );
        assert_eq!(reg.revision("mesh.wgsl"), 1);
        assert!(
            reg.last_error("mesh.wgsl")
                .unwrap()
                .contains("syntax error")
        );

        assert!(reg.try_reload("mesh.wgsl", || Ok::<String, &str>("GOOD_SHADER_V2".into())));
        assert_eq!(
            reg.get("mesh.wgsl").map(String::as_str),
            Some("GOOD_SHADER_V2")
        );
        assert_eq!(reg.revision("mesh.wgsl"), 2);
        assert!(reg.last_error("mesh.wgsl").is_none());

        let _ = fs::remove_file(&path);
    }
}
