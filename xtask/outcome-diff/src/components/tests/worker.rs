//! Keep the digest verdicts real and change only the IR passed to pair.
use super::{Map, scratch};
use crate::{Edit, Generator};

const SOURCE: &str = "#define S(x) #x
const char *value(){ return S(9); }
int other(){ return 71; }
int x = 37;
auto p = &value;";

fn run(
    source: &str,
    text: String,
    map: Map,
    generator: Generator,
    inject: impl FnOnce(&mut String),
) -> Vec<String> {
    let unit = scratch(true);
    unit.write(source).unwrap();
    let before = unit.parse(false, |fe| crate::before(fe, &map)).unwrap().unwrap().unwrap();
    let mut ir = unit.ir().unwrap();
    inject(&mut ir);
    let edit = Edit { text, map, label: "change".to_owned() };
    let mut lines = Vec::new();
    crate::pair(&unit, generator, &edit, &edit.label, &before, (source, &ir), |batch| {
        lines.extend(batch.iter().map(|l| l.join("\t")));
        Ok(())
    })
    .unwrap();
    std::fs::remove_file(unit.path).unwrap();
    assert!(lines.iter().any(|l| l.starts_with("pair\tchange\tequal-in-core\t\t")), "{lines:?}");
    lines
}

fn literal(inject: impl FnOnce(&mut String)) -> Vec<String> {
    run(SOURCE, SOURCE.replace("S(9)", "S(10)"), Map::Identity, Generator::Literal, inject)
}

fn findings(lines: &[String]) -> Vec<&str> {
    lines.iter().map(String::as_str).filter(|l| l.starts_with("violation\t")).collect()
}

#[test]
fn one_accounted_line_per_pair() {
    let lines = literal(|_| {});
    assert!(findings(&lines).is_empty(), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.starts_with("pair\tchange\tequal-in-core\t\tdiffers\t")),
        "{lines:?}"
    );
    let counts: Vec<_> = lines.iter().filter(|l| l.starts_with("accounted\t")).collect();
    assert_eq!(counts, ["accounted\tchange\t2\t0\t0"]);
}

fn only(lines: &[String], prefix: &str) {
    assert!(matches!(&findings(lines)[..], [line] if line.starts_with(prefix)), "{lines:?}");
}

#[test]
fn a_strong_definition_on_either_side_is_reported() {
    only(&literal(|ir| ir.push_str("\n@unrelated = global i32 1\n")), "violation\t7\t@unrelated\t");
    only(
        &literal(|ir| {
            *ir = ir.lines().filter(|l| !l.starts_with("@x = ")).collect::<Vec<_>>().join("\n");
        }),
        "violation\t7\t@x\t",
    );
}

#[test]
fn an_equal_variable_is_held_even_if_it_names_the_open_function() {
    only(&literal(|ir| *ir = ir.replace("i32 37", "i32 38")), "violation\t7\t@x\t");
    only(
        &literal(|ir| *ir = ir.replace("ptr @_Z5valuev", "ptr @_Z5valuev, section \"s\"")),
        "violation\t7\t@p\t",
    );
}

#[test]
fn an_equal_function_is_reported_only_by_two() {
    only(&literal(|ir| *ir = ir.replace("ret i32 71", "ret i32 72")), "violation\t2\t@_Z5otherv\t");
}

#[test]
fn pair_feeds_the_position_rule() {
    let src = "int value() {  return __LINE__; }";
    let moved = "int value() {\n return __LINE__; }"; // same length
    let longer = "\n\nint value() {  return __LINE__; }";
    for (text, generator, n) in [
        (moved, Generator::Literal, 1),
        (moved, Generator::Rename, 1),
        (longer, Generator::Literal, 0),
        (longer, Generator::Shift, 0),
    ] {
        let lines = run(src, text.to_owned(), Map::Identity, generator, |_| {});
        assert_eq!(findings(&lines).len(), n, "{lines:?}");
    }
}

#[test]
fn fixed_width_edits_leave_positions_alone() {
    let source = "namespace abc {const char *f(){return __PRETTY_FUNCTION__;} }";
    let map = Map::Rename { from: vec!["abc".into()], to: vec!["qqq".into()] };
    for lines in [
        run(source, source.replace("abc", "qqq"), map, Generator::Rename, |_| {}),
        run(SOURCE, SOURCE.replace("S(9)", "S(8)"), Map::Identity, Generator::Literal, |_| {}),
    ] {
        assert!(findings(&lines).is_empty(), "{lines:?}");
    }
}

// Only x's initializer changes. The ordinary dispatcher calls y's and z's.
fn startup_change(inject: impl FnOnce(&mut String), item: &str) {
    let source = r#"#define S(x) #x
struct A { A(const char*); };
void extra() {}
__attribute__((init_priority(200))) A x(S(9));
A y("a");
A z("b");"#;
    let lines =
        run(source, source.replace("S(9)", "S(10)"), Map::Identity, Generator::Literal, inject);
    only(&lines, &format!("violation\t7\t{item}"));
}

#[test]
fn swapping_unrelated_startup_calls_is_reported() {
    startup_change(
        |ir| {
            let a = "call void @__cxx_global_var_init.1()";
            let b = "call void @__cxx_global_var_init.3()";
            *ir = ir.replace(&format!("{a}\n  {b}"), &format!("{b}\n  {a}"));
        },
        "@_GLOBAL__sub_I_",
    );
}

#[test]
fn an_extra_call_in_an_unrelated_dispatcher_is_reported() {
    startup_change(
        |ir| {
            let call = "call void @__cxx_global_var_init.1()";
            *ir = ir.replace(call, &format!("{call}\n  call void @_Z5extrav()"));
        },
        "@_GLOBAL__sub_I_",
    );
}

#[test]
fn changing_an_unrelated_constructor_priority_is_reported() {
    startup_change(|ir| *ir = ir.replace("i32 65535,", "i32 101,"), "@llvm.global_ctors");
}

#[test]
fn adding_an_unrelated_destructor_list_is_reported() {
    const LIST: &str = "\n@llvm.global_dtors = appending global [1 x { i32, ptr, ptr }] \
        [{ i32, ptr, ptr } { i32 65535, ptr @_Z5extrav, ptr null }]\n";
    startup_change(|ir| ir.push_str(LIST), "@llvm.global_dtors");
}

#[test]
fn only_renames_and_same_length_literal_edits_are_fixed() {
    use crate::fixed;
    assert!(fixed(Generator::Rename, "abc", "def"));
    assert!(fixed(Generator::Literal, "9", "8"));
    assert!(!fixed(Generator::Literal, "9", "10"));
    for generator in [Generator::Shift, Generator::Swap, Generator::Wrap] {
        assert!(!fixed(generator, "a", "b"));
    }
}
