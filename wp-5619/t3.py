P='xtask/src/test/tests.rs'
s=open(P).read()
a='''/// The GCC oracle (`spec/harness.md` "GCC oracle") against the fake kiln
'''
assert s.count(a)==1
s=s.replace(a,'''/// Every kiln++ of a run has the held-variable check on
/// (`spec/harness.md` "The held-variable check"), the PCH producer of
/// `--pch-diff` and an `--external` case included.
#[cfg(unix)]
#[test]
fn every_kiln_compile_checks_held_variables() {
    use std::os::unix::fs::PermissionsExt;

    // Set by the caller: every compile inherits the caller's value.
    if std::env::var_os("KILN_VERIFY_HELD_VARS").is_some() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("xtask-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (kiln, log) = (dir.join("kiln++"), dir.join("log"));
    let script = format!(
        "#!/bin/sh\\nif [ \\"$1\\" = --version ]; then echo 'kiln version test'; exit 0; fi\\n\\
         echo \\"${{KILN_VERIFY_HELD_VARS-unset}} $*\\" >> '{}'\\n",
        log.display()
    );
    std::fs::write(&kiln, script).unwrap();
    std::fs::set_permissions(&kiln, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.join("t.h"), "int x;\\n").unwrap();
    std::fs::write(dir.join("t.cpp"), "//@ verify\\n#include \\"t.h\\"\\nint y;\\n").unwrap();
    let runs = |pch_diff| {
        let opts = Options {
            compiler: Some(kiln.clone()),
            no_oracle: true,
            no_gcc: true,
            jobs: Some(1),
            pch_diff,
            paths: vec![dir.join("t.cpp")],
            ..Options::default()
        };
        execute(&opts).unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_file(&log).unwrap();
        text.lines().filter(|l| l.contains("-std=")).map(str::to_owned).collect::<Vec<_>>()
    };
    let plain = runs(None);
    let pch = runs(Some(crate::util::pch_diff::PchDiff::Snapshot));
    external::run(&dir, &kiln, CompilerKind::Kiln, 1, process::MemLimit::from_mib(1024), None)
        .unwrap();
    let outside = std::fs::read_to_string(&log).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!plain.is_empty());
    assert!(pch.iter().any(|l| l.contains("c++-header")), "{pch:?}");
    let all = plain.iter().map(String::as_str).chain(pch.iter().map(String::as_str));
    for l in all.chain(outside.lines()) {
        assert!(l.starts_with("1 "), "{l}");
    }
}

/// A `KILN_VERIFY_HELD_VARS` of the caller's environment (`0` switches the
/// check off) is left to be inherited.
#[test]
fn a_set_held_variable_check_is_inherited() {
    let var = |set| {
        let mut c = std::process::Command::new("kiln++");
        runner::kiln_env_with(&mut c, Path::new("llvm"), set);
        let v = c.get_envs().find(|(k, _)| *k == "KILN_VERIFY_HELD_VARS").map(|(_, v)| v.map(ToOwned::to_owned));
        v
    };
    assert_eq!(var(false), Some(Some("1".into())));
    assert_eq!(var(true), None);
}

'''+a)
open(P,'w').write(s)
R='xtask/src/test/runner.rs'
s=open(R).read()
s=s.replace("fn kiln_env_with(c:","pub(super) fn kiln_env_with(c:")
open(R,'w').write(s)
