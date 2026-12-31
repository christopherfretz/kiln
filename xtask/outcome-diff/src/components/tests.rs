use super::{Evidence, Module, Report, check};
use crate::{Map, Names, Unit, ir, side};
use kiln_driver::outcome::{
    Comparison, Components, OutcomeMap, RowKind, RowPair, RowVerdict, UnitVerdict, compare,
};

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
    computed: bool,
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
        let result = check(&c, &unit, old, &Map::Identity, (&left, &right), (&a, &b)).unwrap();
        assert!(result.violations.is_empty(), "{old} {result:?}");
        assert_eq!(!result.computed.is_empty(), computed, "{old}");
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
            false,
        );
        example(
            line,
            &format!("\n\n\n{line}"),
            table,
            UnitVerdict::EqualInCore,
            Some(mask(table, !table)),
            false,
        );
    }
}

#[test]
fn a_difference_in_bytes_and_a_value_computed_from_the_text() {
    for (body, from, to, computed) in [
        ("const char* value() { return S(9); }", "9", "10", false),
        ("int value() { return __builtin_strlen(S(9)); }", "9", "10", true),
        ("int value() { const int k = S(1)[0]; return k; }", "1", "2", true),
        (r#"int value() { return __builtin_strcmp(S(1), "1"); }"#, "1", "2", true),
    ] {
        let old = format!("#define S(x) #x\n{body}");
        example(
            &old,
            &old.replace(&format!("S({from})"), &format!("S({to})")),
            true,
            UnitVerdict::EqualInCore,
            Some(mask(false, true)),
            computed,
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
            false,
        );
    }
    let old = "#define S(x) #x\nstatic_assert(sizeof(S(9)) <= 3);";
    example(old, &old.replace("S(9)", "S(10)"), true, UnitVerdict::Equal, None, false);
}

fn synthetic(old: &str, new: &str, table: bool, verdict: RowVerdict) -> Report {
    let row = |verdict| RowPair {
        key: None,
        kind: RowKind::Function,
        before: None,
        after: None,
        live: true,
        verdict,
    };
    let c = Comparison {
        unit: UnitVerdict::EqualInCore,
        rows: vec![row(verdict), row(RowVerdict::Equal)],
        non_live_unequal: 0,
        init_order: RowVerdict::Equal,
    };
    let mut report = Report::default();
    let module = |items, line| {
        let mut evidence = Evidence::default();
        evidence.lines.insert(line);
        evidence.symbols.insert("@f".to_owned(), 0);
        evidence.symbols.insert("@g".to_owned(), 1);
        Module::new(items, evidence)
    };
    let a = ir::items(old, &Names::Same);
    let b = ir::items(new, &Names::Same);
    report.items(&c, &module(&a, 1), &module(&b, 4), table);
    report
}

#[test]
fn position_covers_a_computed_constant_but_no_instruction_or_attribute() {
    let old = "define i32 @f() {\n  ret i32 1\n}";
    let good = old.replace("i32 1", "i32 4");
    let check = |text: &str| synthetic(old, text, true, mask(true, false)).violations.is_empty();
    assert!(check(&good));
    let plus = old.replace("i32 1", "i32 5");
    assert!(check(&plus));
    assert!(synthetic(old, &plus, true, mask(true, false)).computed.contains("position"));
    assert!(!check(&good.replace("ret i32 4", "unreachable")));
    assert!(!check(&good.replace("@f()", "@f() nounwind")));
    assert!(!check(&good.replace("@f", "@g")));
    assert!(!check(&format!("{good}\n@other = global i32 4")));
}

#[test]
fn every_reader_of_private_data_must_account_for_it() {
    let one = "@.str = private unnamed_addr constant [2 x i8] c\"a\\00\"\ndefine ptr @f() {\n  ret ptr @.str\n}";
    let two = format!("{one}\ndefine ptr @g() {{\n  ret ptr @.str\n}}");
    for table in [false, true] {
        for (old, ok) in [(one, true), (two.as_str(), false)] {
            let new = old.replace("a\\00", "b\\00");
            let r = synthetic(old, &new, table, mask(false, true));
            assert_eq!(r.violations.is_empty(), ok, "{r:?}");
        }
    }
}

#[test]
fn a_non_text_token_cannot_justify_spelled_text_beside_an_unchanged_string() {
    let unit = scratch(true);
    for (old, new) in [
        (
            "#define JOIN(a,b) a##b\nint value(){return JOIN(1,2);}",
            "#define JOIN(a,b) a##b\nint value(){return JOIN(2,2);}",
        ),
        ("int value(){return __LINE__;}", "\nint value(){return __LINE__;}"),
        (
            "int value(){return __COUNTER__;}",
            "static_assert(__COUNTER__ == 0); int value(){return __COUNTER__;}",
        ),
    ] {
        let read = |text: &str| {
            unit.write(&format!("#define S(x) #x\nconst char *other() {{ return S(9); }}\n{text}"))
                .unwrap();
            unit.parse(false, |fe| side(fe, OutcomeMap::Identity)).unwrap().unwrap()
        };
        let left = read(old);
        let right = read(new);
        let mut comparison = compare(&left.outcome, &right.outcome);
        let wrong = comparison
            .rows
            .iter_mut()
            .find(|r| {
                r.before.and_then(|d| left.outcome.entity(d)).is_some_and(|e| e.name == "value()")
            })
            .unwrap();
        assert!(!matches!(wrong.verdict,RowVerdict::EqualInCore(m) if m.spelled_text));
        wrong.verdict = mask(false, true);
        comparison.unit = UnitVerdict::EqualInCore;
        let source = format!("#define S(x) #x\nconst char *other() {{ return S(9); }}\n{old}");
        let r = check(&comparison, &unit, &source, &Map::Identity, (&left, &right), (&[], &[]))
            .unwrap();
        assert!(
            r.violations.iter().any(|(row, why)| row == "value()" && why.contains("class Text")),
            "{r:?}"
        );
    }
    std::fs::remove_file(unit.path).unwrap();
}

#[test]
fn a_changed_hash_only_excuses_the_reference_to_the_proved_item() {
    let old = "define private i32 @f() {\n  ret i32 1\n}\ndefine i32 @g() {\n  %v = call i32 @f()\n  ret i32 %v\n}";
    let new = old.replace("ret i32 1", "ret i32 4");
    let good = synthetic(old, &new, true, mask(true, false));
    assert!(good.violations.is_empty(), "{good:?}");
    let changed = new.replace("ret i32 %v", "ret i32 4");
    let bad = synthetic(old, &changed, true, mask(true, false));
    assert!(bad.violations.iter().any(|(name, _)| name == "@g"));
}

#[test]
fn a_changed_field_line_needs_the_class_and_the_annotation_operand() {
    let unit = scratch(true);
    let old = r#"struct S { int x [[clang::annotate("x")]]; };
int read(S &s) { return s.x; }"#;
    let new = format!("\n\n\n{old}");
    let read = |source: &str| {
        unit.write(source).unwrap();
        (
            unit.parse(false, |fe| side(fe, OutcomeMap::Identity)).unwrap().unwrap(),
            unit.ir().unwrap(),
        )
    };
    let (left, ir) = read(old);
    let (right, edited) = read(&new);
    let comparison = compare(&left.outcome, &right.outcome);
    assert_eq!(comparison.unit, UnitVerdict::EqualInCore);
    assert!(
        comparison.rows.iter().any(|r| r.kind == RowKind::Class && r.verdict == mask(true, false))
    );
    assert!(
        comparison
            .rows
            .iter()
            .any(|r| r.kind == RowKind::Function && r.verdict == RowVerdict::Equal)
    );
    assert!(
        edited
            .lines()
            .any(|l| l.contains("call ptr @llvm.ptr.annotation.") && l.contains("i32 4,"))
    );
    let check_field = |c: &Comparison, text: &str| {
        unit.write(&new).unwrap();
        let report = check(
            c,
            &unit,
            old,
            &Map::Identity,
            (&left, &right),
            (&ir::items(&ir, &Names::Same), &ir::items(text, &Names::Same)),
        )
        .unwrap();
        report.violations.is_empty()
    };
    assert!(check_field(&comparison, &edited));
    assert!(!check_field(&comparison, &edited.replace("i32 4, ptr null", "i32 5, ptr null")));
    let mut no_class = comparison;
    for row in &mut no_class.rows {
        if row.kind == RowKind::Class {
            row.verdict = RowVerdict::Equal;
        }
    }
    assert!(!check_field(&no_class, &edited));
    std::fs::remove_file(unit.path).unwrap();
}

#[test]
fn quoted_bytes_are_neither_positions_nor_references() {
    let old = r#"@f = constant [5 x i8] c"i32 1""#;
    let new = old.replace("i32 1", "i32 4");
    assert!(synthetic(old, &new, true, mask(true, false)).computed.contains("position"));
    let a = "@<.str><0000000000000001>";
    let b = "@<.str><0000000000000002>";
    let c = "@<.str><0000000000000003>";
    let map = [(a.to_owned(), b.to_owned()), (b.to_owned(), c.to_owned())].into();
    let text = format!(r#"ptr {a}, ptr {b}, c"{a}""#);
    assert_eq!(super::mapped_references(&text, &map), format!(r#"ptr {b}, ptr {c}, c"{a}""#));
}

mod guards;
mod worker;
