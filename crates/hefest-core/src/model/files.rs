//! The workspace's file list: every file under the root that is not ignored, as sorted
//! `/`-separated relative paths. Scanning and watching the disk is `hefest-fs`'s job.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct FileIndex {
    root: PathBuf,
    files: Vec<String>,
    version: u64,
}

/// Converts a path relative to `root` into the index form (`a/b/c.rs`).
pub fn to_rel(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let mut out = String::new();
    for (i, comp) in rel.components().enumerate() {
        if i > 0 {
            out.push('/');
        }
        out.push_str(comp.as_os_str().to_str()?);
    }
    (!out.is_empty()).then_some(out)
}

impl FileIndex {
    pub fn empty(root: PathBuf) -> Self {
        Self {
            root,
            files: Vec::new(),
            version: 0,
        }
    }

    /// An index of `files` (relative, `/`-separated) under `root`.
    pub fn new(root: PathBuf, mut files: Vec<String>) -> Self {
        files.sort_unstable();
        files.dedup();
        Self {
            root,
            files,
            version: 1,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn files(&self) -> &[String] {
        &self.files
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Changes whenever the file list changes.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn abs(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.root.clone(), |p, c| p.join(c))
    }

    pub fn rel(&self, abs: &Path) -> Option<String> {
        to_rel(&self.root, abs)
    }

    pub fn contains(&self, rel: &str) -> bool {
        self.files.binary_search_by(|f| f.as_str().cmp(rel)).is_ok()
    }

    pub fn insert(&mut self, rel: String) -> bool {
        match self.files.binary_search(&rel) {
            Ok(_) => false,
            Err(i) => {
                self.files.insert(i, rel);
                self.version += 1;
                true
            }
        }
    }

    /// Removes `rel` and, if it was a directory, everything under it.
    pub fn remove(&mut self, rel: &str) -> usize {
        let prefix = format!("{rel}/");
        let before = self.files.len();
        self.files.retain(|f| f != rel && !f.starts_with(&prefix));
        let removed = before - self.files.len();
        if removed > 0 {
            self.version += 1;
        }
        removed
    }

    /// Replaces the contents of a directory subtree (after rescanning it).
    pub fn replace_dir(&mut self, dir_rel: &str, files: Vec<String>) {
        self.remove(dir_rel);
        for f in files {
            if let Err(i) = self.files.binary_search(&f) {
                self.files.insert(i, f);
            }
        }
        self.version += 1;
    }

    /// Replaces everything (after a full rescan), keeping the version monotonic.
    pub fn replace_all(&mut self, other: FileIndex) {
        self.files = other.files;
        self.version += 1;
    }
}
