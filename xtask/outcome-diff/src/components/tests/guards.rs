use super::super::{changes, hash_name, kind};
use super::{
    Comparison, Evidence, Map, Module, Names, OutcomeMap, RowVerdict, compare, ir, mask, scratch,
    side, synthetic,
};

fn comparison() -> Comparison {
    let unit = scratch(true);
    unit.write("int f() {return __LINE__;} int g() {return 0;}").unwrap();
    let left = unit.parse(false, |fe| side(fe, OutcomeMap::Identity)).unwrap().unwrap();
    unit.write("\nint f() {return __LINE__;} int g() {return 0;}").unwrap();
    let right = unit.parse(false, |fe| side(fe, OutcomeMap::Identity)).unwrap().unwrap();
    std::fs::remove_file(unit.path).unwrap();
    compare(&left.outcome, &right.outcome)
}

#[test]
fn changing_the_owner_is_never_a_reference_or_text_edit() {
    let mut c = comparison();
    for r in &mut c.rows {
        r.verdict = mask(false, true);
    }
    let a = ir::items("@f = constant i32 1", &Names::Same);
    let b = ir::items("@f = constant i32 2", &Names::Same);
    let module = |items, i| {
        let mut e = Evidence::default();
        e.symbols.insert("@f".into(), i);
        Module::new(items, e)
    };
    let left = module(&a, 0);
    let right = module(&b, 1);
    let parts = (left.parts()[0], right.parts()[0]);
    for text in [&a[0].compared, &b[0].compared] {
        assert!(kind(&c, (&left, &right), parts, text, true).is_none());
    }
}

#[test]
fn every_path_to_a_named_reader_needs_an_owner() {
    let items = ir::items(
        "@.x = private unnamed_addr constant i32 1\n@known = global ptr @.x\n@other = global ptr @.x",
        &Names::Same,
    );
    let mut sites = Evidence::default();
    sites.symbols.insert("@known".into(), 0);
    let m = Module::new(&items, sites);
    let constant = items.iter().find(|i| i.name == "@.x").unwrap();
    assert!(constant.unnamed);
    assert!(m.owners(constant).is_none());
}

#[test]
fn duplicates_are_consumed_once() {
    let a = ir::items("@.str = private unnamed_addr constant [2 x i8] c\"x\\00\"", &Names::Same);
    let b = [a[0].clone(), a[0].clone()];
    assert_eq!(
        Module::new(&b, Evidence::default()).excess(&Module::new(&a, Evidence::default())).len(),
        1
    );
}

#[test]
fn position_requires_all_readers_to_name_it() {
    let old = "define i32 @f() {\n  ret i32 1\n}";
    let r = synthetic(old, &old.replace("i32 1", "i32 4"), true, mask(false, true));
    assert!(r.computed.contains("spelled_text"));
    let shared =
        "@.x = private unnamed_addr constant i32 1\n@f = global ptr @.x\n@g = global ptr @.x";
    let r = synthetic(shared, &shared.replace("i32 1", "i32 4"), true, mask(true, false));
    assert!(!r.violations.is_empty());
}

#[test]
fn the_annotation_slot_requires_the_annotated_rows_position() {
    let old = "@llvm.global.annotations = appending global [1 x { ptr, ptr, ptr, i32, ptr }] [{ ptr, ptr, ptr, i32, ptr } { ptr @f, ptr @.str, ptr @.file, i32 1, ptr null }]";
    let edited = old.replace("i32 1", "i32 4");
    for (verdict, ok) in
        [(mask(true, false), true), (mask(false, true), false), (RowVerdict::Equal, false)]
    {
        let r = synthetic(old, &edited, true, verdict);
        assert_eq!(r.violations.is_empty(), ok, "{r:?}");
    }
}

#[test]
fn a_line_and_annotation_shared_by_two_fields_identify_neither() {
    let items =
        ir::items("@.str = private unnamed_addr constant [2 x i8] c\"x\\00\"", &Names::Same);
    let mut module = Module::new(&items, Evidence::default());
    let prefix = format!(
        "call ptr @llvm.ptr.annotation.p0.p0(ptr %1, ptr {}, ptr @.file, i32 ",
        hash_name(&items[0])
    );
    for field in ["first", "second"] {
        module.sites.fields.entry((11, "x".into())).or_default().insert((0, field.into()));
        assert_eq!(module.field(&prefix, 11).is_some(), field == "first");
    }
}

#[test]
fn direct_bytes_must_match_the_changed_token_or_name() {
    let mut a = Evidence::default();
    let mut b = Evidence::default();
    a.texts.push(r#""a\n9!""#.into());
    b.texts.push(r#""a\n10!""#.into());
    a.rename = Some(("abc".into(), "axc".into()));
    assert!(changes::direct(&a, &b, r"head\0A9!\00", r"head\0A10!\00", true, false));
    assert!(!changes::direct(&a, &b, "few", "many", true, true));
    assert!(changes::direct(&a, &b, "abc::f", "axc::f", false, true));
    assert!(!changes::direct(&a, &b, "abc::f", "axc::f", true, false));
}

#[test]
fn local_symbols_annotations_and_contract_sites_come_from_the_parse() {
    let mut unit = scratch(true);
    unit.args[0] = "-std=c++26".into();
    unit.write(
        r#"int g(int x) {
  contract_assert(x > 0);
  static int counter = 1;
  struct L { int m() { return 2; } };
  return L().m() + [] {return 1;}() + counter;
}
[[clang::annotate("abc")]] int value() { return g(2); }"#,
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
    assert!(got.lines.contains(&7), "{:?}", got.lines);
    assert!(
        got.lines.contains(&2) && got.columns.contains(&3),
        "{:?} {:?}",
        got.lines,
        got.columns
    );
    let parent = got.symbols["@_Z1gi"];
    for suffix in ["counter", "1mEv", "clEv"] {
        assert!(
            got.symbols.iter().any(|(s, &i)| s.ends_with(suffix) && i == parent),
            "{:?}",
            got.symbols
        );
    }
}

#[test]
fn initializer_ownership_needs_one_target_and_only_checked_references() {
    let old = "define internal void @__cxx_global_var_init() {\n  store i32 1, ptr @f\n  ret void\n}\ndefine internal void @_GLOBAL__sub_I_file() {\n  call void @__cxx_global_var_init()\n  ret void\n}";
    let shifted = old.replace("i32 1", "i32 4");
    let check = |before: &str, after: &str| {
        synthetic(before, after, true, mask(true, false)).violations.is_empty()
    };
    assert!(check(old, &shifted));
    assert!(!check(old, &shifted.replace("  call void", "  call void @other()\n  call void")));
    for dest in ["@other", "@f\n  store i32 0, ptr @g"] {
        assert!(!check(&old.replace("@f", dest), &shifted.replace("@f", dest)));
    }
}
