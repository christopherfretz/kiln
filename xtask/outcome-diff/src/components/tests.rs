use super::{Evidence, check};
use crate::{Map, Names, Unit, ir, side};
use kiln_driver::outcome::{Components, OutcomeMap, RowVerdict, UnitVerdict, compare};

fn mask(position: bool, spelled_text: bool) -> RowVerdict {
    RowVerdict::EqualInCore(Components { position, spelled_text, name_text: false })
}

fn scratch(table: bool) -> Unit {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "kiln-component-{}-{}.cpp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut args = vec!["-std=c++23".to_owned(), "-fkiln-reproducible-time".to_owned()];
    if table {
        args.push("-fkiln-builtin-literals".to_owned());
    }
    Unit { path, args }
}

fn example(
    old: &str,
    new: &str,
    table: bool,
    unit_verdict: UnitVerdict,
    value: Option<RowVerdict>,
) {
    let unit = scratch(table);
    let read = |text| {
        unit.write(text).unwrap();
        let result = unit.parse(false, |fe| side(fe, OutcomeMap::Identity)).unwrap().unwrap();
        let items = ir::items(&unit.ir().unwrap(), &Names::Same);
        (result, items)
    };
    let (left, a) = read(old);
    let (right, b) = read(new);
    let c = compare(&left.outcome, &right.outcome);
    assert_eq!(c.unit, unit_verdict, "{old}");
    let value_row = c.rows.iter().find(|r| {
        r.before.and_then(|d| left.outcome.entity(d)).is_some_and(|e| e.name == "value()")
    });
    assert_eq!(value_row.map(|p| p.verdict), value, "{old}");
    if c.unit == UnitVerdict::EqualInCore {
        let result = check(
            &c,
            &unit,
            old,
            &Map::Identity,
            (&left, &right),
            (&a, &b),
            (std::collections::BTreeSet::new(), old.len() == new.len()),
        )
        .unwrap();
        assert!(result.violations.is_empty(), "{old} {result:?}");
        assert!(ir::difference(&a, &b).is_some(), "{old}");
    }
    std::fs::remove_file(unit.path).unwrap();
}

#[test]
fn pasted_numbers_and_line_numbers_with_and_without_the_table() {
    let paste = "#define JOIN(a,b) a##b\nint value() { return JOIN(1,2); }";
    let line = "int value() { return __LINE__; }";
    for table in [false, true] {
        example(
            paste,
            &paste.replace("1,2", "2,2"),
            table,
            if table { UnitVerdict::Different } else { UnitVerdict::EqualInCore },
            Some(if table { RowVerdict::Different } else { mask(false, true) }),
        );
        example(
            line,
            &format!("\n\n\n{line}"),
            table,
            UnitVerdict::EqualInCore,
            Some(mask(table, !table)),
        );
    }
}

#[test]
fn a_bound_or_a_different_resolution_is_in_the_core() {
    for body in [
        "int value() { char buf[sizeof(S(9))]; return sizeof(buf); }",
        "template<int N> struct T { int f() { return N; } }; int value() { return T<sizeof(S(9))>().f(); }",
        "int g(char(*)[2]); int g(char(*)[3]); int value(){return g((char(*)[sizeof(S(9))])0);}",
        "template<int N> struct A { static int f(){return 1;} }; template<> struct A<2> { static int f(){return 2;} }; int value(){return A<sizeof(S(9))>::f();}",
        "int a(); int b(); int value(){ if constexpr(sizeof(S(9)) == 2) return a(); else return b(); }",
        "template<int N> concept Small = N == 2; template<int N> int g(){return 3;} template<int N> requires Small<N> int g(){return 2;} int value(){return g<sizeof(S(9))>();}",
    ] {
        let old = format!("#define S(x) #x\n{body}");
        example(
            &old,
            &old.replace("S(9)", "S(10)"),
            true,
            UnitVerdict::Different,
            Some(RowVerdict::Different),
        );
    }
    let old = "#define S(x) #x\nstatic_assert(sizeof(S(9)) <= 3);";
    example(old, &old.replace("S(9)", "S(10)"), true, UnitVerdict::Equal, None);
}

#[test]
fn local_symbols_come_from_the_parse() {
    let mut unit = scratch(true);
    unit.args[0] = "-std=c++26".into();
    unit.write(
        r"int g(int x) {
  static int counter = 1;
  struct L { int m() { return 2; } };
  return L().m() + [] {return 1;}() + counter;
}
int value() { return g(2); }",
    )
    .unwrap();
    let got = unit
        .parse(true, |fe| {
            let s = crate::before(fe, &Map::Identity).unwrap();
            let c = compare(&s.outcome, &s.outcome);
            Evidence::read(fe, &c, &s, &Map::Identity).unwrap()
        })
        .unwrap()
        .unwrap();
    std::fs::remove_file(unit.path).unwrap();
    let parent = got.symbols["_Z1gi"];
    for suffix in ["counter", "1mEv", "clEv"] {
        assert!(
            got.symbols.iter().any(|(s, &i)| s.ends_with(suffix) && i == parent),
            "{:?}",
            got.symbols
        );
    }
}

const USE: &str = "define void @k() {\n call void @ctor()\n ret void\n}\n";
const EMPTY: &str = "define void @k() {\n ret void\n}\n";
const CTOR: &str = "define linkonce_odr void @ctor() {\n store ptr @vt, ptr null\n ret void\n}\n";
const VTABLE: &str = "@vt = external constant ptr\n";

#[test]
fn a_constructor_judged_by_two_relays_only_a_reached_one_sided_use() {
    let open = super::Open {
        symbols: ["k".to_owned()].into(),
        left_to_2: ["@ctor".to_owned()].into(),
        ..Default::default()
    };
    for (caller, other, reached) in [
        (USE, EMPTY.to_owned(), true),
        (EMPTY, USE.replace("@ctor", "@other"), false),
        (USE, format!("{EMPTY}{}", CTOR.replace("@vt", "null")), false),
    ] {
        let a = ir::items(&format!("{VTABLE}{CTOR}{caller}"), &Names::Same);
        let b = ir::items(&other, &Names::Same);
        for (old, new) in [(&a, &b), (&b, &a)] {
            let r = super::items(&open, old, new);
            assert_eq!((r.owned, r.reached, r.undecided), (2, usize::from(reached), 0), "{r:?}");
            if reached {
                assert!(r.violations.is_empty(), "{r:?}");
            } else {
                assert!(
                    matches!(&r.violations[..], [(name, why)] if name=="@vt" && why.contains("nothing accounted for")),
                    "{r:?}"
                );
            }
        }
    }
}

mod inputs;
mod properties;
mod worker;
