//! The recorded commit (spec/driver.md "Version"; WP-6076): after each
//! commit, checkout or other update of `HEAD` in a made-up repository, one
//! of the files the build script had cargo watch is another one, and the
//! commit read is the new one.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../src/git_commit.rs"]
mod git_commit;

use git_commit::{git_commit, valid_sha};

/// A directory for repositories, removed at the end.
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("kiln-git-commit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    /// A repository on branch `main` with one commit, all its branches in
    /// `packed-refs`.
    fn repo(name: &str) -> (Self, PathBuf) {
        let t = Self::new(name);
        let r = t.0.join("r");
        std::fs::create_dir(&r).unwrap();
        run(&r, &["init", "-q"]);
        run(&r, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        commit(&r);
        run(&r, &["pack-refs", "--all"]);
        assert!(!r.join(".git/refs/heads/main").exists());
        (t, r)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `git` with an identity of its own, no configuration of the user or the
/// machine, and nothing from a git that runs this test.
fn git(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(|k| k.starts_with("GIT_")) {
            c.env_remove(k);
        }
    }
    for who in ["GIT_AUTHOR", "GIT_COMMITTER"] {
        c.env(format!("{who}_NAME"), "t").env(format!("{who}_EMAIL"), "t@example.org");
    }
    c.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").env("HOME", dir);
    c.arg("-C").arg(dir).args(["-c", "protocol.file.allow=always"]).args(args);
    c
}

fn run(dir: &Path, args: &[&str]) -> String {
    let o = git(dir, args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap().trim().to_owned()
}

/// A commit unlike any other: no two of a test have the same id.
fn commit(dir: &Path) {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    run(dir, &["commit", "-q", "--allow-empty", "-m", &n.to_string()]);
}

fn read(root: &Path) -> (Option<String>, Vec<PathBuf>) {
    let mut watched = Vec::new();
    let sha = git_commit(root, None, &mut |p| watched.push(p.to_path_buf()));
    (sha, watched)
}

/// What cargo looks at, without its times: the bytes of each file, and
/// for a directory of each file in it.
fn contents(paths: &[PathBuf]) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut all = BTreeMap::new();
    let mut todo = paths.to_vec();
    while let Some(p) = todo.pop() {
        if p.is_dir() {
            todo.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        }
        let bytes = std::fs::read(&p).ok();
        all.insert(p, bytes);
    }
    all
}

/// `change` moves `HEAD` of the work tree `root`: cargo sees it in what was
/// watched before, and the commit is right before and after. Gives the
/// paths watched before.
#[track_caller]
fn moves(root: &Path, what: &str, change: impl FnOnce()) -> Vec<PathBuf> {
    let head =
        || git(root, &["rev-parse", "-q", "--verify", "--short=12", "HEAD"]).output().unwrap();
    let head = || {
        Some(String::from_utf8(head().stdout).unwrap().trim().to_owned()).filter(|s| !s.is_empty())
    };
    let (before, watched) = read(root);
    assert_eq!(before, head(), "{what}");
    assert!(!watched.is_empty(), "{what}");
    for p in &watched {
        assert!(p.exists(), "{what}: cargo would run the script on every build: {}", p.display());
    }
    let old = contents(&watched);
    assert_eq!(read(root), (before.clone(), watched.clone()), "{what}: without a change");
    assert_eq!(contents(&watched), old, "{what}: reading changes nothing");
    change();
    let (after, _) = read(root);
    assert_eq!(after, head(), "{what}");
    assert_ne!(after, before, "{what}: moved");
    assert_ne!(contents(&watched), old, "{what}: cargo sees no change in {watched:?}");
    watched
}

/// Each way to move the packed branch `b` of `root`, and `HEAD` off it.
fn every_move(root: &Path, b: &str) {
    let file = PathBuf::from(run(root, &["rev-parse", "--git-path", &format!("refs/heads/{b}")]));
    let file = root.join(file);
    let pack = || {
        run(root, &["pack-refs", "--all"]);
        assert!(!file.exists());
    };
    moves(root, "commit", || commit(root));
    assert!(file.exists());
    moves(root, "commit, the branch has a file", || commit(root));
    pack();
    moves(root, "amend", || {
        run(root, &["commit", "-q", "--amend", "--allow-empty", "-m", "a"]);
    });
    pack();
    moves(root, "reset", || {
        run(root, &["reset", "-q", "--hard", "HEAD~1"]);
    });
    pack();
    let side = format!("{b}-side");
    moves(root, "checkout of a new branch, commit", || {
        run(root, &["checkout", "-q", "-b", &side]);
        commit(root);
    });
    pack();
    moves(root, "checkout", || {
        run(root, &["checkout", "-q", b]);
    });
    moves(root, "fast forward", || {
        run(root, &["merge", "-q", "--ff-only", &side]);
    });
    commit(root);
    run(root, &["checkout", "-q", &side]);
    commit(root);
    pack();
    moves(root, "rebase", || {
        run(root, &["rebase", "-q", "--keep-empty", b]);
    });
    run(root, &["checkout", "-q", b]);
    commit(root);
    pack();
    moves(root, "merge", || {
        run(root, &["merge", "-q", "--no-ff", "-m", "m", &side]);
    });
    pack();
    let commit_of = |rev: &str| run(root, &["rev-parse", rev]);
    // From another work tree, or a tool: `HEAD` and its reflog are not
    // written there in every version of git.
    let name = format!("refs/heads/{b}");
    let old = commit_of("HEAD~1");
    moves(root, "update-ref", || {
        run(root, &["update-ref", &name, &old]);
    });
    pack();
    run(root, &["checkout", "-q", "--detach"]);
    moves(root, "commit, detached", || commit(root));
    moves(root, "checkout, detached", || {
        run(root, &["checkout", "-q", "HEAD~1"]);
    });
    run(root, &["checkout", "-q", b]);
    commit(root);
}

#[test]
fn a_branch_that_is_only_packed() {
    let (_t, r) = Tmp::repo("packed");
    every_move(&r, "main");
}

#[test]
fn a_linked_work_tree() {
    let (t, r) = Tmp::repo("linked");
    let w = t.0.join("w");
    run(&r, &["worktree", "add", "-q", "-b", "ext/w", w.to_str().unwrap()]);
    commit(&w);
    run(&w, &["pack-refs", "--all"]);
    assert!(w.join(".git").is_file());
    let watched = moves(&w, "update from the other work tree", || {
        run(&r, &["update-ref", "refs/heads/ext/w", "HEAD"]);
    });
    // Not a file that a commit in the other work tree changes.
    let old = contents(&watched);
    run(&w, &["pack-refs", "--all"]);
    let (_, watched) = read(&w);
    let packed = contents(&watched);
    commit(&r);
    assert_eq!(contents(&watched), packed, "a commit in the other work tree");
    assert_ne!(old, packed);
    every_move(&w, "ext/w");
}

/// The nearest directory stands for the branch's file, also when the
/// branch's own directory is gone.
#[test]
fn without_a_reflog() {
    let (t, r) = Tmp::repo("noreflog");
    let w = t.0.join("w");
    run(&r, &["config", "core.logAllRefUpdates", "false"]);
    run(&r, &["worktree", "add", "-q", "-b", "ext/w", w.to_str().unwrap()]);
    commit(&w);
    run(&w, &["pack-refs", "--all"]);
    std::fs::remove_dir_all(r.join(".git/logs")).unwrap();
    let _ = std::fs::remove_dir(r.join(".git/refs/heads/ext"));
    let watched = moves(&w, "commit", || commit(&w));
    assert!(watched.contains(&r.join(".git/refs/heads")), "{watched:?}");
    // The file is there now: the directory is not watched.
    let watched = moves(&w, "next commit", || commit(&w));
    assert!(watched.iter().all(|p| p.is_file()), "{watched:?}");
    every_move(&w, "ext/w");
    every_move(&r, "main");
}

/// Another git (`JGit`) can write a commit into `packed-refs` itself.
#[test]
fn a_commit_written_into_packed_refs() {
    let (_t, r) = Tmp::repo("packedrefs");
    let old = run(&r, &["rev-parse", "HEAD"]);
    commit(&r);
    run(&r, &["pack-refs", "--all"]);
    let new = run(&r, &["rev-parse", "HEAD"]);
    moves(&r, "packed-refs", || {
        let f = r.join(".git/packed-refs");
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains(&new));
        std::fs::write(&f, text.replace(&new, &old)).unwrap();
    });
}

#[test]
fn a_submodule() {
    let (t, r) = Tmp::repo("submodule");
    let s = t.0.join("super");
    std::fs::create_dir(&s).unwrap();
    run(&s, &["init", "-q"]);
    commit(&s);
    run(&s, &["submodule", "--quiet", "add", r.to_str().unwrap(), "k"]);
    let k = s.join("k");
    assert!(k.join(".git").is_file());
    assert_ne!(read(&k).0, read(&s).0);
    run(&k, &["pack-refs", "--all"]);
    every_move(&k, "main");
    let (_, watched) = read(&k);
    let old = contents(&watched);
    commit(&s);
    assert_eq!(contents(&watched), old, "a commit of the outer repository");
    run(&s, &["add", "k"]);
    commit(&s);
    run(&k, &["checkout", "-q", "--detach", "HEAD~1"]);
    moves(&k, "submodule update", || {
        run(&s, &["submodule", "--quiet", "update"]);
    });
}

#[test]
fn a_shallow_clone() {
    let (t, r) = Tmp::repo("shallow");
    commit(&r);
    let url = format!("file://{}", r.display());
    run(&t.0, &["clone", "-q", "--depth=1", &url, "c"]);
    let c = t.0.join("c");
    assert_eq!(run(&c, &["rev-parse", "--is-shallow-repository"]), "true");
    run(&c, &["pack-refs", "--all"]);
    commit(&r);
    moves(&c, "fetch and fast forward", || {
        run(&c, &["pull", "-q", "--ff-only"]);
    });
    run(&c, &["pack-refs", "--all"]);
    every_move(&c, "main");
}

#[test]
fn before_the_first_commit() {
    let t = Tmp::new("unborn");
    run(&t.0, &["init", "-q"]);
    assert_eq!(read(&t.0).0, None);
    moves(&t.0, "first commit", || commit(&t.0));
}

/// Git 2.45 and later can keep refs in tables. An older one cannot read
/// such a repository at all: only then there is nothing to test, and the
/// line that says so goes to the handle, past the harness's capture.
#[test]
fn tables_of_refs() {
    let t = Tmp::new("reftable");
    let r = t.0.join("r");
    std::fs::create_dir(&r).unwrap();
    let version = run(&r, &["version"]);
    let mut n = version.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<u32>().ok());
    if (n.next(), n.next()) < (Some(2), Some(45)) {
        let line = format!("skipped: tables_of_refs: {version} has no reftable format\n");
        let _ = std::io::stderr().write_all(line.as_bytes());
        return;
    }
    run(&r, &["init", "-q", "--ref-format=reftable"]);
    commit(&r);
    moves(&r, "commit", || commit(&r));
    moves(&r, "reset", || {
        run(&r, &["reset", "-q", "--hard", "HEAD~1"]);
    });
    let w = t.0.join("w");
    run(&r, &["worktree", "add", "-q", "-b", "w", w.to_str().unwrap()]);
    commit(&w);
    moves(&w, "commit in a linked work tree", || commit(&w));
    moves(&w, "update from the other work tree", || {
        run(&r, &["update-ref", "refs/heads/w", "HEAD"]);
    });
    commit(&w);
    moves(&w, "checkout in a linked work tree", || {
        run(&w, &["checkout", "-q", "--detach", "HEAD~1"]);
    });
    moves(&w, "commit, detached", || commit(&w));
}

/// Neither a directory without git nor one inside another repository has a
/// commit, or anything to watch.
#[test]
fn no_repository_of_its_own() {
    let (t, r) = Tmp::repo("outside");
    let inside = r.join("archive");
    std::fs::create_dir(&inside).unwrap();
    assert_eq!(read(&inside), (None, Vec::new()));
    let none = t.0.join("none");
    std::fs::create_dir(&none).unwrap();
    assert_eq!(read(&none), (None, Vec::new()));
}

#[test]
fn kiln_git_sha() {
    let (t, r) = Tmp::repo("given");
    let mut n = 0;
    // It wins in kiln's own repository with another `HEAD`, inside another
    // repository, and without one; and nothing is watched.
    let inside = r.join("archive");
    let none = t.0.join("none");
    for dir in [&r, &inside, &none] {
        std::fs::create_dir_all(dir).unwrap();
        let given = git_commit(dir, Some(" 0a1b2c3\n"), &mut |_| n += 1);
        assert_eq!((given.as_deref(), n), (Some("0a1b2c3"), 0), "{}", dir.display());
    }
    assert_ne!(read(&r).0.unwrap()[..7], *"0a1b2c3");
    // One that is no commit id is not taken.
    for bad in ["", "main", "0a1b2c", "0a1b2c3g"] {
        assert!(!valid_sha(bad), "{bad}");
        assert_eq!(git_commit(&r, Some(bad), &mut |_| ()), read(&r).0, "{bad}");
    }
}

/// A hook of the repository around kiln's sets `GIT_DIR`: the commit and
/// what is watched are kiln's all the same. The test runs itself again with
/// each variable.
#[test]
fn in_a_hook_of_another_repository() {
    const ROOT: &str = "KILN_TEST_GIT_COMMIT_ROOT";
    if let Some(root) = std::env::var_os(ROOT) {
        println!("read: {:?}", read(Path::new(&root)));
        return;
    }
    let (t, r) = Tmp::repo("hook");
    let other = t.0.join("other");
    std::fs::create_dir(&other).unwrap();
    run(&other, &["init", "-q"]);
    commit(&other);
    // The directory is the work tree when `GIT_DIR` stands alone.
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"] {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "in_a_hook_of_another_repository", "--nocapture"]).env(ROOT, &r);
        for v in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"] {
            c.env_remove(v);
        }
        c.env(var, if var == "GIT_WORK_TREE" { other.clone() } else { other.join(".git") });
        let o = c.output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout);
        assert!(out.contains(&format!("read: {:?}", read(&r))), "{var}: {out}");
    }
}
