//! Vary the owners independently of the IR and of the digest.
use super::super::{Open, items, verdict_errors};
use super::{CTOR, EMPTY, USE, VTABLE, mask};
use crate::{Names, ir};
use std::collections::BTreeSet;

const F: &str =
    "define i32 @f() {\n call void @g()\n ret i32 1\n}\ndefine void @g() {\n ret void\n}";
const CLOSURES: &str = "define internal i32 @$_0() {\n ret i32 1\n}
define internal i32 @$_1() {\n ret i32 2\n}
define i32 @f() {\n %x = call i32 @$_0()\n ret i32 %x\n}";
const FIRST: &str =
    "define internal void @__cxx_global_var_init() {\n store i32 1, ptr @a\n ret void\n}\n";
const SECOND: &str =
    "define internal void @__cxx_global_var_init.1() {\n store i32 2, ptr @b\n ret void\n}\n";
const A: &str = " call void @__cxx_global_var_init()\n";
const B: &str = " call void @__cxx_global_var_init.1()\n";

fn startup(helpers: &str, calls: &str) -> String {
    format!("{FIRST}{helpers}define internal void @_GLOBAL__sub_I_file() {{\n{calls} ret void\n}}")
}

struct Fixture {
    old: String,
    new: String,
    rows: &'static [&'static str],
    // Names that must fail with no open owner, once per differing side.
    failures: &'static [&'static str],
    // Owned, reached, undecided and violations with just the first row open.
    counts: [usize; 4],
}

fn fixtures() -> [Fixture; 10] {
    const DISPATCH: &str = "@_GLOBAL__sub_I_file";
    const HELPER: &str = "@__cxx_global_var_init";
    let init = startup(SECOND, &format!("{A}{B}"));
    let string = r#"@.str = private constant [2 x i8] c"a\00""#;
    let change = |s: &str| s.replace("i32 1", "i32 4");
    [
        Fixture {
            old: F.into(),
            new: change(F),
            rows: &["f", "g"],
            failures: &["@f", "@f"],
            counts: [2, 0, 0, 0],
        },
        Fixture {
            old: "@x = global i32 1".into(),
            new: "@x = global i32 4".into(),
            rows: &["x"],
            failures: &["@x", "@x"],
            counts: [2, 0, 0, 0],
        },
        Fixture {
            old: CLOSURES.into(),
            new: change(CLOSURES),
            rows: &["$_0", "$_1", "f"],
            failures: &["@$_0", "@$_0", "@f", "@f"],
            counts: [2, 2, 0, 0],
        },
        // A changed helper already explains its dispatcher's changed hash.
        Fixture {
            old: init.clone(),
            new: change(&init),
            rows: &["a", "b"],
            failures: &[HELPER, HELPER],
            counts: [0, 4, 0, 0],
        },
        Fixture {
            old: init.clone(),
            new: startup(SECOND, &format!("{B}{A}")),
            rows: &["a", "b"],
            failures: &[DISPATCH, DISPATCH],
            counts: [0, 0, 0, 2],
        },
        Fixture {
            old: startup("", A),
            new: init,
            rows: &["b", "a"],
            failures: &[DISPATCH, DISPATCH, "@__cxx_global_var_init.1"],
            counts: [0, 1, 0, 2],
        },
        Fixture {
            old: EMPTY.into(),
            new: format!("$ctor = comdat any\n%T = type {{ i32 }}\n{VTABLE}{CTOR}{USE}"),
            rows: &["k", "ctor"],
            failures: &["@k", "@k", "@ctor", "@vt"],
            counts: [2, 2, 0, 0],
        },
        Fixture {
            old: String::new(),
            new: "@x = global i32 1".into(),
            rows: &["x"],
            failures: &["@x"],
            counts: [0, 0, 0, 1],
        },
        Fixture {
            old: "module asm \"a\"\n%T = type { i32 }".into(),
            new: "module asm \"b\"\n%T = type { i64 }".into(),
            rows: &[],
            failures: &["module", "module", "%T", "%T"],
            counts: [0, 0, 0, 4],
        },
        Fixture {
            old: string.into(),
            new: string.replace("a\\00", "b\\00"),
            rows: &[],
            failures: &[],
            counts: [0, 0, 0, 0],
        },
    ]
}

fn owners(rows: &[&str], bits: usize) -> Open {
    let mut open = Open {
        anywhere: bits & 1 != 0,
        start: bits & 2 != 0,
        unit: bits & 4 != 0,
        ..Open::default()
    };
    for (index, &s) in rows.iter().enumerate() {
        if bits & (8 << index) != 0 {
            open.symbols.insert(s.to_owned());
        } else {
            for side in &mut open.closed {
                side.insert(s.to_owned());
            }
        }
    }
    open
}

#[test]
fn opening_more_owners_never_adds_a_violation() {
    for case in fixtures() {
        let a = ir::items(&case.old, &Names::Same);
        let b = ir::items(&case.new, &Names::Same);
        let violations: Vec<BTreeSet<_>> = (0..8 << case.rows.len())
            .map(|bits| {
                let r = items(&owners(case.rows, bits), &a, &b);
                r.violations.into_iter().collect()
            })
            .collect();
        for (s, small) in violations.iter().enumerate() {
            for (t, large) in violations.iter().enumerate().filter(|(t, _)| t & s == s) {
                assert!(large.is_subset(small), "{} {s} -> {t}", case.new);
            }
        }
    }
}

#[test]
fn no_owner_and_one_owner() {
    for case in fixtures() {
        let a = ir::items(&case.old, &Names::Same);
        let b = ir::items(&case.new, &Names::Same);
        let none = items(&owners(case.rows, 0), &a, &b);
        let mut names: Vec<_> = none.violations.iter().map(|(name, _)| name.as_str()).collect();
        names.sort_unstable();
        let mut expected = case.failures.to_vec();
        expected.sort_unstable();
        assert_eq!(names, expected, "{}", case.new);
        let one = items(&owners(case.rows, 8), &a, &b);
        assert_eq!(
            [one.owned, one.reached, one.undecided, one.violations.len()],
            case.counts,
            "{} {one:?}",
            case.new
        );
    }
}

#[test]
fn only_the_owner_excuses_a_change_with_no_numbered_reference() {
    for case in fixtures() {
        let a = ir::items(&case.old, &Names::Same);
        let b = ir::items(&case.new, &Names::Same);
        for i in &a {
            let Some(s) = i.name.strip_prefix('@') else { continue };
            if !case.rows.contains(&s)
                || !b.iter().any(|j| j.name == i.name && j.compared != i.compared)
                || a.iter()
                    .any(|j| j.unnamed && j.name != i.name && i.symbols.contains(&j.name[1..]))
            {
                continue;
            }
            for bits in (0..8 << case.rows.len()).step_by(2) {
                let open = owners(case.rows, bits);
                let r = items(&open, &a, &b);
                assert_eq!(
                    r.violations.iter().any(|(name, _)| name == &i.name),
                    !open.symbols.contains(s),
                    "{open:?} {i:?}"
                );
            }
        }
    }
}

#[test]
fn start_unit_and_anywhere_are_distinct() {
    for (index, bits, counts) in [
        (1, 1, [0, 0, 2, 0]),
        (4, 2, [2, 0, 0, 0]),
        (8, 4, [2, 0, 0, 2]),
        (8, 1, [0, 0, 2, 2]),
        (8, 5, [2, 0, 2, 0]),
    ] {
        let case = &fixtures()[index];
        let r = items(
            &owners(case.rows, bits),
            &ir::items(&case.old, &Names::Same),
            &ir::items(&case.new, &Names::Same),
        );
        assert_eq!([r.owned, r.reached, r.undecided, r.violations.len()], counts, "{r:?}");
    }
}

#[test]
fn text_and_position_have_independent_witnesses() {
    for bits in 0_u8..64 {
        let [position, spelled, left, right, equal, fixed] =
            [1, 2, 4, 8, 16, 32].map(|v| bits & v != 0);
        let got = verdict_errors(mask(position, spelled), (left, right, equal), fixed);
        assert_eq!(
            got.map(|v| v.is_some()),
            [spelled && left && right && equal, position && fixed]
        );
    }
}

#[test]
fn a_use_does_not_excuse_a_one_sided_strong_definition() {
    let open = owners(&["k"], 8);
    for definition in [
        "define void @ctor() {\n ret void\n}",
        "@ctor = dso_local global i32 1",
        "@ctor = weak global i32 1",
        "@ctor = weak_odr global i32 1",
    ] {
        let caller = if definition.starts_with("define ") {
            USE.to_owned()
        } else {
            USE.replace("call void @ctor()", "%v = load i32, ptr @ctor")
        };
        let present = ir::items(&format!("{caller}{definition}"), &Names::Same);
        let absent = ir::items(EMPTY, &Names::Same);
        for (left, right) in [(&present, &absent), (&absent, &present)] {
            let r = items(&open, left, right);
            assert_eq!(r.violations, [("@ctor".into(), "on one side only".into())], "{definition}");
        }
    }
}

// The unchanged initializer of b trades names with the changed one of a.
// Each dispatcher calls only b's initializer on its own side.
#[test]
fn a_dispatcher_needs_a_changed_initializer_on_its_own_side() {
    let helper = |suffix: &str, value: i32, target: &str| {
        format!(
            "define internal void @__cxx_global_var_init{suffix}() {{\n store i32 {value}, ptr @{target}\n ret void\n}}\n"
        )
    };
    let dispatcher =
        |calls: &str| format!("define internal void @_GLOBAL__sub_I_f() {{\n{calls} ret void\n}}");
    let old = format!("{FIRST}{SECOND}{}", dispatcher(B));
    let new = helper("", 2, "b")
        + &helper(".1", 3, "a")
        + &dispatcher(&format!("{A} call void @extra()\n"));
    let open = owners(&["a"], 8);
    let report = items(&open, &ir::items(&old, &Names::Same), &ir::items(&new, &Names::Same));
    assert_eq!(report.violations.len(), 2, "{report:?}");
}

#[test]
fn startup_names_and_numbered_initializers() {
    use super::super::{dispatcher, initializer};
    for name in [
        "@_GLOBAL__sub_I_main.cpp",
        "@_GLOBAL__I_000200",
        "@__tls_init",
        "@llvm.global_ctors",
        "@llvm.global_dtors",
    ] {
        assert!(dispatcher(name), "{name}");
        assert!(!initializer(name), "{name}");
    }
    for name in ["@__cxx_global_var_init", "@__cxx_global_var_init.17"] {
        assert!(initializer(name), "{name}");
        assert!(!dispatcher(name), "{name}");
    }
    for name in ["@__cxx_global_var_init.x", "@__tls_init_extra", "@llvm.global_ctors.1"] {
        assert!(!initializer(name) && !dispatcher(name), "{name}");
    }
}

#[test]
fn declarations_and_linkages_held_for_use() {
    for text in [
        "declare void @f()",
        "@f = external global i32",
        "@f = extern_weak global i32",
        "@f = linkonce global i32 1",
        "@f = linkonce_odr global i32 1",
        "define available_externally void @f() {\n ret void\n}",
        "define internal void @f() {\n ret void\n}",
        "@f = private global i32 1",
    ] {
        let parsed = ir::items(text, &Names::Same);
        assert_eq!(parsed.len(), 1, "{text}");
        assert!(super::super::held_for_use(&parsed[0]), "{text}");
    }
}
