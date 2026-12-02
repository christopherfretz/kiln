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
    assert_ne!(first.as_path(), stale.as_path());
    std::fs::write(first.join("t.ll"), b"first output").unwrap();
    let second = scratch::scratch_in(&root, "reused");
    assert_ne!(first.as_path(), second.as_path());
    assert!(second.read_dir().unwrap().next().is_none());
    assert_eq!(std::fs::read(stale.join("t.ll")).unwrap(), b"old output");
    assert_eq!(std::fs::read(first.join("t.ll")).unwrap(), b"first output");

    let succeeded = first.to_path_buf();
    drop(first);
    assert!(!succeeded.exists());
    assert!(stale.is_dir());
    assert!(second.is_dir());

    let failed = second.to_path_buf();
    std::fs::write(second.join("t.ll"), b"partial output").unwrap();
    let result = std::panic::catch_unwind(move || {
        let _dir = second;
        panic!("simulated test failure");
    });
    assert!(result.is_err());
    assert_eq!(std::fs::read(failed.join("t.ll")).unwrap(), b"partial output");
}
