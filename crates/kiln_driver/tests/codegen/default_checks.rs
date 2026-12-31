//! [temp.point]/7, [dcl.fct.default]. Calls generated from a default
//! must only omit the completeness check when no emitted code needs it.

use super::{Command, kiln_in, scratch, text};

const HEADER: &str =
    include_str!("../../../../tests/conformance/dcl.fct.default/Inputs/unused-check.h");
const MEMORY: &str =
    include_str!("../../../../tests/conformance/dcl.fct.default/Inputs/unused-unique-ptr.cpp");
const CARRIER: &str = "
template<class T> struct V { U<T> u; constexpr V() {} constexpr ~V() {} };
void h(V<B> v = V<B>());
";
const DMI: &str = "struct H { U<B> u = nullptr; H(); ~H(); };";

fn modes(mut test: impl FnMut(&str, &str)) {
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for std in ["-std=gnu++20", "-std=gnu++23"] {
            test(level, std);
        }
    }
}

#[test]
fn unused_defaults_have_no_undefined_deleter() {
    let dir = scratch("unused-default");
    for src in [HEADER, MEMORY] {
        std::fs::write(dir.join("t.cpp"), src).unwrap();
        modes(|level, std| {
            for opt in ["-O0", "-O2"] {
                let args =
                    [level, std, "-stdlib=libstdc++", opt, "-Wall", "-Wextra", "-c", "t.cpp"];
                let out = kiln_in(&dir, &args);
                assert!(
                    out.status.success() && out.stderr.is_empty(),
                    "{args:?}: {}",
                    text(&out.stderr)
                );
                let nm = Command::new("nm").args(["-u", "t.o"]).current_dir(&dir).output().unwrap();
                assert!(nm.status.success(), "{}", text(&nm.stderr));
                let names = text(&nm.stdout);
                assert!(!names.contains("default_delete") && !names.contains("1DI1BE"), "{names}");
            }
        });
    }
}

#[test]
fn a_required_check_still_reaches_the_request() {
    let dir = scratch("required-default");
    for (src, after) in [
        (MEMORY, "void g() { f(); }"),
        (HEADER, "void g() { f(); }"),
        (HEADER, "struct O { U<B> u; O(); ~O(); }; O::~O() {}"),
        (HEADER, "void f(U<B>); void g() { [] { f(); }(); }"),
        // The check can have left the queue before the body of g requests it.
        (HEADER, "template<class T> void g(){ f(); } void use(){ g<int>(); }"),
        (HEADER, "void g(B* p) { D<B>()(p); }"),
        (HEADER, "struct C { C() { f(); } };"),
    ] {
        std::fs::write(dir.join("t.cpp"), format!("{src}\n{after}\n")).unwrap();
        modes(|level, std| {
            let args = [level, std, "-stdlib=libstdc++", "-fsyntax-only", "t.cpp"];
            let out = kiln_in(&dir, &args);
            let diag = text(&out.stderr);
            assert_eq!(out.status.code(), Some(1), "{args:?} {after}: {diag}");
            assert_eq!(
                diag.matches("invalid application of 'sizeof' to an incomplete type 'B'").count(),
                1,
                "{diag}"
            );
            let line = format!("t.cpp:{}:", src.lines().count());
            assert!(
                diag.lines().any(|l| l.contains(&line)
                    && l.contains("note:")
                    && l.contains("instantiation")),
                "{diag}"
            );
        });
    }
}

#[test]
fn a_carrier_and_a_member_initializer_wait_only_until_used() {
    let dir = scratch("carrier-default");
    let prefix = HEADER.split_once("void f(").unwrap().0;
    for (decl, use_it) in [
        (format!("{prefix}{CARRIER}"), "void use() { U<B> u; }"),
        (format!("{HEADER}{CARRIER}"), "void use() { h(); }"),
        (format!("{prefix}{DMI}"), "H::H() {}"),
    ] {
        for used in [false, true] {
            let suffix = if used { use_it } else { "" };
            std::fs::write(dir.join("t.cpp"), format!("{decl}\n{suffix}\n")).unwrap();
            modes(|level, std| {
                let out = kiln_in(&dir, &[level, std, "-Wall", "-Wextra", "-c", "t.cpp"]);
                let diag = text(&out.stderr);
                if used {
                    assert_eq!(out.status.code(), Some(1), "{use_it}: {diag}");
                    assert!(diag.contains("invalid application of 'sizeof'"), "{diag}");
                } else {
                    assert!(out.status.success() && diag.is_empty(), "{decl}: {diag}");
                }
            });
        }
    }
}

#[test]
fn a_prior_ordinary_request_cannot_become_conditional() {
    let dir = scratch("ordinary-first");
    let (prefix, _) = HEADER.split_once("void f(").unwrap();
    let src = format!("{prefix}void g(B* p) {{ D<B>()(p); }}\nvoid f(U<B> b = nullptr);");
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    let out = kiln_in(&dir, &["-std=c++23", "-fsyntax-only", "t.cpp"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("invalid application of 'sizeof'"));
}

#[test]
fn the_warning_is_omitted_only_for_the_skipped_function() {
    let dir = scratch("warn-default");
    let src = format!("{HEADER}inline void h(); void g() {{ h(); }}");
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    let out = kiln_in(&dir, &["-std=c++23", "-Wall", "-Wextra", "-fsyntax-only", "t.cpp"]);
    let diag = text(&out.stderr);
    assert!(out.status.success(), "{diag}");
    assert!(diag.contains("inline function 'h' is not defined"), "{diag}");
    assert_eq!(diag.matches("[-Wundefined-inline]").count(), 1, "{diag}");
}

/// Even a check omitted from emission keeps its use in the destructor.
/// Completing B before the drain makes exactly one definition regardless
/// of whether a call uses the default.
#[test]
fn skipping_a_body_preserves_its_use() {
    use kiln_ast::decl::DeclFlags;
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("default-use");
    let file = dir.join("default.cpp");
    for (after, skipped) in [("", true), ("struct B {};", false)] {
        std::fs::write(&file, format!("{HEADER}{after}")).unwrap();
        let args = vec!["-std=c++20".into(), "-fsyntax-only".into(), file.to_str().unwrap().into()];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            let ast = fe.ast;
            let mut skipped_count = 0;
            for d in ast.decls.ids().filter(|&d| ast.templates.skipped_default_check(d)) {
                assert!(ast.decls.get(d).has(DeclFlags::USED));
                assert!(ast.definition(d).is_none());
                skipped_count += 1;
            }
            let definitions = ast.templates.end_of_tu_defs();
            for &f in definitions {
                assert!(ast.definition(f).is_some());
            }
            (skipped_count, definitions.len())
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert_eq!(report.value, Some((usize::from(skipped), usize::from(!skipped))));
    }
}

#[test]
fn a_later_definition_supplies_the_destructor() {
    let dir = scratch("default-delete");
    let src = format!(
        "{HEADER}
int destroyed;
struct B {{ ~B() {{ ++destroyed; }} }};
int main() {{
    {{ U<B> u; u.p = new B; }}
    return destroyed != 1;
}}"
    );
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    for opt in ["-O0", "-O2"] {
        let out = kiln_in(&dir, &["-std=c++23", opt, "t.cpp", "-o", "prog"]);
        assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
        assert!(Command::new(dir.join("prog")).status().unwrap().success());
    }
}
