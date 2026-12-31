//! [temp.point]/7, [dcl.fct.default]. Calls generated from a default
//! must only omit the completeness check when no emitted code needs it.

use super::{Command, kiln_in, scratch, text};

#[path = "check_uses.rs"]
mod check_uses;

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
fn only_a_direct_unused_referrer_can_leave_the_check_unmade() {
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
                if used || decl.contains(CARRIER) {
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
            for d in ast.decls.ids().filter(|&d| ast.templates.skipped_check(d).is_some()) {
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

/// [class.temporary]/6. Each instantiation has to define the destructor
/// for its own extended temporary. Compile each form alone so no other
/// expression can request the definition for it.
#[test]
fn an_extended_temporary_in_an_instantiation_runs_its_destructor() {
    let dir = scratch("extended-temporary");
    for body in [
        "auto&& r = mk();",
        "for (auto&& r = mk(); false; ) {}",
        "switch (auto&& r = mk(); 1) { default: break; }",
        "V<int>&& r{mk()};",
        "auto&& [x] = mk();",
        "if constexpr (true) { auto&& r = mk(); }",
    ] {
        let src = format!(
            "int n;
template<class T> struct V {{ T x{{}}; constexpr ~V() {{ ++n; }} }};
V<int> mk() {{ return {{}}; }}
template<class X> void t() {{ {body} }}
int main() {{ t<int>(); return n != 1; }}
"
        );
        std::fs::write(dir.join("t.cpp"), src).unwrap();
        for level in ["-fclang-compat=19", "-fclang-compat=22"] {
            let out = kiln_in(&dir, &[level, "-std=c++23", "t.cpp", "-o", "prog"]);
            assert!(
                out.status.success() && out.stderr.is_empty(),
                "{level} {body}: {}",
                text(&out.stderr)
            );
            let status = Command::new(dir.join("prog")).status().unwrap();
            assert_eq!(status.code(), Some(0), "{level} {body}");
        }
    }
}

#[test]
fn an_extended_temporary_requires_the_check_even_when_the_default_is_unused() {
    for use_site in [
        "auto&& r = mk();",
        "U<B>&& r = mk();",
        "U<B>&& r = U<B>();",
        "static U<B>&& r = mk();",
        "if (U<B>&& r = mk(); r.p) {}",
    ] {
        let src = format!(
            "{HEADER}U<B> mk();
template<class X> void t() {{ {use_site} }}
void h() {{ t<int>(); }}"
        );
        required(&src, "B", &[DELETE, DTOR, FORWARD]);
    }
    for use_site in [
        "void h() { [](auto) { auto&& r = mk(); }(1); }",
        "template<class X> U<B>&& r = mk(); auto& x = r<int>;",
    ] {
        required(&format!("{HEADER}U<B> mk(); {use_site}"), "B", &[DELETE, DTOR, FORWARD]);
    }
}

#[test]
fn an_extended_unique_ptr_in_an_instantiation_requires_its_deleter() {
    for use_site in ["auto&& r = mk();", "if (auto&& p = mk()) {}"] {
        let src = format!(
            "{MEMORY}std::unique_ptr<B> mk();
template<class X> void t() {{ {use_site} }}
void h() {{ t<int>(); }}"
        );
        required(&src, "B", &["default_delete", "~unique_ptr", FORWARD]);
    }
}

/// The class instantiation resolves the cleanup function. Instantiating
/// the generic lambda uses that same function without changing its name.
#[test]
fn a_cleanup_in_a_generic_lambda_requires_the_check() {
    let src = format!(
        "{}
template<class T> struct G {{
    static void gf(int*) {{ D<B>()(nullptr); }}
    int k() {{
        auto l = [](auto x) {{ int v [[gnu::cleanup(gf)]] = 0; return v + (int)sizeof(x); }};
        return l(1);
    }}
}};
int main() {{ return G<char>().k(); }}",
        before_default()
    );
    required(&src, "B", &[DELETE, "G<char>::gf", "G<char>::k", FORWARD]);
}

/// Check the primary diagnostic and the relevant instantiation notes from
/// the ordinary end-of-unit drain, both before and during a compile.
fn required(src: &str, ty: &str, notes: &[&str]) {
    let dir = scratch("required-check");
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for mode in ["-fsyntax-only", "-c"] {
            let out = kiln_in(&dir, &[level, "-std=gnu++23", "-stdlib=libstdc++", mode, "t.cpp"]);
            let diag = text(&out.stderr);
            assert_eq!(out.status.code(), Some(1), "{level} {mode} {src}: {diag}");
            assert!(!dir.join("t.o").exists());
            let errors: Vec<_> =
                diag.lines().filter_map(|l| l.split_once("error: ").map(|(_, s)| s)).collect();
            assert_eq!(
                errors,
                [format!("invalid application of 'sizeof' to an incomplete type '{ty}'")],
                "{src}: {diag}"
            );
            let mut rest = diag.as_str();
            for note in notes {
                rest =
                    rest.split_once(note).unwrap_or_else(|| panic!("{note} missing in {diag}")).1;
            }
            assert!(!diag.contains("code generation"), "{diag}");
        }
    }
}

const DELETE: &str = "in instantiation of member function 'D<B>::operator()' requested here";
const DTOR: &str = "in instantiation of member function 'U<B>::~U' requested here";
const FORWARD: &str = "forward declaration of 'B'";

fn before_default() -> &'static str {
    HEADER.split_once("void f(").unwrap().0
}

#[test]
fn implicit_and_defaulted_special_members_and_variable_templates_require_the_check() {
    let g = "template<class T> constexpr int g() { T t; return 0; }";
    let plain = "struct W { U<B> u; };";
    let defaulted = "template<class T> struct W { U<T> u; constexpr W() = default; constexpr ~W() = default; };";
    let h = before_default();
    required(
        &format!("{h}{plain} {g} void f(int = g<W>()); void h() {{ W w; }}"),
        "B",
        &[DELETE, DTOR, "function template specialization 'g<W>' requested here", FORWARD],
    );
    required(
        &format!(
            "{h}{defaulted}
        template<class T> constexpr int g() {{ W<T> t; return 0; }}
        void f(int = g<B>()); void h() {{ W<B> w; }}"
        ),
        "B",
        &[DELETE, DTOR, "function template specialization 'g<B>' requested here", FORWARD],
    );
    required(
        &format!(
            "{h}template<class T> constexpr U<T> cu{{}};
        template<class T> constexpr int g() {{ return cu<T>.p ? 1 : 0; }}
        void f(int = g<B>()); const void* q = &cu<B>;"
        ),
        "B",
        &[
            DELETE,
            DTOR,
            "variable template specialization 'cu<B>' requested here",
            "function template specialization 'g<B>' requested here",
            FORWARD,
        ],
    );
    required(
        "#include <memory>\n#include <vector>\nstruct Impl;
        struct Holder { std::unique_ptr<Impl> p; };
        void f(std::vector<Holder> v = {}); void g(Holder* h) { delete h; }",
        "Impl",
        &[
            "default_delete<Impl>::operator()",
            "unique_ptr<Impl>::~unique_ptr",
            "forward declaration of 'Impl'",
        ],
    );
}

#[test]
fn explicit_instantiations_after_the_default_require_the_check() {
    let h = before_default();
    for (src, outer) in [
        (
            "template<class T> constexpr int g() { U<T> u; return 0; }
          void f(int = g<B>()); template int g<B>();",
            "g<B>",
        ),
        (
            "template<class T> struct V { U<T> u; constexpr V() {} constexpr ~V() {} };
          void f(V<B> v = V<B>()); template struct V<B>;",
            "V<B>::V",
        ),
        (
            "template<class T> struct S { static constexpr int g() { U<T> u; return 0; } };
          void f(int = S<B>::g()); template struct S<B>;",
            "S<B>::g",
        ),
    ] {
        required(&format!("{h}{src}"), "B", &[DELETE, DTOR, outer, FORWARD]);
    }
}

#[test]
fn instantiating_an_intermediate_function_marks_the_destructor_for_either_return_type() {
    for ret in ["int", "auto"] {
        let src = format!(
            "{}template<class T> constexpr {ret} g() {{ U<T> u; return 0; }}
            void f(int = g<B>());",
            before_default()
        );
        required(
            &src,
            "B",
            &[DELETE, DTOR, "function template specialization 'g<B>' requested here", FORWARD],
        );
    }
}

#[test]
fn a_completed_check_gets_only_the_original_request_notes() {
    let dir = scratch("completed-check");
    let src = HEADER.replace("sizeof(T) > 0", "(sizeof(T), true)");
    std::fs::write(dir.join("t.cpp"), format!("{src}struct B {{}};")).unwrap();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln_in(&dir, &[level, "-std=gnu++23", "-Wall", "-Wextra", "-c", "t.cpp"]);
        let diag = text(&out.stderr);
        assert!(out.status.success(), "{diag}");
        assert!(diag.contains("warning: left operand of comma operator has no effect"), "{diag}");
        let notes: Vec<_> =
            diag.lines().filter_map(|l| l.split_once("note: ").map(|(_, s)| s)).collect();
        assert_eq!(notes, [DELETE, DTOR], "{diag}");
    }
}

#[test]
fn a_second_use_can_require_a_previously_unused_destructor() {
    for tail in [
        "void h() { f(); }",
        "template<class T> void g() { f(); } void use() { g<int>(); }",
        // Even without a call to k this replay marks the destructor used.
        "void k(int = (f(), 0));",
        "void k(int = (f(), 0)); void h() { k(); }",
        "void f(U<B> b); void h(U<B>& x) { f(x); }",
        "auto l = [] { f(); };",
        "void k(U<B> c = nullptr); void h() { k(); }",
        "void h() { throw U<B>(nullptr); }",
        "struct E : U<B> { using U<B>::U; }; void h() { E e(nullptr); }",
    ] {
        required(&format!("{HEADER}{tail}"), "B", &[DELETE, DTOR, FORWARD]);
    }
    let h = before_default();
    for tail in [
        "void k(int = [] { U<B> u; return 0; }());",
        "template<class T> struct X { int m = [] { U<B> u; return 0; }(); };
            void f(U<B> b = nullptr); X<int> x;",
        "template<class T> void t() { U<B> u; } void h() { t<int>(); }",
    ] {
        required(&format!("{h}{tail}"), "B", &[DELETE, DTOR, FORWARD]);
    }
    let early = "template<class T> struct U2 {
        T* p = nullptr; constexpr U2(decltype(nullptr)) {} constexpr ~U2();
    };
    void early(U2<B>& r) { r.~U2(); }
    template<class T> constexpr U2<T>::~U2() { if (p) D<T>()(p); }
    void f(U2<B> b = nullptr);";
    required(&format!("{h}{early}"), "B", &[DELETE, "U2<B>::~U2", FORWARD]);
}

#[test]
fn emission_and_linkage_can_require_a_check_without_a_call() {
    let h = before_default();
    let virtual_dtor = "template<class T> struct UV {
        T* p = nullptr; constexpr UV(decltype(nullptr)) {}
        virtual constexpr ~UV() { if (p) D<T>()(p); }
    }; void f(UV<B> b = nullptr);";
    for src in [
        format!("{h}{virtual_dtor}"),
        format!("{HEADER}template struct U<B>;"),
        format!("{h}extern template struct U<B>; void f(U<B> b = nullptr);"),
        format!("{HEADER}template struct D<B>;"),
        format!("{HEADER}void x() __attribute__((alias(\"_ZN1UI1BED2Ev\")));"),
        format!("module;\n{h}export module m;\nexport void f(U<B> b = nullptr);"),
    ] {
        required(&src, "B", &[DELETE, FORWARD]);
    }
    required(
        &format!("{h}namespace {{ struct B2; }} void f(U<B2> b = nullptr);"),
        "(anonymous namespace)::B2",
        &["D<(anonymous namespace)::B2>::operator()"],
    );
    let special = "template<class T> struct G {
        constexpr G() = default; constexpr ~G() { static_assert(sizeof(T) > 0); }
    }; struct W { G<B> g; }; void f(W w = W());";
    required(&format!("{h}{special}"), "B", &["G<B>::~G", "implicit destructor for 'W'", FORWARD]);
}

#[test]
fn only_the_direct_referrer_matters_in_library_defaults() {
    let dir = scratch("library-referrers");
    let src = "#include <memory>
        struct B;
        void a(std::unique_ptr<B> b = {});
        void b(std::unique_ptr<B> b = std::unique_ptr<B>());
        void c(const std::unique_ptr<B>& b = nullptr);
        struct S { std::unique_ptr<B> p = nullptr; S(); };";
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln_in(&dir, &[level, "-std=gnu++23", "-stdlib=libstdc++", "-c", "t.cpp"]);
        assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    }
    for tail in [
        "#include <vector>\nvoid f(std::vector<std::unique_ptr<B>> v = {});",
        "struct Holder { std::unique_ptr<B> p; }; void f(Holder h = {});",
        "#include <optional>\nvoid f(std::optional<std::unique_ptr<B>> v = {});",
    ] {
        required(
            &format!("#include <memory>\nstruct B;\n{tail}"),
            "B",
            &["default_delete<B>::operator()", "unique_ptr<B>::~unique_ptr"],
        );
    }
}

#[test]
fn independent_defaults_keep_one_referrer_each() {
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};
    use std::fmt::Write;
    let dir = scratch("many-defaults");
    let file = dir.join("t.cpp");
    for n in [64, 512] {
        let mut src = before_default().to_owned();
        for i in 0..n {
            writeln!(src, "struct B{i}; void f{i}(U<B{i}> b = nullptr);").unwrap();
        }
        std::fs::write(&file, src).unwrap();
        let args = vec!["-std=c++23".into(), "-fsyntax-only".into(), file.to_str().unwrap().into()];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            let tables = &fe.ast.templates;
            let mut count = 0;
            for check in fe.ast.decls.ids().filter_map(|d| tables.skipped_check(d)) {
                assert_eq!(check.referrers.len(), 1);
                assert_ne!(check.at, kiln_source::Loc::INVALID);
                assert_ne!(check.request, kiln_source::Loc::INVALID);
                count += 1;
            }
            (count, tables.skipped_referrers().count())
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert_eq!(report.value, Some((n, n)));
    }
}

/// Two calls from a single destructor count once. A ninth destructor or
/// the use of even the last of the eight requires the definition.
#[test]
fn the_bound_counts_distinct_direct_referrers() {
    use std::fmt::Write;

    let dir = scratch("many-referrers");
    let mut src = format!(
        "{}{}",
        before_default(),
        "
        template<class T, int I> struct V {
            T* p = nullptr;
            constexpr V(decltype(nullptr)) {}
            constexpr ~V() { if (p) { D<T>()(p); D<T>()(p); } }
        };"
    );
    for i in 0..8 {
        writeln!(src, "void f{i}(V<B, {i}> b = nullptr);").unwrap();
    }
    std::fs::write(dir.join("t.cpp"), &src).unwrap();
    let out = kiln_in(&dir, &["-std=gnu++23", "-c", "t.cpp"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    required(&format!("{src}void f8(V<B, 8> b = nullptr);"), "B", &[DELETE, FORWARD]);
    required(&format!("{src}void h() {{ f7(); }}"), "B", &[DELETE, FORWARD]);
}
