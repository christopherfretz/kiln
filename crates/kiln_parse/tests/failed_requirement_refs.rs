//! The table's checks around a requirement that failed (WP-6252, spec/ast.md
//! §18.9.3, §18.14.15): a name that did not resolve in it, or was not reached,
//! needs no row, and every other name still does. The checks run on the table
//! as it was recorded, and again after a test has damaged it.

use std::sync::Arc;

use kiln_ast::DeclId;
use kiln_ast::types::ArgView;
use kiln_diag::{DiagEngine, DiagId, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, continue_preprocessed, new_sema, parse_prefix};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_snap::{Reader, Writer};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// What checks the names of a source.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    /// The unit that holds the source.
    Text,
    /// A unit that starts from a snapshot of the source. It instantiates what
    /// the source left for the end of the unit.
    Restored,
    /// The unit that makes a precompiled header of the source: it takes the
    /// snapshot and goes on to its end with the same state.
    Header,
}

/// The faults of `src` at clang level `level`, as line and message: of the
/// table as recorded, then after `damage`.
fn faults(
    level: u32,
    src: &str,
    keys: bool,
    damage: impl FnOnce(&mut Sema<'_, '_>),
) -> [Vec<(u32, String)>; 2] {
    faults_from(level, src, keys, Unit::Text, damage)
}

/// As [`faults`], in `kind` of unit. The one that makes a precompiled header
/// is checked only once, after `damage`.
fn faults_from(
    level: u32,
    src: &str,
    keys: bool,
    kind: Unit,
    damage: impl FnOnce(&mut Sema<'_, '_>),
) -> [Vec<(u32, String)>; 2] {
    let (sm, interner, sink) = (SourceManager::new(), Arc::new(Interner::new()), MemorySink::new());
    let diag = DiagOptions { clang_compat: level, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &diag, sink.clone());
    let file = sm.add_virtual("t.h", src.to_owned()).expect("location space");
    let mut pp_opts = PpOptions::new(Std::Cxx26);
    pp_opts.parser_pragmas = true;
    pp_opts.main_is_header = true;
    pp_opts.reflection = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.enter_main_file(file);
    let opts = ParseOptions {
        std: Std::Cxx26,
        reflection: true,
        written_refs: true,
        written_ref_keys: keys,
        verify_written_refs: true,
        clang_compat: level,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let limits = ConstexprLimits::default();
    let mut unit = parse_prefix(pp, Arc::clone(&interner), &engine, target.clone(), &opts, limits);
    unit.ready.expect("prefix at rest");
    let mut sema = unit.sema;
    let read = || {
        let mut all: Vec<(u32, String)> = sink
            .take()
            .into_iter()
            .map(|d| {
                assert_eq!(d.id, Some(DiagId::drv_verify_written_refs), "{d:?}");
                (sm.line_col(d.span.lo).unwrap().line, d.message)
            })
            .collect();
        all.sort();
        all
    };
    if kind == Unit::Header {
        unit.pp.end_main_file().expect("the end of the header");
        damage(&mut sema);
        let _ = continue_preprocessed(sema, unit.pp, &target, &opts);
        return [Vec::new(), read()];
    }
    if kind == Unit::Restored {
        let mut w = Writer::new();
        w.put(&interner);
        sema.snap_put(&mut w).expect("a snapshot");
        let bytes = w.into_bytes();
        let mut r = Reader::new(&bytes);
        let interner: Arc<Interner> = r.get().expect("the names decode");
        sema = new_sema(interner, &engine, target, &opts, limits);
        sema.snap_restore(&mut r).expect("the snapshot decodes");
        sema.ast.written_refs.set_on(true);
        sema.ast.written_refs.set_keys_on(keys);
    }
    sema.end_of_tu_instantiations();
    sema.act_on_end_of_translation_unit();
    assert_eq!(engine.error_count(), 0, "{:?}", sink.diagnostics());
    sema.report_written_ref_faults();
    let recorded = read();
    damage(&mut sema);
    sema.report_written_ref_faults();
    [recorded, read()]
}

/// Whether `d` is a specialization for `class`, or a member of one.
fn is_for(sema: &Sema<'_, '_>, d: DeclId, class: &str) -> bool {
    std::iter::successors(Some(d), |&d| sema.ast.decls.get(d).ctx()).any(|d| {
        sema.ast.spec_info(d).is_some_and(|(_, info)| {
            sema.ast.types.args(info.args).iter().any(|a| match a.view() {
                ArgView::Type(t) => sema.ty_str(t) == class,
                _ => false,
            })
        })
    })
}

/// The names the instantiation check reports, by line, when the specialization
/// rows of `src` that `lost` names are gone. With all rows it reports none.
fn names_wanted(
    level: u32,
    src: &str,
    keys: bool,
    kind: Unit,
    lost: impl Fn(&Sema<'_, '_>, DeclId) -> bool,
) -> Vec<(u32, String)> {
    let [recorded, damaged] = faults_from(level, src, keys, kind, |sema| {
        let owners = sema.ast.written_refs.specs().map(|(_, r)| r.spec);
        let lost: Vec<DeclId> = owners.filter(|&d| lost(sema, d)).collect();
        sema.ast.written_refs.drop_specs_since(0, |d| lost.contains(&d));
    });
    assert_eq!(recorded, [], "{level} {kind:?}: {src}");
    let name = |m: &str| {
        assert!(m.contains("has neither specialization row nor spec-miss"), "{m}");
        m.split('\'').nth(1).unwrap_or_default().to_owned()
    };
    let mut names: Vec<_> = damaged.iter().map(|(l, m)| (*l, name(m))).collect();
    names.sort();
    names
}

const CLASSES: &str = "\
struct N { static int one; using t1 = int; };
struct S { static int one, two, three; int last; using t1 = int; using t2 = S;
  template<class> static int m2(int); template<class> struct c2 {}; static S f2(); S *p2(); };
int h(...); template<bool> struct Q {}; template<class T, class> concept Any = sizeof(T) > 0;
template<class X, bool> concept Tr = sizeof(X) > 0; template<class T> T dv();
";

/// [expr.prim.req.general]/5: a requires-expression behind `requires`, the
/// names in it that resolve for `N`, and those that resolve for `S`.
const REQUIREMENTS: &[(&str, &str, &str)] = &[
    ("{ T::one; T::two; T::three; }", "one", "one three two"),
    ("{ ^^T::one; ^^T::two; ^^T::three; }", "one", "one three two"),
    ("{ typename T::t1; typename T::t2; }", "t1", "t1 t2"),
    ("{ T::template m2<int>(1); T::one; }", "", "m2 one"),
    ("{ typename T::template c2<int>; }", "", "c2"),
    // Within one requirement.
    ("{ h(T::one, T::two); T::three; }", "one", "h one three two"),
    ("{ T::one + T::two; }", "one", "one two"),
    // A failed name in a requirement that holds, and names it never reaches.
    ("{ requires (sizeof(^^T::two) > 0) || true; T::one; }", "one", "one two"),
    // S skips the second operand. Its miss must not hide a deleted row for N.
    ("{ requires (sizeof(T::two) > 0) || (sizeof(T::one) > 0); }", "one", "two"),
    ("{ requires true || (sizeof(^^T::two) > 0); }", "", ""),
    ("{ requires sizeof(T) > 999; T::one; T::two; }", "", ""),
    ("{ requires !requires { T::two; }; T::one; }", "one", "two"),
    // A member behind the name that failed.
    ("{ T::one; T::f2().last; }", "one", "f2 last one"),
    ("(T t) { t.p2()->last; }", "", "last p2"),
    ("{ typename T::t2().last; }", "", "last t2"),
    // A parameter that fails.
    ("(int (*a)[sizeof(T::one)], int (*b)[sizeof(T::two)]) { T::three; }", "one", "one three two"),
    ("(typename T::t2 x) { T::one; }", "", "one t2"),
    // Nested and compound requirements, and an operand no overload reads.
    ("{ requires requires { T::one; T::two; }; T::three; }", "one", "one three two"),
    ("{ { T::one } -> Any<typename T::t2>; T::three; }", "one", "one t2 three"),
    ("{ [:^^T::one:]; [:^^T::two:]; }", "one", "one two"),
];

/// Declared types over the requires-expression `R`, and a use of each for the
/// class `A`, numbered `%`.
const HOLDERS: &[(&str, &str)] = &[
    ("template<class T> int f(int (*)[R ? 1 : 2]) { return 0; }", "int x% = f<A>(nullptr);"),
    ("template<class T> int f(Q<R> *) { return 0; }", "int x% = f<A>(nullptr);"),
    (
        "template<class T, class = decltype([](Q<R> *) {})> int f() { return 0; }",
        "int x% = f<A>();",
    ),
    ("template<class T> int f(decltype([](Q<R> *) {}) *) { return 0; }", "int x% = f<A>(nullptr);"),
    ("template<class T> int v[R ? 1 : 2];", "int *x% = v<A>;"),
    ("template<class T> int f() { int l[R ? 1 : 2]; return sizeof(l); }", "int x% = f<A>();"),
    (
        "template<class T> int f() { using l = int[R ? 1 : 2]; return sizeof(l); }",
        "int x% = f<A>();",
    ),
    ("template<class T> int f() { auto l = [](Q<R> *) {}; return sizeof(l); }", "int x% = f<A>();"),
    ("template<class T> struct D { D(int (*)[R ? 1 : 2]); };", "unsigned long x% = sizeof(D<A>);"),
    ("template<class T> struct D { void m(int (*)[R ? 1 : 2]); };", "D<A> x%;"),
    ("template<class T> struct D { int m[R ? 1 : 2]; };", "D<A> x%;"),
    ("template<class T> struct D { int m : (R ? 1 : 2); };", "D<A> x%;"),
    ("template<class T> struct D { static int m[R ? 1 : 2]; };", "D<A> x%;"),
    ("template<class T> struct D { using m = int[R ? 1 : 2]; };", "D<A> x%;"),
];

/// `names` in order, each on line `line`.
fn expected(line: u32, names: &str) -> Vec<(u32, String)> {
    let mut all: Vec<_> = names.split_whitespace().map(|n| (line, n.to_owned())).collect();
    all.sort();
    all
}

/// In a requires-expression the instantiation check wants a row for exactly
/// the names that resolved, per specialization: the unit has one for `N`,
/// where some names fail, and one for `S`, where all that are reached resolve.
/// The rows of one of the two are lost.
#[test]
fn only_a_resolved_name_of_a_requires_expression_needs_a_row() {
    for (holder, usage) in HOLDERS {
        for (requires, n, s) in REQUIREMENTS {
            let decl = holder.replace('R', &format!("requires {requires}"));
            let usage =
                |class: &str, i: &str| usage.replace("A>", &format!("{class}>")).replace('%', i);
            for uses in [["N", "S"], ["S", "N"]] {
                let src =
                    format!("{CLASSES}{decl}\n{}\n{}\n", usage(uses[0], "0"), usage(uses[1], "1"));
                for (level, class) in [(19, "N"), (22, "N"), (19, "S"), (22, "S")] {
                    let names = names_wanted(level, &src, false, Unit::Text, |sema, d| {
                        is_for(sema, d, class)
                    });
                    let want = expected(6, if class == "N" { n } else { s });
                    assert_eq!(names, want, "{level} {class}: {src}");
                }
            }
        }
    }
}

/// Places for a lambda-expression `L` over the class `N`.
const LAMBDA_HOLDERS: [&str; 14] = [
    "template<class T> int f(decltype(L) *) { return 0; } int x = f<N>(nullptr);",
    "template<class T> int f(int (*)[sizeof(L)]) { return 0; } int x = f<N>(nullptr);",
    "template<class T> int f(T *, decltype(L) *) { return 0; } int x = f((N *)nullptr, nullptr);",
    "template<class T> int f(decltype(L) *) requires C<T> { return 0; } int x = f<N>(nullptr);",
    "template<class T> auto f() -> decltype(L) * { return nullptr; } auto x = f<N>();",
    "template<class T> int f() { return sizeof(L); } int x = f<N>();",
    "template<class T> struct D { void m(decltype(L) *); }; D<N> d;",
    "template<class T> decltype(L) *v; auto x = v<N>;",
    "template<class T> using A = decltype(L); A<N> *a;",
    "template<class T> using A = decltype(L); template<class T> int f(A<T> *) { return 0; } int x = f<N>(0);",
    "template<class T, class U = decltype(L)> struct D {}; D<N> d;",
    "template<class T, class U = decltype(L)> int f() { return 0; } int x = f<N>();",
    "template<class T, bool B = (sizeof(L) > 0)> int f() { return 0; } int x = f<N>();",
    "template<class T> concept K = sizeof(L) > 0; template<class T> requires K<T> int f() { return 0; } int x = f<N>();",
];

/// The check of a declaration in `lambda`, over the name `%`, finds the rows of
/// that name in each of [`LAMBDA_HOLDERS`], and reports it when they are gone.
fn assert_lambda_checked(lambda: &str) {
    for holder in LAMBDA_HOLDERS {
        for name in ["T::ok", "^^T::ok"] {
            let holder = holder.replace('L', &lambda.replace('%', name));
            let src = format!(
                "struct N {{ int ok; }}; template<class T> concept C = sizeof(T) > 0;\n{holder}\n"
            );
            for level in [19, 22] {
                assert_eq!(faults(level, &src, true, |_| ())[0], [], "{level}: {src}");
                let mut names = names_wanted(level, &src, false, Unit::Text, |_, _| true);
                names.dedup();
                assert_eq!(names, expected(2, "ok"), "{level}: {src}");
            }
        }
    }
}

/// The check of a parameter or local declaration of a lambda finds the rows of
/// its names where the lambda stands: in a declaration's signature, once its
/// arguments are deduced, or in an alias, a default argument or a concept,
/// whose rows belong to the template. It asks for no row in a signature that is
/// substituted to deduce the arguments (WP-6252).
#[test]
fn a_name_in_a_lambda_needs_the_row_of_what_the_lambda_stands_in() {
    for lambda in [
        "[](int (*)[sizeof(%)]) {}",
        "[](auto, int (*)[sizeof(%)]) {}",
        "[] { int a[sizeof(%)]; using t = int[sizeof(%)]; }",
        "[] { return [](int (*)[sizeof(%)]) {}; }",
    ] {
        assert_lambda_checked(lambda);
    }
}

/// So does the check of a declaration deeper in the lambda: the parameter of a
/// function that is declared in its body.
#[test]
fn a_function_declared_in_a_lambda_needs_the_same_rows() {
    assert_lambda_checked("[] { extern int g(int (*)[sizeof(%)]); }");
}

/// The substitution of the explicit arguments alone resolves `T::ok`, because
/// `U::zz` is still dependent. With `U` deduced as `N` the lookup of `zz` fails
/// and `T::ok` is not reached: the name of the first substitution needs no row
/// of the specialization. With `U` deduced as `S` both names do.
#[test]
fn a_name_resolved_before_the_deduction_needs_no_row_after_it() {
    for (arg, wanted) in [("N", ""), ("S", "ok zz")] {
        let src = format!(
            "\
struct N {{ static int ok; }}; struct S {{ static int ok, zz; }}; template<bool> struct Q {{}};
template<class T, class U> int f(Q<requires {{ requires (sizeof(U::zz) > 0) && (sizeof(T::ok) > 0); }}> *, U) {{ return 0; }}
int a = f<S>(0, {arg}{{}});
"
        );
        for (level, keys) in [(19, false), (22, false), (19, true), (22, true)] {
            assert_eq!(faults(level, &src, keys, |_| ())[0], [], "{level} keys={keys}: {src}");
        }
        for level in [19, 22] {
            let names = names_wanted(level, &src, false, Unit::Text, |_, _| true);
            assert_eq!(names, expected(2, wanted), "{level}: {src}");
        }
    }
}

/// The names of a constraint's owner have one row for all specializations
/// (spec/ast.md §18.9.1), so the check cannot tell which of them lost it: with
/// `N` and `S`, or with `S` alone, `two` is wanted, with `N` alone it is not.
#[test]
fn specializations_under_one_constraint_share_the_row_of_a_name() {
    let requires = "requires { T::one; ^^T::two; }";
    for (decl, usage) in [
        (
            format!(
                "template<class T> int f(Q<{requires}> *) requires Any<T, int> {{ return 0; }}"
            ),
            "int x% = f<A>(nullptr);",
        ),
        (
            format!("template<class T> int f(T *, Tr<{requires}> auto p) {{ return 0; }}"),
            "int x% = f((A *)nullptr, 1);",
        ),
    ] {
        for (classes, two) in
            [(&["N", "S"][..], true), (&["S", "N"], true), (&["S"], true), (&["N"], false)]
        {
            let mut src = format!("{CLASSES}{decl}\n");
            for (i, class) in classes.iter().enumerate() {
                src += &usage.replace('A', class).replace('%', &i.to_string());
                src.push('\n');
            }
            for level in [19, 22] {
                let mut names: Vec<String> =
                    names_wanted(level, &src, false, Unit::Text, |_, _| true)
                        .into_iter()
                        .map(|(_, n)| n)
                        .collect();
                names.dedup();
                let want: &[&str] = if two { &["one", "two"] } else { &["one"] };
                assert_eq!(names, want, "{level}: {src}");
            }
        }
    }
}

/// A unit that starts from a snapshot checks what it instantiates itself, the
/// body of `l` for both classes, as a unit without one does. Of what was
/// instantiated before the snapshot it knows no resolved names: it checks only
/// the names outside a requires-expression, here `one` in the member of `D`.
#[test]
fn a_restored_specialization_is_checked_outside_requires_expressions() {
    let src = format!(
        "{CLASSES}\
template<class T> int l() {{ int a[requires {{ T::one; ^^T::two; }} ? sizeof(T::one) : 2]; return sizeof(a); }}
template<class T> struct D {{ int m[requires {{ T::one; ^^T::two; }} ? sizeof(T::one) : 2]; }};
inline int a = l<N>() + l<S>();
D<N> n; D<S> s;
"
    );
    for (level, class) in [(19, "N"), (22, "N"), (19, "S"), (22, "S")] {
        let lost = |sema: &Sema<'_, '_>, d| is_for(sema, d, class);
        // `one` stands in the requires-expression and behind it.
        let all = if class == "N" { "one one" } else { "one one two" };
        let text = [expected(6, all), expected(7, all)].concat();
        assert_eq!(names_wanted(level, &src, false, Unit::Text, lost), text, "{level} {class}");
        let behind = [expected(6, all), expected(7, "one")].concat();
        assert_eq!(
            names_wanted(level, &src, false, Unit::Restored, lost),
            behind,
            "{level} {class}"
        );
    }
}

/// The unit that makes a precompiled header checks what the header instantiated,
/// also in requires-expressions: no unit that uses the header does.
#[test]
fn the_unit_that_makes_a_precompiled_header_checks_what_it_instantiated() {
    // `R` is the requires-expression.
    const FORMS: [&str; 8] = [
        "template<class T> struct D1 { int m[R ? 1 : 2]; }; inline D1<S> d1;",
        "template<class T> struct D2 { static inline int m[R ? 1 : 2]; }; inline D2<S> d2;",
        "template<class T> struct D3 { typedef int m[R ? 1 : 2]; }; inline D3<S> d3;",
        "template<class T> int l() { int a[R ? 1 : 2]; return sizeof(a); } template int l<S>();",
        "template<class T> consteval int c() { int a[R ? 1 : 2]; return sizeof(a); } inline int c1 = c<S>();",
        "template<class T> auto r() { int a[R ? 1 : 2]; return sizeof(a); } inline int r1 = r<S>();",
        "template<class T> struct D4 { void m(int (*)[R ? 1 : 2]); }; inline D4<S> d4;",
        "template<class T> int f(int (*)[R ? 1 : 2]) { return 0; } inline int f1 = f<S>(nullptr);",
    ];
    let mut src = "struct S { int ok, zz; };\n".to_owned();
    let mut all = Vec::new();
    for (line, form) in (2..).zip(FORMS) {
        src += &form.replace('R', "requires { T::ok; ^^T::zz; }");
        src.push('\n');
        all.extend(expected(line, "ok zz"));
    }
    for (level, keys) in [(19, false), (22, false), (19, true), (22, true)] {
        let names = |lost: bool| {
            names_wanted(level, &src, keys, Unit::Header, |sema, d| lost && is_for(sema, d, "S"))
        };
        assert_eq!(names(false), [], "{level} keys={keys}");
        assert_eq!(names(true), all, "{level} keys={keys}");
    }
}

/// §18.14.15: the check of the alias marks leaves out a name that an
/// incomplete key lists as skipped, and only that one. `two` fails for `N`,
/// `one` for `M`, so both keys are incomplete, each with another skipped name.
/// Without its row for `one`, which it reached, the key of `N` is reported.
#[test]
fn an_alias_key_needs_no_mark_only_for_a_name_it_skipped() {
    use kiln_ast::written_refs::SubstKind;
    for reflect in ["^^", ""] {
        let src = format!(
            "\
struct N {{ int one; int three; }};
struct M {{ int two; int three; }};
struct S {{ int one; int two; int three; }};
template<class T> using A = decltype(sizeof(int[requires {{
  {reflect}T::one;
  {reflect}T::two;
  {reflect}T::three;
}} ? 1 : 2]));
A<S> s; A<N> n; A<M> m;
"
        );
        for level in [19, 22] {
            let [recorded, damaged] = faults(level, &src, true, |sema| {
                let refs = &sema.ast.written_refs;
                let (id, entry) = refs
                    .subst_keys()
                    .filter(|&(id, k)| {
                        k.kind == SubstKind::Alias && refs.subst_skipped_names(id).len() == 1
                    })
                    .find_map(|(id, _)| {
                        let row = refs.subst_rows(id).iter().find(|r| r.entity.is_some())?;
                        Some((id, row.entry))
                    })
                    .expect("the key of `N` holds a row for `one` and skipped `three`");
                assert_eq!(sema.ast.written_refs.unbind_subst_rows(id, entry), 1);
            });
            assert_eq!(recorded, [], "{reflect} {level}");
            let want = "incomplete Alias key for 'A' has an uncovered row without a alias mark";
            let found = damaged.iter().any(|(line, m)| *line == 5 && m.contains(want));
            assert!(found, "{reflect} {level}: {damaged:?}");
        }
    }
}

/// A requirement that fails goes on with the substitution, so the default
/// argument or alias around it commits its key, whatever the operand; the key
/// is no certificate (WP-6252). The dump alone and with keys, at both levels.
#[test]
fn a_failed_requirement_leaves_the_enclosing_default_or_alias_key() {
    use kiln_ast::written_refs::SubstKind;
    const OPERANDS: [&str; 9] = [
        "^^T::zz",
        "^^typename T::zz",
        "^^T::template zz<int>",
        "[:^^T::zz:]",
        "^^T::type::zz",
        "T::zz",
        "typename T::zz",
        "&T::zz",
        "sizeof(T::zz)",
    ];
    // `%` is the operand.
    const REQUIRES: [&str; 5] = [
        "requires { %; }",
        "!requires { %; }",
        "requires { requires requires { %; }; }",
        "requires { %; } && true",
        "requires { ^^T::ok; %; }",
    ];
    // `R` is the requires-expression.
    const HOLDERS: [(SubstKind, &str); 10] = [
        (SubstKind::DefaultArg, "template<class T, bool B = R> struct D {}; D<N> d;"),
        (SubstKind::DefaultArg, "template<class T, class U = Q<R>> struct D {}; D<N> d;"),
        (SubstKind::DefaultArg, "template<class T, bool B = R> int v = 0; int x = v<N>;"),
        (SubstKind::DefaultArg, "template<class T, bool B = R> using A = Q<B>; A<N> a;"),
        (
            SubstKind::DefaultArg,
            "struct O { template<class T, bool B = R> struct D {}; }; O::D<N> d;",
        ),
        (
            SubstKind::DefaultArg,
            "template<class W> struct O { template<class T, bool B = R> struct D {}; }; O<int>::D<N> d;",
        ),
        (SubstKind::Alias, "template<class T> using X = Q<R>; X<N> x;"),
        (SubstKind::Alias, "template<class T> using X = int[R ? 1 : 2]; X<N> x;"),
        (
            SubstKind::Alias,
            "template<class T> using Y = Q<R>; template<class T> using X = Y<T>; X<N> x;",
        ),
        (
            SubstKind::Alias,
            "template<class T> using X = Q<R>; template<class T> struct H { X<T> x; }; H<N> h;",
        ),
    ];
    for (kind, holder) in HOLDERS {
        for requires in REQUIRES {
            for operand in OPERANDS {
                let requires = requires.replace('%', operand);
                let src = format!(
                    "struct N {{ int ok; struct type {{}}; }};\ntemplate<bool> struct Q {{}};\n{}\n",
                    holder.replace('R', &requires)
                );
                for (level, keys) in [(19, false), (22, false), (19, true), (22, true)] {
                    let [recorded, _] = faults(level, &src, keys, |sema| {
                        let refs = &sema.ast.written_refs;
                        let certified = refs.subst_certified(&sema.ast);
                        let of_kind: Vec<_> =
                            refs.subst_keys().filter(|k| k.1.kind == kind).collect();
                        assert_eq!(!of_kind.is_empty(), keys, "{level}: {src}");
                        // An alias key for its other argument has no name to read.
                        let wrong = of_kind.iter().any(|&(id, _)| {
                            certified[id.index()] && !refs.subst_rows(id).is_empty()
                        });
                        assert!(!wrong, "{level}: {src}");
                    });
                    assert_eq!(recorded, [], "{level} keys={keys}: {src}");
                }
            }
        }
    }
}

#[test]
fn a_miss_of_the_same_specialization_covers_a_resolved_name() {
    let src = format!(
        "{CLASSES}template<class T> int f(Q<requires {{ requires sizeof(T::one) > 0; }}> *) {{ return 0; }}\nint x = f<N>(nullptr);\n"
    );
    for level in [19, 22] {
        let [recorded, damaged] = faults(level, &src, false, |sema| {
            let rows: Vec<_> =
                sema.ast.written_refs.specs().map(|(_, r)| (r.entry, r.spec)).collect();
            assert!(!rows.is_empty());
            sema.ast.written_refs.drop_specs_since(0, |_| true);
            for (entry, spec) in rows {
                let at = sema.ast.written_refs.get(entry).range.lo;
                let frame = kiln_ast::written_refs::SpecMissFrame::Instantiation;
                sema.ast.written_refs.note_spec_miss(kiln_ast::written_refs::SpecMiss {
                    spec,
                    at,
                    frame,
                });
            }
        });
        assert_eq!(recorded, [], "{level}");
        assert_eq!(damaged, [], "{level}");
    }
}
