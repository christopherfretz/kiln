//! Exercise the worker's actual comparison and line protocol.
use super::{Map, scratch};
use crate::{Edit, Generator};

fn run(
    source: &str,
    text: String,
    map: Map,
    generator: Generator,
    inject: bool,
    expected: Option<&str>,
) {
    let unit = scratch(true);
    unit.write(source).unwrap();
    let before = unit.parse(false, |fe| crate::before(fe, &map)).unwrap().unwrap().unwrap();
    let mut ir = unit.ir().unwrap();
    if inject {
        ir.push_str("\n@unrelated = global i32 1\n");
    }
    let edit = Edit { text, map, label: "change".to_owned() };
    let mut lines = Vec::new();
    crate::pair(&unit, generator, &edit, &edit.label, &before, (source, &ir), |batch| {
        lines.extend(batch.iter().map(|l| l.join("\t")));
        Ok(())
    })
    .unwrap();
    std::fs::remove_file(unit.path).unwrap();
    assert!(
        lines.iter().any(|l| l.starts_with("pair\tchange\tequal-in-core\t\tdiffers\t")),
        "{source} {lines:?}"
    );
    let violations: Vec<_> = lines.iter().filter(|l| l.starts_with("violation\t")).collect();
    if inject {
        assert_eq!(violations.len(), 1, "{lines:?}");
        assert!(violations[0].starts_with("violation\t7\t@unrelated\t"), "{lines:?}");
    } else {
        assert!(violations.is_empty(), "{source} {lines:?}");
    }
    let computed: Vec<_> = lines.iter().filter(|l| l.starts_with("computed\t")).cloned().collect();
    assert_eq!(
        computed,
        expected.map(|s| format!("computed\tchange ({s})")).into_iter().collect::<Vec<_>>(),
        "{source}"
    );
}

fn literal(body: &str, computed: bool) {
    let source = format!("#define S(x) #x\n{body}");
    for (at, _) in source.match_indices("S(9)") {
        let mut text = source.clone();
        text.replace_range(at..at + 4, "S(10)");
        run(
            &source,
            text,
            Map::Identity,
            Generator::Literal,
            false,
            computed.then_some("spelled_text"),
        );
    }
}

fn shift(body: &str, computed: bool) {
    run(
        body,
        format!("\n\n\n{body}"),
        Map::Identity,
        Generator::Shift,
        false,
        computed.then_some("position"),
    );
}

#[test]
fn the_worker_reports_unowned_ir_and_counts_each_computed_pair_once() {
    let body = "#define S(x) #x\nconst char *a() { return S(9); }";
    run(body, body.replace("S(9)", "S(10)"), Map::Identity, Generator::Literal, true, None);
    for body in [
        r#"const char *a() { return __builtin_strlen(S(9)) < 2 ? "few" : "many"; }"#,
        r#"const char *a() { if (__builtin_strlen(S(9)) < 2) return "few"; return "many"; }"#,
        r#"int f(const char *); int a() { return f(__builtin_strlen(S(9)) < 2 ? "few" : "many"); }"#,
        "int a() { return __builtin_strlen(S(9)); }",
    ] {
        literal(body, true);
    }
    let body = r#"namespace abc { const char *value() { return __PRETTY_FUNCTION__[12] == 'a' ? "old" : "new"; } }"#;
    run(
        body,
        body.replace("abc", "qqq"),
        Map::Rename { from: vec!["abc".into()], to: vec!["qqq".into()] },
        Generator::Rename,
        false,
        Some("name_text"),
    );
    shift("int value() { return __LINE__ + 1; }", true);
    shift(r#"const char *value() { return __LINE__ > 2 ? "late" : "early"; }"#, true);
}

#[test]
fn equal_strings_can_split_or_merge_under_either_reader() {
    for other in ["S(9)", r#""9""#, r#""10""#] {
        literal(
            &format!("const char *a() {{ return S(9); }} const char *b() {{ return {other}; }}"),
            false,
        );
    }
}

#[test]
fn a_token_can_be_written_outside_its_reader() {
    for body in [
        "template<class T> const char *g() { return S(9); } const char *value() { return g<int>(); }",
        "template<class T> struct W { const char *m() { return S(9); } }; const char *value() { W<int> w; return w.m(); }",
        "void f(const char * = S(9)); void g() { f(); }",
        "void f(const char *); void f(const char * = S(9)); void g() { f(); }",
        "struct A { const char *p = S(9); }; A make() { return A{}; }",
    ] {
        literal(body, false);
    }
}

#[test]
fn initializers_follow_their_store_or_the_enclosing_function() {
    for body in [
        "int x = f(S(9));",
        r#"int a = f("keep"); int x = f(S(9));"#,
        "thread_local int x = f(S(9)); int value() {return x;}",
        "int value() {static int x = f(S(9)); return x;}",
    ] {
        literal(&format!("int f(const char *); {body}"), false);
    }
    shift("int f(int);\nint x = f(__LINE__);", false);
}
