//! Census verification and compile-fail test (spec/sema.md, WP-3994 Stage 2 r5).
//!
//! Verifies that:
//! 1. Every `Sema` state field is explicitly classified into one of the four
//!    sub-classes (`StateEntity`, `StateAmbient`, `StateOrder`, `StateDiag`)
//!    with `ambient` as the single `StateAmbient` funnel field.
//! 2. Adding an unclassified field to a struct checked by the census macro
//!    fails to compile (verified by invoking `rustc` directly).
#![forbid(unsafe_code)]

use kiln_sema::{FieldClass, SNAPSHOT_FIELDS};

#[test]
fn sema_snapshot_census_has_four_state_subclasses_and_single_ambient_funnel() {
    let entity: Vec<&str> = SNAPSHOT_FIELDS
        .iter()
        .filter_map(|&(name, c)| (c == FieldClass::StateEntity).then_some(name))
        .collect();
    let ambient: Vec<&str> = SNAPSHOT_FIELDS
        .iter()
        .filter_map(|&(name, c)| (c == FieldClass::StateAmbient).then_some(name))
        .collect();
    let order: Vec<&str> = SNAPSHOT_FIELDS
        .iter()
        .filter_map(|&(name, c)| (c == FieldClass::StateOrder).then_some(name))
        .collect();
    let diag: Vec<&str> = SNAPSHOT_FIELDS
        .iter()
        .filter_map(|&(name, c)| (c == FieldClass::StateDiag).then_some(name))
        .collect();

    assert!(!entity.is_empty(), "Sema must have entity state fields");
    assert_eq!(ambient, vec!["ambient"], "All Sema ambient fields must live behind Sema::ambient");
    assert!(!order.is_empty(), "Sema must have order state fields");
    assert!(!diag.is_empty(), "Sema must have diag state fields");
}

#[test]
fn unclassified_field_fails_to_compile() {
    let tmp = std::env::temp_dir().join(format!(
        "kiln_sema_census_cf_{}_{}.rs",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let out = tmp.with_extension("rlib");
    // Exact same exhaustive destructuring macro pattern used by `sema_fields!`
    // and `pp_fields!`: adding `unclassified_field` to the struct MUST fail
    // compilation with E0027 ("pattern does not mention field `unclassified_field`").
    let code = r#"
macro_rules! check_census {
    ($val:expr, $ty:ident {
        entity: [$($e:ident),* $(,)?],
        ambient: [$($a:ident),* $(,)?],
        order: [$($r:ident),* $(,)?],
        diag: [$($d:ident),* $(,)?],
    }) => {
        let $ty { $($e: _,)* $($a: _,)* $($r: _,)* $($d: _,)* } = $val;
    };
}

pub struct SampleSema {
    pub known_entity: u32,
    pub ambient: u32,
    pub unclassified_field: u32,
}

pub fn enforce(s: &SampleSema) {
    check_census!(s, SampleSema {
        entity: [known_entity],
        ambient: [ambient],
        order: [],
        diag: [],
    });
}
"#;
    std::fs::write(&tmp, code).expect("write compile-fail probe");
    let status = std::process::Command::new("rustc")
        .args(["--crate-type", "lib", "--edition", "2024", "-o"])
        .arg(&out)
        .arg(&tmp)
        .output()
        .expect("invoke rustc for compile-fail census test");
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&out);
    assert!(
        !status.status.success(),
        "an unclassified field MUST fail to compile, but rustc succeeded"
    );
    let stderr = String::from_utf8_lossy(&status.stderr);
    assert!(
        stderr.contains("E0027")
            || stderr.contains("unclassified_field")
            || stderr.contains("pattern requires `..`"),
        "expected missing-field pattern error, got:\n{stderr}"
    );
}
