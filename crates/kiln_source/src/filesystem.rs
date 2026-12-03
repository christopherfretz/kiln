//! Matching canonical path spellings on case-insensitive filesystems.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Whether two canonical paths name the same directory entries. Some
/// filesystems accept case variants while realpath preserves the input
/// case. A differing component must have one matching entry in its
/// parent. Case folding alone cannot establish identity.
pub fn canonical_paths_equal(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if !a.as_os_str().as_encoded_bytes().eq_ignore_ascii_case(b.as_os_str().as_encoded_bytes())
        || !a.exists()
        || !b.exists()
    {
        return false;
    }
    let mut parent = PathBuf::new();
    for (left, right) in a.components().zip(b.components()) {
        if left == right {
            parent.push(left);
            continue;
        }
        let (Component::Normal(name), Component::Normal(_)) = (left, right) else {
            return false;
        };
        let Ok(entries) = fs::read_dir(&parent) else { return false };
        let mut spelling = None;
        for entry in entries {
            let Ok(entry) = entry else { return false };
            let actual = entry.file_name();
            if actual.as_encoded_bytes().eq_ignore_ascii_case(name.as_encoded_bytes())
                && spelling.replace(actual).is_some()
            {
                return false;
            }
        }
        let Some(spelling) = spelling else { return false };
        parent.push(spelling);
    }
    true
}

/// Candidate canonical spellings for case-insensitive paths. Ordinary
/// lookup only consults the index. When case varies, directory entries
/// verify whether the two names are aliases.
#[derive(Clone, Debug, Default)]
pub struct CanonicalPathAliases {
    names: HashMap<OsString, Vec<Arc<Path>>>,
}

impl CanonicalPathAliases {
    /// A previously recorded canonical spelling of this path, if any.
    pub fn get(&self, path: &Path) -> Option<&Arc<Path>> {
        let spellings = self.names.get(&path.as_os_str().to_ascii_lowercase())?;
        spellings.iter().find(|p| canonical_paths_equal(path, p))
    }

    /// Records this canonical path as a candidate.
    pub fn insert(&mut self, path: Arc<Path>) {
        let spellings = self.names.entry(path.as_os_str().to_ascii_lowercase()).or_default();
        if !spellings.contains(&path) {
            spellings.push(path);
        }
    }
}
