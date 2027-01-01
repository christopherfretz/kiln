//! Vary one input of the check at a time, keeping the parsed row keys.
use super::{
    Evidence, Map, Names, OutcomeMap, RowVerdict, check, compare, ir, mask, scratch, side,
};
use crate::components::Report;
use crate::{Comparison, RowKind, Side};

fn run(
    source: &str,
    old: &str,
    new: &str,
    change: impl FnOnce(&mut Comparison, &mut Side, &mut Side),
) -> Report {
    let unit = scratch(true);
    unit.write(source).unwrap();
    let read = || unit.parse(false, |fe| side(fe, OutcomeMap::Identity)).unwrap().unwrap();
    let (mut left, mut right) = (read(), read());
    let mut c = compare(&left.outcome, &right.outcome);
    change(&mut c, &mut left, &mut right);
    let result = check(
        &c,
        &unit,
        source,
        &Map::Identity,
        (&left, &right),
        (&ir::items(old, &Names::Same), &ir::items(new, &Names::Same)),
        (std::collections::BTreeSet::new(), false),
    )
    .unwrap();
    std::fs::remove_file(unit.path).unwrap();
    result
}

#[test]
fn only_a_changed_order_owns_an_unrelated_dispatcher() {
    let old = "define internal void @_GLOBAL__sub_I_file() {\n ret void\n}";
    let new = old.replace("ret void", "call void @extra()\n ret void");
    for changed in [false, true] {
        let r = run("int x;", old, &new, |c, _, _| {
            assert_eq!(c.init_order, RowVerdict::Equal);
            if changed {
                c.init_order = RowVerdict::Different;
            }
        });
        assert_eq!(r.violations.is_empty(), changed, "{r:?}");
        assert_eq!(r.owned, if changed { 2 } else { 0 });
    }
}

#[test]
fn only_changed_unit_items_own_module_assembly() {
    for changed in [false, true] {
        let r = run("int x;", "module asm \"a\"", "module asm \"b\"", |_, left, right| {
            if changed {
                let unit = scratch(true);
                unit.write("asm(\"nop\"); int x;").unwrap();
                right.outcome.unit = unit
                    .parse(false, |fe| side(fe, OutcomeMap::Identity).outcome.unit)
                    .unwrap()
                    .unwrap();
                std::fs::remove_file(unit.path).unwrap();
            }
            assert_eq!(left.outcome.unit != right.outcome.unit, changed);
        });
        assert_eq!(r.violations.is_empty(), changed, "{r:?}");
        assert_eq!(r.owned, if changed { 2 } else { 0 });
    }
}

#[test]
fn an_open_live_class_on_either_side_makes_other_items_undecided() {
    for (live, equal, before, after) in [
        (true, true, true, true),
        (false, false, true, true),
        (true, false, false, false),
        (true, false, true, false),
        (true, false, false, true),
    ] {
        let r = run(
            "struct A { int x; }; A a;",
            "@g = global i32 1",
            "@g = global i32 2",
            |c, left, right| {
                let row = c.rows.iter_mut().find(|r| r.kind == RowKind::Class && r.live).unwrap();
                row.live = live;
                row.verdict = if equal { RowVerdict::Equal } else { mask(false, false) };
                left.facts.get_mut(&row.before.unwrap()).unwrap().anywhere = before;
                right.facts.get_mut(&row.after.unwrap()).unwrap().anywhere = after;
            },
        );
        let undecided = live && !equal && (before || after);
        assert_eq!(r.undecided, if undecided { 2 } else { 0 }, "{r:?}");
        assert_eq!(r.violations.is_empty(), undecided, "{r:?}");
    }
}

#[test]
fn unchanged_text_is_checked_only_for_live_rows_with_both_tables() {
    let source = "#define S(x) #x\nconst char *f(){ return S(9); }";
    for (live, before, after) in
        [(true, true, true), (false, true, true), (true, false, true), (true, true, false)]
    {
        let r = run(source, "", "", |c, left, right| {
            let row = c.rows.iter_mut().find(|r| r.live && r.kind == RowKind::Function).unwrap();
            row.verdict = mask(false, true);
            row.live = live;
            left.table = before;
            right.table = after;
        });
        assert_eq!(r.violations.len(), usize::from(live && before && after), "{r:?}");
        assert!(r.violations.iter().all(|(_, why)| why.starts_with("spelled_text")));
    }
}

#[test]
fn local_members_follow_the_renamed_function_but_not_a_class_row() {
    let unit = scratch(true);
    unit.write("namespace abc { int f(){ struct L { int m(){return 1;} }; return L().m(); } }")
        .unwrap();
    let map = Map::Rename { from: vec!["abc".into()], to: vec!["xyz".into()] };
    unit.parse(true, |fe| {
        let s = crate::before(fe, &map).unwrap();
        let mut c = compare(&s.outcome, &s.outcome);
        let read = |c: &Comparison| Evidence::read(fe, c, &s, &map).unwrap().symbols;
        let symbols = read(&c);
        let parent = symbols["_ZN3xyz1fEv"];
        let (member, &owner) = symbols.iter().find(|(s, _)| s.ends_with("1mEv")).unwrap();
        assert!(member.contains("3xyz"), "{symbols:?}");
        assert_eq!(parent, owner);
        c.rows[parent].kind = RowKind::Class;
        assert!(!read(&c).contains_key(member));
    })
    .unwrap()
    .unwrap();
    std::fs::remove_file(unit.path).unwrap();
}

#[test]
fn place_tokens_in_a_string_do_not_count_as_spelled_text() {
    let unit = scratch(true);
    unit.write("#define S(x) #x\nconst char *f(){ return __FILE__ S(9); }").unwrap();
    let texts = unit
        .parse(true, |fe| {
            let s = side(fe, OutcomeMap::Identity);
            let c = compare(&s.outcome, &s.outcome);
            Evidence::read(fe, &c, &s, &Map::Identity).unwrap().texts
        })
        .unwrap()
        .unwrap();
    std::fs::remove_file(unit.path).unwrap();
    assert_eq!(texts, ["\"9\""]);
}
