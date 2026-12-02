//! Driver fixture isolation (WP-3982).
#![forbid(unsafe_code)]

mod scratch;

#[test]
fn scratch_directory_is_fresh_on_collision() {
    let root = scratch::scratch("allocation");
    // The next candidate already contains output from a previous run.
    let stale = root.join(format!("kiln-reused-{}-1", std::process::id()));
    std::fs::create_dir(&stale).unwrap();
    std::fs::write(stale.join("t.ll"), b"old output").unwrap();

    let first = scratch::scratch_in(&root, "reused");
    assert_ne!(first, stale);
    std::fs::write(first.join("t.ll"), b"first output").unwrap();
    let second = scratch::scratch_in(&root, "reused");
    assert_ne!(first, second);
    assert!(second.read_dir().unwrap().next().is_none());
    assert_eq!(std::fs::read(stale.join("t.ll")).unwrap(), b"old output");
    assert_eq!(std::fs::read(first.join("t.ll")).unwrap(), b"first output");
    std::fs::remove_dir_all(root).unwrap();
}
