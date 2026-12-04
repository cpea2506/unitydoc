//! Image pipeline: resolve `<img source>` against the docs folder, copy each file
//! once into `img/<hash>-<name>`, dedupe identical content.
//!
//! Sources are relative paths such as `../StaticFiles/ScriptRefImages/X.png`.
//! Extensions can be upper case on disk (`.PNG`), so lookups fall back to a
//! case-insensitive directory match. Missing files are counted, never fatal.

use crate::model::sanitize_name;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Images {
    base: PathBuf,
    out_dir: PathBuf,
    state: Mutex<State>,
    pub copied: AtomicUsize,
    pub deduped: AtomicUsize,
    pub bytes: AtomicUsize,
}

#[derive(Default)]
struct State {
    by_source: HashMap<PathBuf, Option<String>>,
    by_hash: HashMap<u64, String>,
    missing: Vec<String>,
}

/// FNV-1a 64-bit over bytes. Content key, never name or location.
pub fn fnv1a_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Lexically resolve `..` and `.` without touching the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

impl Images {
    /// `base` is the folder the page files live in (`.../ScriptReference`).
    pub fn new(base: &Path, out: &Path) -> Images {
        Images {
            base: base.to_path_buf(),
            out_dir: out.join("img"),
            state: Mutex::new(State::default()),
            copied: AtomicUsize::new(0),
            deduped: AtomicUsize::new(0),
            bytes: AtomicUsize::new(0),
        }
    }

    pub fn missing(&self) -> Vec<String> {
        self.state.lock().unwrap().missing.clone()
    }

    pub fn missing_count(&self) -> usize {
        self.state.lock().unwrap().missing.len()
    }

    /// Resolve and copy one image. Returns the site-relative path (`img/...`),
    /// or `None` when the file is missing.
    pub fn publish(&self, source: &str) -> Option<String> {
        let path = normalize(&self.base.join(source.split(['#', '?']).next()?));
        let mut state = self.state.lock().unwrap();
        if let Some(done) = state.by_source.get(&path) {
            return done.clone();
        }
        let result = self.copy_locked(&path, &mut state);
        if result.is_none() {
            state.missing.push(source.to_string());
        }
        state.by_source.insert(path, result.clone());
        result
    }

    fn copy_locked(&self, path: &Path, state: &mut State) -> Option<String> {
        let found = find_case_insensitive(path)?;
        let data = std::fs::read(&found).ok()?;
        let hash = fnv1a_hash(&data);
        if let Some(existing) = state.by_hash.get(&hash) {
            self.deduped.fetch_add(1, Ordering::Relaxed);
            return Some(existing.clone());
        }
        let stem = found.file_stem()?.to_string_lossy().to_string();
        let extension = found.extension()?.to_string_lossy().to_lowercase();
        let published_path =
            format!("img/{:08x}-{}.{}", hash >> 32, sanitize_name(&stem), extension);
        std::fs::create_dir_all(&self.out_dir).ok()?;
        let target = self.out_dir.join(published_path.trim_start_matches("img/"));
        std::fs::write(target, &data).ok()?;
        self.copied.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(data.len(), Ordering::Relaxed);
        state.by_hash.insert(hash, published_path.clone());
        Some(published_path)
    }
}

/// Return `path` if it exists, else a sibling whose name matches ignoring case.
fn find_case_insensitive(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let wanted = path.file_name()?.to_string_lossy().to_lowercase();
    std::fs::read_dir(path.parent()?)
        .ok()?
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().to_lowercase() == wanted)
        .map(|entry| entry.path())
}

/// True when a path looks like an image or media file we can copy.
pub fn is_media(path: &str) -> bool {
    let lower = path.split(['#', '?']).next().unwrap_or("").to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp"].iter().any(|suffix| lower.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable() {
        assert_eq!(fnv1a_hash(b"abc"), fnv1a_hash(b"abc"));
        assert_ne!(fnv1a_hash(b"abc"), fnv1a_hash(b"abd"));
    }

    #[test]
    fn normalizes_parent_dirs() {
        let p = normalize(Path::new("a/b/../StaticFiles/./x.png"));
        assert_eq!(p, PathBuf::from("a/StaticFiles/x.png"));
    }

    #[test]
    fn media_detection() {
        assert!(is_media("../x/Y.PNG"));
        assert!(!is_media("Foo.html"));
    }
}
