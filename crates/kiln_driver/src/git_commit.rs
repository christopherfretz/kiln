//! The commit kiln is built from, and the files that say when it is
//! another one (spec/driver.md "Version"; WP-6076). `build.rs` compiles
//! this file to record it, and `tests/git_commit.rs` to test it; the crate
//! itself does not.

use std::path::Path;
use std::process::Command;

/// A short commit id: 7 to 40 hex digits.
pub(crate) fn valid_sha(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The commit to record for the workspace `root`: `given`
/// (`$KILN_GIT_SHA`) if it is one, else the 12-digit id of `HEAD` when
/// `root` is the root of a git work tree (a source archive unpacked inside
/// some other repository must not take that repository's commit).
///
/// `watch` gets each file or directory that a commit, a checkout or any
/// other update of `HEAD` changes or removes. Each exists: cargo runs a
/// script on every build while a path it watches is missing. They are:
///
/// - `HEAD`: a checkout, and a commit on a detached `HEAD`. A linked work
///   tree has its own.
/// - The file of the branch `HEAD` names, when there is one: it holds the
///   commit, and `git pack-refs` removes it.
/// - Without that file, `packed-refs` holds the commit, and the next one
///   makes the file, which is no change of any file here. But git appends
///   each update of a branch to the branch's reflog, from whichever work
///   tree, and packing leaves the reflog alone. Without a reflog
///   (`core.logAllRefUpdates`), the nearest directory above the branch's
///   file: other branches are in it, so a commit on one of those runs the
///   script too, until this branch has its file.
/// - With git's `reftable` format, where no branch has a file, the lists
///   of tables of the work tree and of the repository: any update of any
///   branch runs the script.
///
/// `HEAD` without a commit is watched as well, for the first one.
pub(crate) fn git_commit(
    root: &Path,
    given: Option<&str>,
    watch: &mut dyn FnMut(&Path),
) -> Option<String> {
    if let Some(s) = given.map(str::trim).filter(|s| valid_sha(s)) {
        return Some(s.to_owned());
    }
    let top = git(root, &["rev-parse", "--show-toplevel"])?;
    if std::fs::canonicalize(top).ok()? != std::fs::canonicalize(root).ok()? {
        return None;
    }
    let path = |name: &str| git(root, &["rev-parse", "--git-path", name]).map(|p| root.join(p));
    let mut add = |p: &Path| {
        let there = p.exists();
        if there {
            watch(p);
        }
        there
    };
    if git(root, &["rev-parse", "--show-ref-format"]).as_deref() == Some("reftable") {
        for dir in ["--git-dir", "--git-common-dir"] {
            if let Some(d) = git(root, &["rev-parse", dir]) {
                add(&root.join(d).join("reftable/tables.list"));
            }
        }
    } else {
        add(&path("HEAD")?);
        if let Some(branch) = git(root, &["symbolic-ref", "-q", "HEAD"]) {
            let file = path(&branch)?;
            if !add(&file) {
                add(&path("packed-refs")?);
                if !add(&path(&format!("logs/{branch}"))?) {
                    file.ancestors().skip(1).find(|d| add(d));
                }
            }
        }
    }
    git(root, &["rev-parse", "-q", "--verify", "--short=12", "HEAD"]).filter(|s| valid_sha(s))
}

/// What `git` prints in `dir`, about the repository `dir` is in: in a hook,
/// variables name the repository the hook runs for.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut c = Command::new("git");
    for v in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"] {
        c.env_remove(v);
    }
    let o = c.arg("-C").arg(dir).args(args).output().ok()?;
    if !o.status.success() {
        return None;
    }
    let s = String::from_utf8(o.stdout).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}
